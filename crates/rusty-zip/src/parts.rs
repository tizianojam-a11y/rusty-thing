//! Le parti di un documento d'ufficio, e i collegamenti dall'una all'altra.

use crate::{
    Archive,
    xml::{Reader, What, root},
};
use alloc::{borrow::ToOwned, format, string::String, vec::Vec};

/// Quanto può essere grande una parte di servizio.
const MOST: usize = 8 << 20;

/// Da una parte a un'altra.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub id: String,
    /// L'ultima parola del tipo: `styles`, `worksheet`.
    pub kind: String,
    /// Il nome della parte, o l'indirizzo se è fuori dal file.
    pub target: String,
    pub outside: bool,
}

/// Dove sono scritti i collegamenti di una parte.
pub fn links_of(part: &str) -> String {
    let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
    path(folder, &format!("_rels/{name}.rels"))
}

/// I collegamenti di una parte. Quelli di `""` sono di tutto il documento.
pub fn links(archive: &Archive, part: &str) -> Vec<Link> {
    let folder = part.rsplit_once('/').map_or("", |p| p.0);
    let Some(Ok(xml)) = archive.text(&links_of(part), MOST) else { return Vec::new() };
    Reader::new(&xml)
        .filter_map(|p| {
            let What::Open { tag, .. } = p.what else { return None };
            let target = tag.get("Target")?.into_owned();
            let outside = tag.get("TargetMode").is_some_and(|m| m == "External");
            Some(Link { id: tag.get("Id")?.into_owned(), kind: tag.get("Type")?.rsplit('/').next()?.to_owned(), target: if outside { target } else { path(folder, &target) }, outside })
        })
        .collect()
}

/// Dove porta un percorso scritto in una parte della cartella `folder`.
pub fn path(folder: &str, target: &str) -> String {
    let full = if target.starts_with('/') { target.to_owned() } else { format!("{folder}/{target}") };
    let mut steps = Vec::new();
    for s in full.split('/') {
        match s {
            "" | "." => {}
            ".." => _ = steps.pop(),
            s => steps.push(s),
        }
    }
    steps.join("/")
}

/// Il percorso per andare a `target` da una parte che sta in `folder`.
pub fn from(folder: &str, target: &str) -> String {
    match target.strip_prefix(folder).and_then(|t| t.strip_prefix('/')) {
        Some(near) => near.to_owned(),
        None => format!("/{target}"),
    }
}

/// Mette `new` in fondo all'elemento più esterno.
pub fn append(text: &str, new: &str) -> String {
    if let Some(i) = text.rfind("</") {
        return [&text[..i], new, &text[i..]].concat();
    }
    // Tutto vuoto: `<Relationships .../>`.
    match root(text) {
        Some(p) => match p.what {
            What::Open { tag, empty: true } => [&text[..p.to - 2], ">", new, "</", tag.name, ">"].concat(),
            _ => text.to_owned(),
        },
        None => text.to_owned(),
    }
}

/// Toglie gli elementi che `gone` riconosce.
pub fn without(text: &str, gone: &dyn Fn(&crate::xml::Tag) -> bool) -> String {
    let (mut out, mut at) = (String::with_capacity(text.len()), 0);
    let mut r = Reader::new(text);
    while let Some(p) = r.next() {
        if let What::Open { tag, empty } = p.what {
            if gone(&tag) {
                out.push_str(&text[at..p.from]);
                at = if empty { p.to } else { r.close() };
            }
        }
    }
    out.push_str(&text[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_go_up_and_down() {
        assert_eq!(path("xl/worksheets", "../tables/t1.xml"), "xl/tables/t1.xml");
        assert_eq!(path("xl", "/a/b.xml"), "a/b.xml");
        assert_eq!((links_of("xl/workbook.xml"), links_of("")), ("xl/_rels/workbook.xml.rels".into(), "_rels/.rels".into()));
        assert_eq!((from("xl", "xl/worksheets/a.xml"), from("xl", "b.xml")), ("worksheets/a.xml".into(), "/b.xml".into()));
    }

    #[test]
    fn rows_are_added_and_taken_away() {
        assert_eq!(append("<a x='1'/>", "<b/>"), "<a x='1'><b/></a>");
        let two = append("<a><b i='1'/></a>", "<b i='2'>x</b>");
        assert_eq!(two, "<a><b i='1'/><b i='2'>x</b></a>");
        assert_eq!(without(&two, &|t| t.get("i").is_some_and(|i| i == "2")), "<a><b i='1'/></a>");
    }
}

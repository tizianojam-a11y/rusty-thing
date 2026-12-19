//! I feed: RSS 2.0, Atom 1.0 (RFC 4287) e RSS 1.0 (RDF), letti in un passaggio con l'XML di `rusty-zip`. Servono
//! all'app Notizie e alle iscrizioni ai canali di YouTube, che sono feed Atom con qualche campo in più (`yt:`, `media:`).
//!
//! Il lettore è tollerante: un elemento che non conosce si salta, una data che non si legge resta vuota, un feed tagliato
//! dà le voci lette fino al taglio. Tutto senza memoria fissa e senza `std`.

#![no_std]

extern crate alloc;

pub mod date;
pub mod text;

use alloc::{borrow::ToOwned, string::String, vec::Vec};
use rusty_zip::xml::{self, Reader, Tag, What};

/// Un feed letto.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Feed {
    pub kind: Kind,
    pub title: String,
    /// La pagina del sito o del canale.
    pub link: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Rss2,
    Atom,
    Rss1,
}

/// Una voce: un articolo o un video.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// Chi è: `guid`, `id` di Atom, o il collegamento se mancano.
    pub id: String,
    pub title: String,
    pub link: String,
    pub author: String,
    /// Secondi dal 1970, UTC: pubblicato, o aggiornato se manca.
    pub published: Option<i64>,
    /// Il testo, senza HTML.
    pub summary: String,
    /// Un'immagine: `media:thumbnail`, `media:content` di tipo immagine, `enclosure` d'immagine, o la prima `<img>`.
    pub image: Option<String>,
    /// YouTube: `yt:videoId`.
    pub video: Option<String>,
    /// YouTube: `yt:channelId`.
    pub channel: Option<String>,
    /// YouTube: visualizzazioni (`media:statistics`).
    pub views: Option<u64>,
}

/// Legge un feed. I byte possono essere UTF-8 o ISO-8859-1 (lo dice la testata XML); `None` se non è un feed.
pub fn parse(bytes: &[u8]) -> Option<Feed> {
    let text = decode(bytes);
    let mut r = Reader::new(&text);
    let root = r.find(|p| matches!(p.what, What::Open { .. }))?;
    let What::Open { tag, empty: false } = root.what else { return None };
    let kind = match tag.local() {
        "rss" => Kind::Rss2,
        "feed" => Kind::Atom,
        "RDF" => Kind::Rss1,
        _ => return None,
    };
    let mut feed = Feed { kind, ..Feed::default() };
    let mut inside = r.inside();
    walk(&mut inside, &mut feed, kind);
    Some(feed)
}

/// Il canale e le sue voci. In RSS 2.0 le voci stanno dentro a `channel`, in RSS 1.0 accanto, in Atom sotto `feed`.
fn walk(r: &mut Reader, feed: &mut Feed, kind: Kind) {
    while let Some(p) = r.next() {
        let What::Open { tag, empty } = p.what else { continue };
        if empty {
            if tag.local() == "link" && kind == Kind::Atom && feed.link.is_empty() {
                feed.link = atom_link(&tag).unwrap_or_default();
            }
            continue;
        }
        match tag.local() {
            "channel" => walk(&mut r.inside(), feed, kind),
            "item" | "entry" => feed.items.push(item(&mut r.inside(), kind)),
            "title" if feed.title.is_empty() => feed.title = content(&mut r.inside()),
            "link" if feed.link.is_empty() && kind != Kind::Atom => feed.link = content(&mut r.inside()),
            _ => {
                r.close();
            }
        }
    }
}

fn item(r: &mut Reader, kind: Kind) -> Item {
    let mut it = Item::default();
    let (mut updated, mut html_image) = (None, None);
    while let Some(p) = r.next() {
        let What::Open { tag, empty } = p.what else { continue };
        let name = tag.local();
        let prefixed = tag.name;
        // Gli elementi vuoti portano tutto negli attributi.
        if empty {
            match name {
                "link" if kind == Kind::Atom => {
                    if it.link.is_empty() || tag.get("rel").as_deref() == Some("alternate") {
                        it.link = atom_link(&tag).unwrap_or(it.link);
                    }
                }
                "enclosure" | "content" | "thumbnail" => media(&tag, &mut it.image),
                "statistics" => it.views = tag.get("views").and_then(|v| v.parse().ok()),
                _ => {}
            }
            continue;
        }
        let mut inner = r.inside();
        match name {
            "title" => it.title = text::tidy(&text::entities(&content(&mut inner))),
            "link" if kind != Kind::Atom => it.link = content(&mut inner),
            "guid" | "id" if it.id.is_empty() || prefixed == "id" => it.id = content(&mut inner),
            "videoId" => it.video = Some(content(&mut inner)),
            "channelId" => it.channel = Some(content(&mut inner)),
            "pubDate" | "published" | "issued" => it.published = date::any(&content(&mut inner)),
            "date" | "updated" | "modified" => updated = date::any(&content(&mut inner)),
            "author" if kind == Kind::Atom => it.author = person(&mut inner),
            "author" | "creator" if it.author.is_empty() => it.author = content(&mut inner),
            "content" if prefixed.starts_with("media:") => media(&tag, &mut it.image),
            // Il testo più lungo (`content:encoded`) vince sul riassunto; da tutti si prende la prima immagine.
            "description" | "summary" | "encoded" | "content" => {
                let (plain, img) = text::html(&content(&mut inner));
                if !plain.is_empty() && (it.summary.is_empty() || name == "encoded") {
                    it.summary = plain;
                }
                html_image = html_image.or(img);
            }
            // `media:group` (YouTube) tiene miniatura, descrizione e statistiche.
            "group" | "community" => {
                let sub = item(&mut inner, kind);
                it.image = it.image.or(sub.image);
                it.views = it.views.or(sub.views);
                if it.summary.is_empty() {
                    it.summary = sub.summary;
                }
                if it.title.is_empty() {
                    it.title = sub.title;
                }
            }
            "enclosure" | "thumbnail" => media(&tag, &mut it.image),
            _ => {}
        }
    }
    it.published = it.published.or(updated);
    it.image = it.image.or(html_image);
    if it.id.is_empty() {
        it.id = it.link.clone();
    }
    it
}

/// Il testo di un elemento: sigle sciolte, CDATA com'è, figli saltati (salvo il loro testo).
fn content(r: &mut Reader) -> String {
    let mut out = String::new();
    for p in r.by_ref() {
        match p.what {
            What::Text(t) => out.push_str(&xml::plain(t)),
            What::Raw(t) => out.push_str(t),
            _ => {}
        }
    }
    out.trim().to_owned()
}

/// `<author><name>…</name></author>` di Atom.
fn person(r: &mut Reader) -> String {
    while let Some(p) = r.next() {
        if let What::Open { tag, empty: false } = p.what
            && tag.local() == "name"
        {
            return content(&mut r.inside());
        }
    }
    String::new()
}

/// Il collegamento di Atom: `rel` assente o `alternate`.
fn atom_link(tag: &Tag) -> Option<String> {
    let rel = tag.get("rel");
    matches!(rel.as_deref(), None | Some("alternate")).then(|| tag.get("href").map(|h| h.into_owned())).flatten()
}

/// Un'immagine da `enclosure`, `media:content` o `media:thumbnail`, se lo è e se non se ne ha già una.
fn media(tag: &Tag, image: &mut Option<String>) {
    if image.is_some() {
        return;
    }
    let url = tag.get("url").or_else(|| tag.get("href"));
    let kind = tag.get("type").unwrap_or_default();
    let medium = tag.get("medium").unwrap_or_default();
    let picture = tag.local() == "thumbnail" || kind.starts_with("image/") || medium == "image";
    if picture && let Some(u) = url {
        *image = Some(u.into_owned());
    }
}

/// I byte in testo: UTF-8, o ISO-8859-1 se la testata lo dice (ogni byte è il carattere con quel numero). Un UTF-8
/// rotto non ferma niente: i pezzi sbagliati diventano U+FFFD.
pub fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let head = &bytes[..bytes.len().min(200)];
    let head = String::from_utf8_lossy(head).to_ascii_lowercase();
    let declared = head.starts_with("<?xml") && head.split("?>").next().is_some_and(|d| {
        ["iso-8859-1", "latin1", "latin-1", "windows-1252"].iter().any(|e| d.contains(e))
    });
    if declared {
        // windows-1252 e ISO-8859-1 differiscono in 0x80-0x9F: lì si usa la tabella di Windows, che è quella vera nei feed.
        bytes.iter().map(|&b| cp1252(b)).collect()
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“',
        '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    if (0x80..0xA0).contains(&b) { HIGH[(b - 0x80) as usize] } else { b as char }
}

#[cfg(test)]
mod tests;

//! Un elemento XML per volta, coi suoi figli. Non si copia niente: tutto sono pezzi del testo da cui si è partiti, e di
//! ognuno si sa dove sta, per poterlo cambiare.

use core::ops::Range;
use rusty_zip::xml::{Reader, Tag, What};

#[derive(Clone, Copy)]
pub struct Node<'a> {
    pub tag: Tag<'a>,
    /// Tutto, compreso il suo nome, e ciò che c'è dentro.
    pub raw: &'a str,
    pub inner: &'a str,
}

/// Gli elementi uno dopo l'altro in un testo.
pub fn nodes(text: &str) -> impl Iterator<Item = Node<'_>> + Clone {
    let mut r = Reader::new(text);
    core::iter::from_fn(move || {
        while let Some(p) = r.next() {
            let What::Open { tag, empty } = p.what else { continue };
            if empty {
                return Some(Node { tag, raw: &text[p.from..p.to], inner: &text[p.to..p.to] });
            }
            let to = r.close();
            let end = text[p.to..to].rfind("</").map_or(to, |i| p.to + i);
            return Some(Node { tag, raw: &text[p.from..to], inner: &text[p.to..end] });
        }
        None
    })
}

impl<'a> Node<'a> {
    /// Il primo elemento di un testo.
    pub fn first(text: &'a str) -> Option<Self> {
        nodes(text).next()
    }

    pub fn name(&self) -> &'a str {
        self.tag.local()
    }

    pub fn kids(&self) -> impl Iterator<Item = Node<'a>> + Clone + use<'a> {
        nodes(self.inner)
    }

    pub fn kid(&self, name: &str) -> Option<Node<'a>> {
        self.kids().find(|n| n.name() == name)
    }

    /// Un nipote: `["spPr", "xfrm"]`.
    pub fn deep(&self, path: &[&str]) -> Option<Node<'a>> {
        path.iter().try_fold(*self, |n, name| n.kid(name))
    }

    pub fn number(&self, name: &str) -> Option<i32> {
        self.tag.number(name)
    }

    /// `val="..."`, che è quasi tutto.
    pub fn val(&self) -> Option<i32> {
        self.number("val")
    }

    pub fn is(&self, name: &str, value: &str) -> bool {
        self.tag.attributes().any(|a| rusty_zip::xml::local(a.0) == name && a.1 == value)
    }

    /// `1`, `true`, o niente se non c'è.
    pub fn flag(&self, name: &str) -> Option<bool> {
        self.tag.get(name).map(|v| matches!(&*v, "1" | "true" | "on"))
    }

    /// Dove sta in `all`, da cui viene.
    pub fn place(&self, all: &str) -> Range<usize> {
        place(all, self.raw)
    }

    /// Come si chiude.
    pub fn closing(&self) -> &'a str {
        &self.raw[self.raw.len().min(self.head().len() + self.inner.len())..]
    }

    /// `<nome ...>`.
    pub fn head(&self) -> &'a str {
        if self.raw.ends_with("/>") && self.inner.is_empty() { self.raw } else { &self.raw[..place(self.raw, self.inner).start] }
    }
}

/// Dove sta `part` dentro a `all`, di cui è un pezzo.
pub fn place(all: &str, part: &str) -> Range<usize> {
    let from = (part.as_ptr() as usize).wrapping_sub(all.as_ptr() as usize);
    assert!(from <= all.len() && from + part.len() <= all.len(), "non viene da qui");
    from..from + part.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kids_know_where_they_are() {
        let all = r#"<a:x n="3"><b/><a:c v="1">ciao<d/></a:c><b k="2"></b></a:x>"#;
        let x = Node::first(all).unwrap();
        assert_eq!((x.number("n"), x.kids().count()), (Some(3), 3));
        let c = x.kid("c").unwrap();
        assert_eq!((c.inner, &all[c.place(all)], c.head(), c.closing()), ("ciao<d/>", c.raw, "<a:c v=\"1\">", "</a:c>"));
        let b = x.kids().last().unwrap();
        assert_eq!((b.number("k"), b.inner, b.head(), b.closing()), (Some(2), "", "<b k=\"2\">", "</b>"));
        assert_eq!(x.kid("b").unwrap().head(), "<b/>");
        assert!(x.deep(&["c", "d"]).is_some() && x.deep(&["b", "d"]).is_none());
    }
}

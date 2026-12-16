//! L'XML quanto basta ai documenti d'ufficio: si legge in un passaggio, senza copiare niente, e di ogni pezzo si sa dove
//! comincia e dove finisce. Così ciò che non si cambia si ricopia uguale.

use alloc::{borrow::Cow, string::String, vec::Vec};

/// Un pezzo di XML, con il posto che occupa.
#[derive(Clone, Copy, Debug)]
pub struct Piece<'a> {
    pub what: What<'a>,
    pub from: usize,
    pub to: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What<'a> {
    /// `<w:p a="b">`, o `<w:p/>` se `empty`.
    Open { tag: Tag<'a>, empty: bool },
    /// `</w:p>`, il nome com'è scritto.
    Close(&'a str),
    /// Testo, con le sue sigle (`&amp;`): vedi [`plain`].
    Text(&'a str),
    /// `<![CDATA[...]]>`: testo senza sigle.
    Raw(&'a str),
}

/// Il nome e gli attributi.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tag<'a> {
    /// Con il prefisso.
    pub name: &'a str,
    rest: &'a str,
}

/// Il nome senza prefisso.
pub fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |n| n.1)
}

impl<'a> Tag<'a> {
    pub fn local(&self) -> &'a str {
        local(self.name)
    }

    /// Gli attributi: nome con prefisso, e valore com'è scritto.
    pub fn attributes(&self) -> impl Iterator<Item = (&'a str, &'a str)> + use<'a> {
        let mut rest = self.rest;
        core::iter::from_fn(move || {
            let (name, after) = rest.split_once('=')?;
            let after = after.trim_start();
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, after) = after[1..].split_once(quote)?;
            rest = after;
            Some((name.trim(), value))
        })
    }

    /// Un attributo, per nome senza prefisso.
    pub fn get(&self, name: &str) -> Option<Cow<'a, str>> {
        self.attributes().find(|a| local(a.0) == name).map(|a| plain(a.1))
    }

    pub fn number(&self, name: &str) -> Option<i32> {
        let v = self.get(name)?;
        // Qualche programma scrive «12.0».
        v.split('.').next()?.trim().parse().ok()
    }
}

/// Legge un XML dal principio alla fine. Si ferma dove non si capisce più niente.
#[derive(Clone)]
pub struct Reader<'a> {
    all: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(all: &'a str) -> Self {
        Self { all, at: 0 }
    }

    /// Dove si è arrivati.
    pub fn at(&self) -> usize {
        self.at
    }

    /// Un pezzo com'è scritto.
    pub fn cut(&self, from: usize, to: usize) -> &'a str {
        &self.all[from..to]
    }

    /// Dopo un `Open`, salta tutto fino alla sua chiusura compresa, e dice dove finisce.
    pub fn close(&mut self) -> usize {
        let mut deep = 1;
        for p in self.by_ref() {
            match p.what {
                What::Open { empty: false, .. } => deep += 1,
                What::Close(_) => deep -= 1,
                _ => {}
            }
            if deep == 0 {
                return p.to;
            }
        }
        self.at
    }

    /// Dopo un `Open`, i pezzi che contiene, senza la chiusura.
    pub fn inside(&mut self) -> Reader<'a> {
        let from = self.at;
        let to = self.close();
        let end = self.all[from..to].rfind("</").map_or(from, |i| from + i);
        Reader { all: &self.all[..end], at: from }
    }
}

impl<'a> Iterator for Reader<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        loop {
            let from = self.at;
            let rest = &self.all[from..];
            if rest.is_empty() {
                return None;
            }
            let mut ends = |len: Option<usize>| {
                self.at = len.map_or(self.all.len(), |l| from + l);
                len.map(|l| from + l)
            };
            if !rest.starts_with('<') {
                let len = rest.find('<').unwrap_or(rest.len());
                let to = ends(Some(len))?;
                return Some(Piece { what: What::Text(&rest[..len]), from, to });
            }
            let until = |end: &str| rest.find(end).map(|i| i + end.len());
            if let Some(name) = rest.strip_prefix("</") {
                let to = ends(until(">"))?;
                return Some(Piece { what: What::Close(name[..to - from - 3].trim_end()), from, to });
            }
            if rest.starts_with("<![CDATA[") {
                let to = ends(until("]]>"))?;
                return Some(Piece { what: What::Raw(&rest[9..to - from - 3]), from, to });
            }
            if rest.starts_with("<!--") {
                ends(until("-->"))?;
                continue;
            }
            if rest.starts_with("<?") || rest.starts_with("<!") {
                ends(until(">"))?;
                continue;
            }
            // Dentro alle virgolette `>` è una lettera come le altre.
            let mut quote = None;
            let len = rest.bytes().position(|b| match quote {
                Some(q) => {
                    if b == q {
                        quote = None;
                    }
                    false
                }
                None => {
                    if matches!(b, b'"' | b'\'') {
                        quote = Some(b);
                    }
                    b == b'>'
                }
            });
            let to = ends(len.map(|l| l + 1))?;
            let body = &rest[1..to - from - 1];
            let (body, empty) = body.strip_suffix('/').map_or((body, false), |b| (b, true));
            let (name, rest) = body.split_once(|c: char| c.is_ascii_whitespace()).unwrap_or((body, ""));
            return Some(Piece { what: What::Open { tag: Tag { name, rest }, empty }, from, to });
        }
    }
}

/// L'elemento che contiene tutto: salta la testata e ciò che le sta intorno.
pub fn root(text: &str) -> Option<Piece<'_>> {
    Reader::new(text).find(|p| matches!(p.what, What::Open { .. }))
}

/// Il testo vero, senza sigle.
pub fn plain(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let sign = rest.find(';').filter(|e| *e < 12).and_then(|e| {
            let code = |digits: &str, base| u32::from_str_radix(digits, base).ok().and_then(char::from_u32);
            let c = match &rest[1..e] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                n => match n.strip_prefix("#x").or(n.strip_prefix("#X")) {
                    Some(hex) => code(hex, 16)?,
                    None => code(n.strip_prefix('#')?, 10)?,
                },
            };
            Some((c, e + 1))
        });
        let (c, len) = sign.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[len..];
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Aggiunge del testo, scritto come vuole l'XML: anche fra virgolette. I caratteri che l'XML non ammette si lasciano fuori.
pub fn push_text(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            '\0'..='\x1F' | '\u{FFFE}' | '\u{FFFF}' => {}
            _ => out.push(c),
        }
    }
}

/// I figli di un elemento, ognuno com'è scritto: da qui si cambia una proprietà lasciando stare le altre.
pub fn children(inner: &str) -> Vec<(&str, &str)> {
    let (mut r, mut all) = (Reader::new(inner), Vec::new());
    while let Some(p) = r.next() {
        if let What::Open { tag, empty } = p.what {
            let to = if empty { p.to } else { r.close() };
            all.push((tag.local(), &inner[p.from..to]));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::format;

    #[test]
    fn pieces_cover_the_whole_text() {
        let x = "<?xml version='1.0'?><!-- <a> --><w:a b='1 > 0' c:d=\"x&amp;y\"><b/>ciao &lt;tu&gt;<![CDATA[<z>]]></w:a >";
        let all: Vec<_> = Reader::new(x).collect();
        assert_eq!(all.len(), 5);
        let What::Open { tag, empty: false } = all[0].what else { panic!() };
        assert_eq!((tag.name, tag.local(), tag.get("b").unwrap(), tag.get("d").unwrap(), tag.get("z")), ("w:a", "a", "1 > 0".into(), "x&y".into(), None));
        assert!(matches!(all[1].what, What::Open { empty: true, .. }));
        assert_eq!(all[2].what, What::Text("ciao &lt;tu&gt;"));
        assert_eq!((all[3].what, all[4].what), (What::Raw("<z>"), What::Close("w:a")));
        assert_eq!(all[4].to, x.len());
        assert!(all.windows(2).all(|w| w[0].to == w[1].from));
    }

    #[test]
    fn signs_go_and_come_back() {
        assert_eq!(plain("a &amp; b &#233;&#xE8; &boh; & &#0; &"), "a & b éè &boh; & \0 &");
        let mut out = String::new();
        push_text(&mut out, "a<b>&\"è\x01\u{FFFF}");
        assert_eq!((out.as_str(), plain(&out).as_ref()), ("a&lt;b&gt;&amp;&quot;è", "a<b>&\"è"));
    }

    #[test]
    fn inside_and_children() {
        let mut r = Reader::new("<a><b><a/><c>1</c></b>x<d/></a><e/>");
        r.next();
        let inner: Vec<_> = r.inside().collect();
        assert_eq!(inner.len(), 8);
        assert!(matches!(r.next().unwrap().what, What::Open { tag, .. } if tag.name == "e"));
        assert_eq!(children("<w:b/><w:c x='1'><z/></w:c>"), [("b", "<w:b/>"), ("c", "<w:c x='1'><z/></w:c>")]);
    }

    #[test]
    fn cut_anywhere_it_ends() {
        let x = "<?xml?><!--è--><a b='è>'>è&amp;<![CDATA[è]]><b/></a>";
        for (i, _) in x.char_indices() {
            for (j, _) in x.char_indices().filter(|c| c.0 >= i) {
                let mut r = Reader::new(&x[i..j]);
                while let Some(p) = r.next() {
                    if let What::Open { tag, .. } = p.what {
                        let _ = format!("{:?}", tag.attributes().collect::<Vec<_>>());
                        let _ = r.clone().inside().count();
                    }
                }
            }
        }
    }
}

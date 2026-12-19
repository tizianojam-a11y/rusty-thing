//! Il testo delle descrizioni: spesso è HTML. Qui diventa testo semplice, coi capoversi, e si tiene la prima immagine.

use alloc::string::String;

/// Le sigle HTML più comuni nei feed, oltre a quelle dell'XML e ai numeri.
const NAMED: &[(&str, &str)] = &[
    ("amp", "&"), ("lt", "<"), ("gt", ">"), ("quot", "\""), ("apos", "'"), ("nbsp", "\u{a0}"), ("hellip", "…"),
    ("laquo", "«"), ("raquo", "»"), ("lsquo", "‘"), ("rsquo", "’"), ("ldquo", "“"), ("rdquo", "”"), ("ndash", "–"),
    ("mdash", "—"), ("euro", "€"), ("copy", "©"), ("reg", "®"), ("deg", "°"), ("middot", "·"), ("bull", "•"),
    ("agrave", "à"), ("aacute", "á"), ("egrave", "è"), ("eacute", "é"), ("igrave", "ì"), ("iacute", "í"),
    ("ograve", "ò"), ("oacute", "ó"), ("ugrave", "ù"), ("uacute", "ú"), ("Agrave", "À"), ("Egrave", "È"),
    ("Eacute", "É"), ("ccedil", "ç"), ("ntilde", "ñ"), ("auml", "ä"), ("ouml", "ö"), ("uuml", "ü"), ("szlig", "ß"),
    ("shy", ""), ("zwnj", ""),
];

/// Scioglie `&amp;`, `&egrave;`, `&#8217;` e compagne. Una sigla sconosciuta resta com'è.
pub fn entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = rest.bytes().take(10).position(|b| b == b';').and_then(|end| {
            let name = &rest[1..end];
            let got = match name.strip_prefix('#') {
                Some(n) => {
                    let n = match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok(),
                        None => n.parse().ok(),
                    };
                    let c = n.and_then(char::from_u32).filter(|c| !c.is_control() || *c == '\n');
                    c.map(String::from).unwrap_or_default()
                }
                None => String::from(NAMED.iter().find(|n| n.0 == name)?.1),
            };
            Some((got, end + 1))
        });
        let (got, n) = found.unwrap_or_else(|| (String::from("&"), 1));
        out.push_str(&got);
        rest = &rest[n..];
    }
    out.push_str(rest);
    out
}

/// Toglie i tag: `<p>`, `<br>`, `<li>` e i titoli vanno a capo; script e stili spariscono; gli spazi si riducono a uno.
/// Torna anche il `src` della prima `<img>`, che fa da immagine dell'articolo quando il feed non ne dà una.
pub fn html(text: &str) -> (String, Option<String>) {
    let mut plain = String::with_capacity(text.len());
    let mut image = None;
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        plain.push_str(&rest[..open]);
        rest = &rest[open..];
        let Some(close) = rest.find('>') else { break };
        let tag = &rest[1..close];
        let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        rest = &rest[close + 1..];
        match name.as_str() {
            "script" | "style" => {
                let end = alloc::format!("</{name}");
                let lower = rest.to_ascii_lowercase();
                let skip = lower.find(&end).and_then(|i| rest[i..].find('>').map(|j| i + j + 1)).unwrap_or(rest.len());
                rest = &rest[skip..];
            }
            "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" => plain.push('\n'),
            "img" if image.is_none() && !tag.starts_with('/') => image = attribute(tag, "src").map(|s| entities(&s)),
            _ => {}
        }
    }
    if !rest.contains('>') {
        plain.push_str(rest);
    }
    (tidy(&entities(&plain)), image)
}

/// Un attributo dentro a un tag scritto com'è (`img src="…" alt=…`).
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        if at > 0 && !lower.as_bytes()[at - 1].is_ascii_whitespace() {
            continue;
        }
        let after = tag[from..].trim_start().strip_prefix('=')?.trim_start();
        return Some(String::from(match after.as_bytes().first()? {
            q @ (b'"' | b'\'') => after[1..].split(*q as char).next()?,
            _ => after.split(|c: char| c.is_ascii_whitespace()).next()?,
        }));
    }
    None
}

/// Spazi ridotti a uno, al più una riga vuota fra i capoversi, niente spazi in testa e in coda.
pub fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut lines = 0;
    for line in text.split('\n') {
        let words: alloc::vec::Vec<&str> = line.split(|c: char| c.is_whitespace()).filter(|w| !w.is_empty()).collect();
        if words.is_empty() {
            lines += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if lines > 0 { "\n\n" } else { "\n" });
        }
        lines = 0;
        out.push_str(&words.join(" "));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sigle() {
        assert_eq!(entities("Perch&eacute; &laquo;s&igrave;&raquo; &amp; &#8217;&#x1F600; &zz; &"), "Perché «sì» & ’😀 &zz; &");
    }

    #[test]
    fn da_html_a_testo() {
        let (t, img) = html("<p>Primo   <b>capoverso</b></p><img alt='x' src=\"https://a.b/i.jpg?a=1&amp;b=2\"><p>Secondo<br/>riga</p><script>x<y</script> fine");
        // Fra due capoversi una riga vuota, dopo `<br>` solo a capo.
        assert_eq!(t, "Primo capoverso\n\nSecondo\nriga\nfine");
        assert_eq!(img.as_deref(), Some("https://a.b/i.jpg?a=1&b=2"));
        assert_eq!(html("solo testo").0, "solo testo");
        assert_eq!(html("<img data-src=x>").1, None);
        assert_eq!(tidy("  a  b \n\n\n  c\n"), "a b\n\nc");
    }
}

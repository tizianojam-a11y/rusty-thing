//! Cambiare una proprietà di un elemento XML, lasciando stare tutto il resto.

use crate::node::{Node, place};
use alloc::{borrow::ToOwned, format, string::String};
use rusty_zip::xml::push_text;

/// Dà a un elemento (solo il suo inizio, o tutto intero) un attributo, o glielo toglie.
pub fn attribute(raw: &str, name: &str, value: Option<&str>) -> String {
    let Some(n) = Node::first(raw) else { return raw.to_owned() };
    let head = n.head();
    let open = head.trim_end_matches('>').trim_end_matches('/').trim_end();
    let mut out = String::with_capacity(raw.len() + 24);
    let mut done = false;
    out.push('<');
    out.push_str(n.tag.name);
    let put = |out: &mut String, name: &str, value: &str| {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        push_text(out, value);
        out.push('"');
    };
    for (k, v) in n.tag.attributes() {
        if k == name {
            if let Some(v) = value {
                put(&mut out, name, v);
            }
            done = true;
        } else {
            put(&mut out, k, &rusty_zip::xml::plain(v));
        }
    }
    if let (false, Some(v)) = (done, value) {
        put(&mut out, name, v);
    }
    out.push_str(&head[open.len()..]);
    out.push_str(&raw[head.len()..]);
    out
}

/// Toglie da un elemento i figli che si chiamano come uno di `gone`, e ci mette `new`: dopo l'ultimo di quelli in `after`,
/// perché l'ordine dei figli conta.
pub fn child(raw: &str, gone: &[&str], new: &str, after: &[&str]) -> String {
    let Some(n) = Node::first(raw) else { return raw.to_owned() };
    let mut inner = String::with_capacity(n.inner.len() + new.len());
    let (mut at, mut here) = (0, 0);
    for k in n.kids() {
        let r = place(n.inner, k.raw);
        if gone.contains(&k.name()) {
            inner.push_str(&n.inner[at..r.start]);
        } else {
            inner.push_str(&n.inner[at..r.end]);
            if after.contains(&k.name()) {
                here = inner.len();
            }
        }
        at = r.end;
    }
    inner.push_str(&n.inner[at..]);
    inner.insert_str(here, new);
    rebuild(&n, &inner)
}

/// Lo stesso elemento con un altro contenuto.
pub fn rebuild(n: &Node, inner: &str) -> String {
    let open = n.head().trim_end_matches('>').trim_end_matches('/').trim_end();
    if inner.is_empty() { format!("{open}/>") } else { format!("{open}>{inner}</{}>", n.tag.name) }
}

/// `all` con `new` al posto di `old`, che ne è un pezzo.
pub fn swap(all: &str, old: &str, new: &str) -> String {
    let r = place(all, old);
    [&all[..r.start], new, &all[r.end..]].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_thing_changes_and_the_rest_stays() {
        let a = r#"<a:rPr lang="it-IT" b="1"><a:ln/><a:latin typeface="Arial"/></a:rPr>"#;
        assert_eq!(attribute(a, "b", Some("0")), a.replace("b=\"1\"", "b=\"0\""));
        assert_eq!(attribute(a, "b", None), a.replace(" b=\"1\"", ""));
        assert_eq!(attribute("<a:rPr/>", "sz", Some("1800")), "<a:rPr sz=\"1800\"/>");
        assert_eq!(attribute("<a:x n='a&amp;b'></a:x>", "m", Some("1")), "<a:x n=\"a&amp;b\" m=\"1\"></a:x>");
        assert_eq!(child(a, &["solidFill"], "<F/>", &["ln"]), a.replace("<a:ln/>", "<a:ln/><F/>"));
        assert_eq!(child(a, &["latin", "ln"], "", &[]), "<a:rPr lang=\"it-IT\" b=\"1\"/>");
        assert_eq!(child("<a:rPr/>", &[], "<F/>", &["ln"]), "<a:rPr><F/></a:rPr>");
    }
}

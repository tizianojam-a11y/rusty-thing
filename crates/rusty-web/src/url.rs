//! Gli indirizzi: `http` e `https`, nome, porta, percorso con la domanda (RFC 3986, la parte che serve a un client).

use alloc::string::{String, ToString};
use core::fmt;

/// Un indirizzo pronto per la richiesta. Il frammento (`#…`) non va mai al server e si toglie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    /// Percorso e domanda, sempre con la `/` davanti.
    pub path: String,
}

impl Url {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (secure, rest) = if let Some(r) = strip_prefix_ignore_case(text, "https://") {
            (true, r)
        } else {
            (false, strip_prefix_ignore_case(text, "http://")?)
        };
        let rest = rest.split('#').next().unwrap_or("");
        let cut = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, path) = rest.split_at(cut);
        // Nome e password nell'indirizzo non si mandano: per HTTP sono deprecati (RFC 9110, 4.2.4).
        let authority = authority.rsplit('@').next().unwrap_or("");
        let (host, port) = match authority.strip_prefix('[') {
            Some(v6) => {
                let (h, after) = v6.split_once(']')?;
                (h, after.strip_prefix(':'))
            }
            None => match authority.rsplit_once(':') {
                Some((h, p)) => (h, Some(p)),
                None => (authority, None),
            },
        };
        if host.is_empty() || host.contains(|c: char| c.is_ascii_whitespace() || c == '/') {
            return None;
        }
        let port = match port {
            Some("") | None => if secure { 443 } else { 80 },
            Some(p) => p.parse().ok().filter(|&p| p != 0)?,
        };
        let path = if path.starts_with('/') { path.to_string() } else { alloc::format!("/{path}") };
        Some(Self { secure, host: host.to_ascii_lowercase(), port, path })
    }

    /// La porta di serie per lo schema: allora non si scrive nell'intestazione `Host`.
    pub fn default_port(&self) -> bool {
        self.port == if self.secure { 443 } else { 80 }
    }

    /// Dove porta un rinvio (`Location`), che può essere completo, senza schema, assoluto o relativo (RFC 3986, 5.2).
    pub fn join(&self, location: &str) -> Option<Self> {
        let location = location.trim();
        if location.contains("://") {
            return Self::parse(location);
        }
        if let Some(rest) = location.strip_prefix("//") {
            return Self::parse(&alloc::format!("{}://{rest}", if self.secure { "https" } else { "http" }));
        }
        let mut out = self.clone();
        let location = location.split('#').next().unwrap_or("");
        out.path = if location.starts_with('/') {
            location.to_string()
        } else if location.starts_with('?') {
            alloc::format!("{}{location}", self.path.split('?').next().unwrap_or("/"))
        } else {
            let base = self.path.split('?').next().unwrap_or("/");
            let dir = &base[..base.rfind('/').map_or(0, |i| i + 1)];
            alloc::format!("{dir}{location}")
        };
        out.path = remove_dots(&out.path);
        Some(out)
    }
}

/// Toglie `.` e `..` dal percorso (RFC 3986, 5.2.4), senza toccare la domanda.
fn remove_dots(path: &str) -> String {
    let (path, query) = match path.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (path, None),
    };
    let mut parts: alloc::vec::Vec<&str> = alloc::vec::Vec::new();
    let segments: alloc::vec::Vec<&str> = path.split('/').skip(1).collect();
    for (i, s) in segments.iter().enumerate() {
        let last = i + 1 == segments.len();
        match *s {
            "." => {
                if last {
                    parts.push("");
                }
            }
            ".." => {
                parts.pop();
                if last {
                    parts.push("");
                }
            }
            s => parts.push(s),
        }
    }
    let mut out = String::new();
    for p in &parts {
        out.push('/');
        out.push_str(p);
    }
    if out.is_empty() {
        out.push('/');
    }
    if let Some(q) = query {
        out.push('?');
        out.push_str(q);
    }
    out
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &text[prefix.len()..])
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let scheme = if self.secure { "https" } else { "http" };
        let host = if self.host.contains(':') { alloc::format!("[{}]", self.host) } else { self.host.clone() };
        if self.default_port() {
            write!(f, "{scheme}://{host}{}", self.path)
        } else {
            write!(f, "{scheme}://{host}:{}{}", self.port, self.path)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indirizzi() {
        let u = Url::parse("https://www.YouTube.com/feeds/videos.xml?channel_id=UC1#x").unwrap();
        assert_eq!((u.secure, u.host.as_str(), u.port, u.path.as_str()), (true, "www.youtube.com", 443, "/feeds/videos.xml?channel_id=UC1"));
        let u = Url::parse("http://a.b:8080").unwrap();
        assert_eq!((u.port, u.path.as_str()), (8080, "/"));
        let u = Url::parse("http://x.y?q=1").unwrap();
        assert_eq!(u.path, "/?q=1");
        let u = Url::parse("http://user:pw@[::1]:81/p").unwrap();
        assert_eq!((u.host.as_str(), u.port), ("::1", 81));
        assert_eq!(u.to_string(), "http://[::1]:81/p");
        for bad in ["ftp://a", "http://", "https://:80/", "http://a:0/", "http://a:99999/", "a.b/c"] {
            assert_eq!(Url::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn rinvii() {
        let base = Url::parse("https://a.b/c/d/e?x=1").unwrap();
        let j = |l: &str| base.join(l).unwrap().to_string();
        assert_eq!(j("http://z.w/q"), "http://z.w/q");
        assert_eq!(j("//z.w/q"), "https://z.w/q");
        assert_eq!(j("/r"), "https://a.b/r");
        assert_eq!(j("f"), "https://a.b/c/d/f");
        assert_eq!(j("../f?y"), "https://a.b/c/f?y");
        assert_eq!(j("../../../../f"), "https://a.b/f");
        assert_eq!(j("?y=2"), "https://a.b/c/d/e?y=2");
        assert_eq!(j("./"), "https://a.b/c/d/");
        assert_eq!(j(".."), "https://a.b/c/");
    }
}

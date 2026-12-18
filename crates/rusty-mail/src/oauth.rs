//! L'accesso con Microsoft (RFC 8628): il tablet mostra un codice, l'utente lo scrive in un browser dove è già sé stesso, e il
//! tablet riceve un permesso. La password di qui non passa mai.
//!
//! Serve un'app registrata dall'utente presso Microsoft: il suo numero non è un segreto, ma è suo.

use crate::{BITE, Error, Wire};
use alloc::{format, string::String, vec, vec::Vec};

pub const HOST: &str = "login.microsoftonline.com";
pub const PORT: u16 = 443;
const DEVICE: &str = "/consumers/oauth2/v2.0/devicecode";
const TOKEN: &str = "/consumers/oauth2/v2.0/token";
const SCOPE: &str = "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access";
/// Una risposta più lunga di così non è per noi.
const MOST: usize = 64 * 1024;

/// Che cosa deve fare l'utente.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Invite {
    /// Da scrivere nel browser.
    pub code: String,
    /// Dove.
    pub place: String,
    device: String,
    /// Secondi tra una domanda e l'altra, e quanto vale il codice.
    pub every: u32,
    pub lasts: u32,
}

/// Un permesso.
#[derive(Clone, PartialEq, Eq)]
pub struct Permit {
    /// Per un'ora circa.
    pub access: String,
    pub lasts: u32,
    /// Per averne un altro: si conserva, al posto di quello di prima.
    pub refresh: String,
}

/// Il numero di un'app registrata: 32 cifre esadecimali, che Microsoft scrive a gruppi (8-4-4-4-12). Trattini e spazi
/// si possono mettere o no, anche altrove: sulla tastiera del tablet il trattino è in un'altra pagina. Torna nella forma di Microsoft.
/// Una «password per le app» non serve: Microsoft risponde «basic authentication is disabled».
pub fn client(text: &str) -> Option<String> {
    let digits: String = text.chars().filter(|c| !matches!(c, '-' | ' ')).collect::<String>().to_ascii_lowercase();
    if digits.len() != 32 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let d = &digits;
    Some(format!("{}-{}-{}-{}-{}", &d[..8], &d[8..12], &d[12..16], &d[16..20], &d[20..]))
}

pub async fn invite(wire: &mut impl Wire, client: &str) -> Result<Invite, Error> {
    let answer = post(wire, DEVICE, &[("client_id", client), ("scope", SCOPE)]).await?;
    let get = |k| field(&answer, k);
    let number = |k, usual| get(k).and_then(|v| v.parse().ok()).unwrap_or(usual);
    match (get("user_code"), get("verification_uri"), get("device_code")) {
        (Some(code), Some(place), Some(device)) => Ok(Invite { code, place, device, every: number("interval", 5), lasts: number("expires_in", 900) }),
        _ => Err(refusal(&answer)),
    }
}

/// Chiede se l'utente ha già detto di sì. `None`: non ancora.
pub async fn ask(wire: &mut impl Wire, client: &str, invite: &Invite) -> Result<Option<Permit>, Error> {
    let grant = "urn:ietf:params:oauth:grant-type:device_code";
    let answer = post(wire, TOKEN, &[("grant_type", grant), ("client_id", client), ("device_code", &invite.device)]).await?;
    match field(&answer, "error").as_deref() {
        Some("authorization_pending" | "slow_down") => Ok(None),
        _ => permit(&answer, "").map(Some),
    }
}

/// Un permesso fresco da quello conservato.
pub async fn renew(wire: &mut impl Wire, client: &str, refresh: &str) -> Result<Permit, Error> {
    let answer = post(wire, TOKEN, &[("grant_type", "refresh_token"), ("client_id", client), ("refresh_token", refresh), ("scope", SCOPE)]).await?;
    permit(&answer, refresh)
}

fn permit(answer: &str, before: &str) -> Result<Permit, Error> {
    let access = field(answer, "access_token").ok_or_else(|| refusal(answer))?;
    let lasts = field(answer, "expires_in").and_then(|v| v.parse().ok()).unwrap_or(3600);
    Ok(Permit { access, lasts, refresh: field(answer, "refresh_token").unwrap_or_else(|| before.into()) })
}

fn refusal(answer: &str) -> Error {
    match field(answer, "error_description").or_else(|| field(answer, "error")) {
        // La prima riga basta: il resto sono numeri per chi ha fatto il server.
        Some(why) => Error::Access(why.lines().next().unwrap_or_default().into()),
        None => Error::Strange,
    }
}

fn encode(out: &mut String, text: &str) {
    for b in text.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
}

/// Spedisce un modulo e restituisce il testo della risposta, qualunque sia il suo numero: gli errori stanno lì dentro.
async fn post(wire: &mut impl Wire, path: &str, form: &[(&str, &str)]) -> Result<String, Error> {
    let mut body = String::new();
    for (i, (k, v)) in form.iter().enumerate() {
        if i > 0 {
            body.push('&');
        }
        body.push_str(k);
        body.push('=');
        encode(&mut body, v);
    }
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: {HOST}\r\nContent-Type: application/x-www-form-urlencoded\r\nAccept: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    wire.write(head.as_bytes()).await?;
    wire.write(body.as_bytes()).await?;
    let (mut all, mut bite) = (Vec::new(), vec![0; BITE]);
    loop {
        if let Some(whole) = whole(&all)? {
            return String::from_utf8(whole).map_err(|_| Error::Strange);
        }
        if all.len() > MOST {
            return Err(Error::Strange);
        }
        let n = wire.read(&mut bite).await?;
        all.extend_from_slice(&bite[..n]);
    }
}

/// Il corpo di una risposta HTTP, se c'è tutto.
fn whole(all: &[u8]) -> Result<Option<Vec<u8>>, Error> {
    let Some(end) = all.windows(4).position(|w| w == b"\r\n\r\n") else { return Ok(None) };
    let head = core::str::from_utf8(&all[..end]).map_err(|_| Error::Strange)?;
    let body = &all[end + 4..];
    let header = |name: &str| head.lines().skip(1).filter_map(|l| l.split_once(':')).find(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.trim());
    if header("transfer-encoding").is_some_and(|t| t.eq_ignore_ascii_case("chunked")) {
        let (mut rest, mut out) = (body, Vec::new());
        loop {
            let Some(line) = rest.windows(2).position(|w| w == b"\r\n") else { return Ok(None) };
            let size = core::str::from_utf8(&rest[..line]).ok().and_then(|s| usize::from_str_radix(s.split(';').next()?.trim(), 16).ok()).ok_or(Error::Strange)?;
            if size == 0 {
                return Ok(Some(out));
            }
            let Some(piece) = rest.get(line + 2..).and_then(|r| r.get(..size.checked_add(2)?)) else { return Ok(None) };
            out.extend_from_slice(&piece[..size]);
            rest = &rest[line + 2 + size + 2..];
        }
    }
    let len: usize = header("content-length").and_then(|l| l.parse().ok()).ok_or(Error::Strange)?;
    Ok(body.get(..len).map(<[u8]>::to_vec))
}

/// Un campo di un oggetto JSON, stringa o numero, senza guardare dentro agli oggetti che contiene.
fn field(json: &str, name: &str) -> Option<String> {
    let mut chars = json.char_indices().peekable();
    let (mut depth, mut key) = (0, None::<String>);
    let string = |chars: &mut core::iter::Peekable<core::str::CharIndices>| {
        let mut out = String::new();
        while let Some((_, c)) = chars.next() {
            match c {
                '"' => return Some(out),
                '\\' => match chars.next()?.1 {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'b' | 'f' => {}
                    'u' => {
                        let mut n = 0;
                        for _ in 0..4 {
                            n = n * 16 + chars.next()?.1.to_digit(16)?;
                        }
                        out.push(char::from_u32(n).unwrap_or(char::REPLACEMENT_CHARACTER));
                    }
                    c => out.push(c),
                },
                c => out.push(c),
            }
        }
        None
    };
    while let Some((at, c)) = chars.next() {
        match c {
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            ',' if depth == 1 => key = None,
            '"' => {
                let text = string(&mut chars)?;
                match &key {
                    _ if depth != 1 => {}
                    Some(k) if k == name => return Some(text),
                    Some(_) => {}
                    None => key = Some(text),
                }
            }
            '0'..='9' | '-' if depth == 1 && key.as_deref() == Some(name) => {
                let rest = &json[at..];
                return Some(rest[..rest.find([',', '}', ' ', '\n', '\r']).unwrap_or(rest.len())].into());
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_fields() {
        let j = r#"{"error":"x","deep":{"user_code":"no"},"list":["user_code",1],"user_code":"AB\"C\u00e8","interval": 5, "expires_in":900}"#;
        assert_eq!(field(j, "user_code").unwrap(), "AB\"Cè");
        assert_eq!((field(j, "interval").unwrap().as_str(), field(j, "expires_in").unwrap().as_str()), ("5", "900"));
        assert_eq!(field(j, "manca"), None);
        for n in 0..j.len() {
            field(&j[..n], "expires_in");
        }
    }

    #[test]
    fn answers_in_pieces() {
        let a = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nciao\r\n3;x=y\r\n, a\r\n0\r\n\r\n";
        assert_eq!(whole(a).unwrap().unwrap(), b"ciao, a");
        for n in 0..a.len() - 4 {
            assert_eq!(whole(&a[..n]), Ok(None), "{n}");
        }
        assert_eq!(whole(b"HTTP/1.1 400 No\r\ncontent-length: 2\r\n\r\n{}").unwrap().unwrap(), b"{}");
        assert_eq!(whole(b"HTTP/1.1 400 No\r\n\r\n"), Err(Error::Strange));
        assert!(whole(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n").is_err() || cfg!(target_pointer_width = "64"));
    }

    #[test]
    fn app_numbers() {
        let usual = Some(String::from("01234567-89ab-cdef-0123-456789abcdef"));
        assert_eq!(client(" 01234567-89AB-cdef-0123-456789abcdef "), usual);
        assert_eq!(client("0123456789abcdef0123456789abcdef"), usual);
        assert_eq!(client("01234567 89ab cdef 0123 456789abcdef"), usual);
        assert!(client("01234567-89ab-cdef-0123-456789abcde").is_none());
        assert!(client("abcdefghijklmnop").is_none());
        assert!(client("0123456789abcdef0123456789abcdeg").is_none());
    }
}

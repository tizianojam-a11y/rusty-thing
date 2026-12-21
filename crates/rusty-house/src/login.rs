//! L'accesso: nome utente e password vanno una volta sola a `/auth/login_flow`, che dà un codice; `/auth/token` lo cambia
//! con un *refresh token*, che è l'unica cosa da ricordare. Con quello si chiedono i token brevi.
//!
//! Il client si presenta con l'indirizzo del server stesso, come fa la pagina web di Home Assistant.

use crate::{Json, Trouble, json::quote};
use alloc::{format, string::String, vec::Vec};
use rusty_web::{Connect, Options, Response};

/// Gli indirizzi da provare per ciò che uno ha scritto: con `http://` se manca, e senza porta prima la 8123 di Home
/// Assistant e poi quella del web. Vuoto: non è un indirizzo.
pub fn addresses(typed: &str) -> Vec<String> {
    let t = typed.trim();
    let (scheme, host) = match t.split_once("://") {
        Some((s, h)) if s.eq_ignore_ascii_case("http") => ("http", h),
        Some((s, h)) if s.eq_ignore_ascii_case("https") => ("https", h),
        Some(_) => return Vec::new(),
        None => ("http", t),
    };
    let host = host.split('/').next().unwrap_or("").trim_end_matches(':');
    let (name, port) = host.split_once(':').map_or((host, None), |(n, p)| (n, Some(p)));
    let good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    if name.is_empty() || !name.chars().all(good) || port.is_some_and(|p| p.parse::<u16>().is_err()) {
        return Vec::new();
    }
    match (port, scheme) {
        (Some(p), _) => [format!("{scheme}://{name}:{p}")].into(),
        (None, "https") => [format!("https://{name}"), format!("https://{name}:8123")].into(),
        _ => [format!("http://{name}:8123"), format!("http://{name}")].into(),
    }
}

/// Dopo la password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    In(Tokens),
    /// Serve anche il codice a tempo (l'accesso in due passi): si risponde con [`code`].
    Code(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tokens {
    /// Da ricordare: apre la casa finché non lo si revoca.
    pub refresh: String,
    /// Per collegarsi adesso: dura mezz'ora.
    pub access: String,
}

const JSON: &str = "application/json";
const FORM: &str = "application/x-www-form-urlencoded";

fn options() -> Options<'static> {
    Options { accept: JSON, most: 64 << 10, hops: 0, ..Options::default() }
}

fn text(r: &Response) -> &str {
    core::str::from_utf8(&r.body).unwrap_or("")
}

/// Per un campo di un modulo (`application/x-www-form-urlencoded`).
fn form(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Comincia un accesso: il numero del modulo da riempire. Serve anche a sapere se lì c'è Home Assistant.
pub async fn begin(c: &mut impl Connect, base: &str) -> Result<String, Trouble> {
    let body = format!(r#"{{"client_id":"{base}/","handler":["homeassistant",null],"redirect_uri":"{base}/?auth_callback=1"}}"#);
    let r = rusty_web::post(c, &format!("{base}/auth/login_flow"), JSON, body.as_bytes(), &options()).await?;
    if r.status() != 200 {
        return Err(Trouble::Server(r.status()));
    }
    Json::parse(text(&r)).and_then(|j| j.get("flow_id")?.str()).map(|s| s.into_owned()).ok_or(Trouble::Server(200))
}

/// Risponde al modulo `flow` con nome utente e password.
pub async fn password(c: &mut impl Connect, base: &str, flow: &str, user: &str, password: &str) -> Result<Step, Trouble> {
    answer(c, base, flow, &format!(r#""username":{},"password":{}"#, quote(user), quote(password))).await
}

/// Risponde col codice a tempo.
pub async fn code(c: &mut impl Connect, base: &str, flow: &str, code: &str) -> Result<Step, Trouble> {
    answer(c, base, flow, &format!(r#""code":{}"#, quote(code.trim()))).await
}

async fn answer(c: &mut impl Connect, base: &str, flow: &str, fields: &str) -> Result<Step, Trouble> {
    let body = format!(r#"{{"client_id":"{base}/",{fields}}}"#);
    let r = rusty_web::post(c, &format!("{base}/auth/login_flow/{flow}"), JSON, body.as_bytes(), &options()).await?;
    if r.status() != 200 {
        return Err(Trouble::Server(r.status()));
    }
    let j = Json::parse(text(&r)).ok_or(Trouble::Server(200))?;
    let field = |k: &str| j.get(k).and_then(|v| v.str());
    match field("type").as_deref() {
        Some("create_entry") => {
            let code = field("result").ok_or(Trouble::Server(200))?;
            let body = format!("grant_type=authorization_code&code={}&client_id={}", form(&code), form(&format!("{base}/")));
            let r = rusty_web::post(c, &format!("{base}/auth/token"), FORM, body.as_bytes(), &options()).await?;
            let j = token(&r)?;
            let get = |k: &str| j.get(k).and_then(|v| v.str()).map(|s| s.into_owned()).ok_or(Trouble::Server(200));
            Ok(Step::In(Tokens { refresh: get("refresh_token")?, access: get("access_token")? }))
        }
        Some("form") => {
            let errors = j.get("errors").is_some_and(|e| e.members().next().is_some());
            match (errors, field("step_id").as_deref()) {
                (true, _) => Err(Trouble::Wrong),
                (false, Some("mfa")) => Ok(Step::Code(flow.into())),
                _ => Err(Trouble::Server(200)),
            }
        }
        // Troppi codici sbagliati: il server chiude il modulo.
        Some("abort") => Err(Trouble::Wrong),
        _ => Err(Trouble::Server(200)),
    }
}

fn token(r: &Response) -> Result<Json<'_>, Trouble> {
    match r.status() {
        200 => Json::parse(text(r)).ok_or(Trouble::Server(200)),
        400 | 403 => Err(Trouble::Denied),
        s => Err(Trouble::Server(s)),
    }
}

/// Un token breve nuovo. [`Trouble::Denied`]: il server ha dimenticato questo tablet, si rientra con la password.
pub async fn renew(c: &mut impl Connect, base: &str, refresh: &str) -> Result<String, Trouble> {
    let body = format!("grant_type=refresh_token&refresh_token={}&client_id={}", form(refresh), form(&format!("{base}/")));
    let r = rusty_web::post(c, &format!("{base}/auth/token"), FORM, body.as_bytes(), &options()).await?;
    token(&r)?.get("access_token").and_then(|v| v.str()).map(|s| s.into_owned()).ok_or(Trouble::Server(200))
}

/// "Scollega": il server dimentica il refresh token e tutto ciò che ha dato.
pub async fn revoke(c: &mut impl Connect, base: &str, refresh: &str) -> Result<(), Trouble> {
    let body = format!("token={}", form(refresh));
    rusty_web::post(c, &format!("{base}/auth/revoke"), FORM, body.as_bytes(), &options()).await?;
    Ok(())
}

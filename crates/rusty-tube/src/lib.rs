//! YouTube senza account (piano Y, via scelta da Tiziano il 2026-12-19: le richieste interne del sito, come NewPipe e
//! Invidious, sapendo che è contro le condizioni d'uso di YouTube).
//!
//! - **Ricerca**: `POST /youtubei/v1/search` col cliente `WEB`, filtro "solo video"; le voci sono `videoRenderer`
//!   (o `lockupViewModel`, la forma nuova). Fonti: yt-dlp (`extractor/youtube/_base.py`, `_search.py`, `_tab.py`) e
//!   NewPipeExtractor (`YoutubeParsingHelper`, `YoutubeSearchExtractor`).
//! - **Canali**: i feed Atom pubblici (`/feeds/videos.xml`), letti da `rusty-feed`: senza quota e stabili.
//! - **Miniature**: `i.ytimg.com/vi/ID/mqdefault.jpg`, JPEG 320×180, per il decodificatore del chip.
//!
//! Le richieste interne cambiano quando YouTube rifà il sito: stanno tutte qui, con prove su risposte scritte a mano
//! con la forma di quelle vere (mai risposte vere nel progetto: sono testi di altri e portano l'IP di chi chiede).

#![no_std]
#![allow(async_fn_in_trait)]

extern crate alloc;

pub use rusty_web::json;
pub mod lang;
pub mod watch;

use alloc::{format, string::String, vec::Vec};
use json::Json;
use rusty_web::{Connect, Error, Options};

/// Il cliente che si presenta: il sito per computer. Versione di yt-dlp del luglio 2026 (`_base.py`); il server accetta
/// anche versioni un po' vecchie, ma va rinfrescata quando smette.
pub const CLIENT_VERSION: &str = "2.20260708.00.00";

/// Il filtro "solo video" della ricerca (yt-dlp, `_search.py`: `_SEARCH_PARAMS`).
pub const ONLY_VIDEOS: &str = "EgIQAfABAQ==";

const SEARCH: &str = "https://www.youtube.com/youtubei/v1/search?prettyPrint=false";

/// Un video in un elenco.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Video {
    pub id: String,
    pub title: String,
    pub channel: String,
    /// `UC…`.
    pub channel_id: String,
    /// Secondi; `None` per le dirette.
    pub length: Option<u32>,
    pub views: Option<u64>,
    /// "3 settimane fa", nella lingua chiesta: YouTube non dà la data in ricerca.
    pub age: String,
    /// Un pezzo della descrizione, quello che la ricerca mostra.
    pub snippet: String,
    /// Pubblicato, in secondi dal 1970: c'è nei feed dei canali, non in ricerca.
    pub when: Option<i64>,
}

impl Video {
    /// La lingua più probabile del video, da titolo e descrizione ([`lang::guess`]).
    pub fn language(&self) -> Option<u32> {
        lang::guess(&self.title).or_else(|| lang::guess(&self.snippet))
    }
}

impl Video {
    pub fn thumbnail(&self) -> String {
        thumbnail(&self.id)
    }
}

/// Una pagina di risultati, e il gettone per la successiva.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub videos: Vec<Video>,
    pub next: Option<String>,
}

/// La miniatura JPEG 320×180 di un video.
pub fn thumbnail(id: &str) -> String {
    format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")
}

/// Il feed di un canale: gli ultimi 15 video.
pub fn channel_feed(channel: &str) -> String {
    format!("https://www.youtube.com/feeds/videos.xml?channel_id={channel}")
}

/// Il feed dei soli video lunghi di un canale: niente Shorts e niente dirette (la playlist `UULF` + l'ID senza `UC`).
pub fn long_videos_feed(channel: &str) -> String {
    format!("https://www.youtube.com/feeds/videos.xml?playlist_id=UULF{}", channel.strip_prefix("UC").unwrap_or(channel))
}

/// Gli ultimi video di un canale, dal suo feed pubblico; `long` solo i video lunghi. `etag` evita di riscaricare un
/// feed che non è cambiato: allora torna `None`.
pub async fn channel(c: &mut impl Connect, id: &str, long: bool, etag: Option<&str>) -> Result<Option<(rusty_feed::Feed, Option<String>)>, Error> {
    let url = if long { long_videos_feed(id) } else { channel_feed(id) };
    let o = Options { accept: "application/atom+xml, application/xml", etag, ..Options::default() };
    let r = rusty_web::get(c, &url, &o).await?;
    match r.status() {
        304 => Ok(None),
        200 => {
            let feed = rusty_feed::parse(&r.body).ok_or(Error::Strange)?;
            Ok(Some((feed, r.head.get("etag").map(String::from))))
        }
        _ => Err(Error::Strange),
    }
}

/// Il corpo di una ricerca: o una domanda nuova, o il gettone della pagina dopo. `lang` e `region` come `it` e `IT`.
pub fn search_body(query: &str, next: Option<&str>, lang: &str, region: &str) -> String {
    let mut b = format!(
        r#"{{"context":{{"client":{{"clientName":"WEB","clientVersion":"{CLIENT_VERSION}","hl":"{}","gl":"{}","timeZone":"UTC","utcOffsetMinutes":0}}}},"#,
        escape(lang),
        escape(region)
    );
    match next {
        Some(t) => b.push_str(&format!(r#""continuation":"{}"}}"#, escape(t))),
        None => b.push_str(&format!(r#""query":"{}","params":"{ONLY_VIDEOS}"}}"#, escape(query))),
    }
    b
}

/// Una stringa per il JSON.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Lingua (`hl`) e paese (`gl`) da chiedere a YouTube per la lingua del sistema, numerata come `Start::language`
/// (italiano, inglese, tedesco, francese, spagnolo, cinese, russo). YouTube mette davanti i video in quella lingua e di
/// quel paese. Nelle risposte non c'è la lingua di ogni video, e titoli e descrizioni arrivano spesso già tradotti
/// nella lingua chiesta (visto nelle risposte del 2026-12-19): per questo l'ordine resta il suo.
pub fn locale(language: u32) -> (&'static str, &'static str) {
    match language {
        1 => ("en", "US"),
        2 => ("de", "DE"),
        3 => ("fr", "FR"),
        4 => ("es", "ES"),
        // Col paese CN la ricerca torna vuota (provato il 2026-12-19: YouTube lì non c'è); Singapore usa il cinese
        // semplificato, come il sistema, e risponde.
        5 => ("zh-CN", "SG"),
        6 => ("ru", "RU"),
        _ => ("it", "IT"),
    }
}

/// Cerca: una pagina di circa 20 video, coi video nella lingua del sistema davanti (chiesti a YouTube con
/// [`locale`], poi riordinati con [`prefer`]).
pub async fn search(c: &mut impl Connect, query: &str, next: Option<&str>, language: u32) -> Result<Page, Error> {
    let (lang, region) = locale(language);
    let body = search_body(query, next, lang, region);
    let o = Options { accept: "application/json", ..Options::default() };
    let r = rusty_web::post(c, SEARCH, "application/json", body.as_bytes(), &o).await?;
    if r.status() != 200 {
        return Err(Error::Strange);
    }
    let text = core::str::from_utf8(&r.body).map_err(|_| Error::Strange)?;
    let mut page = parse_search(text);
    prefer(&mut page.videos, language);
    Ok(page)
}

/// Mette davanti i video nella lingua del sistema; dentro ai due gruppi resta l'ordine di YouTube.
pub fn prefer(videos: &mut [Video], language: u32) {
    let language = if language > 6 { 0 } else { language };
    videos.sort_by_key(|v| v.language() != Some(language));
}

/// Legge una risposta della ricerca, prima pagina o successive: le voci si cercano ovunque stiano, così un riordino
/// delle sezioni non rompe niente.
///
/// Il gettone della pagina dopo è solo quello di `continuationItemRenderer`, in fondo alla lista: dalla seconda pagina
/// in poi YouTube mette prima altri `continuationCommand`, quelli dei filtri ("Shorts", "Più recenti"), che portano a
/// un'altra ricerca. Seguendo quelli la terza pagina non aveva video, e l'app ne chiedeva all'infinito.
pub fn parse_search(text: &str) -> Page {
    let mut page = Page::default();
    json::each(text, &["videoRenderer", "lockupViewModel", "continuationItemRenderer"], |key, v| match key {
        "videoRenderer" => page.videos.extend(video(v)),
        "lockupViewModel" => page.videos.extend(lockup(v)),
        _ => {
            if let Some(t) = v.at(&["continuationEndpoint", "continuationCommand", "token"]).and_then(Json::str) {
                page.next = Some(t.into_owned());
            }
        }
    });
    page
}

/// Il testo di un campo di YouTube: `simpleText`, o i pezzi di `runs` uniti, o `content` (forma nuova).
fn text(v: Option<Json>) -> String {
    let Some(v) = v else { return String::new() };
    if let Some(s) = v.str() {
        return s.into_owned();
    }
    if let Some(s) = v.get("simpleText").or(v.get("content")).and_then(Json::str) {
        return s.into_owned();
    }
    let mut out = String::new();
    for run in v.get("runs").into_iter().flat_map(Json::items) {
        if let Some(t) = run.get("text").and_then(Json::str) {
            out.push_str(&t);
        }
    }
    out
}

fn video(v: Json) -> Option<Video> {
    let id = v.get("videoId")?.str()?.into_owned();
    let byline = v.get("ownerText").or(v.get("longBylineText")).or(v.get("shortBylineText"));
    let channel_id = byline
        .and_then(|b| b.at(&["runs", "0", "navigationEndpoint", "browseEndpoint", "browseId"]))
        .and_then(Json::str)
        .map(|s| s.into_owned())
        .unwrap_or_default();
    Some(Video {
        id,
        title: text(v.get("title")),
        channel: text(byline),
        channel_id,
        length: duration(&text(v.get("lengthText"))),
        views: count(&text(v.get("viewCountText"))),
        age: text(v.get("publishedTimeText")),
        snippet: v.at(&["detailedMetadataSnippets", "0", "snippetText"]).map(|s| text(Some(s))).unwrap_or_default(),
        when: None,
    })
}

/// La forma nuova delle voci (yt-dlp, `_tab.py`: `_extract_lockup_view_model`).
fn lockup(v: Json) -> Option<Video> {
    if v.get("contentType").and_then(Json::str).as_deref() != Some("LOCKUP_CONTENT_TYPE_VIDEO") {
        return None;
    }
    let id = v.get("contentId")?.str()?.into_owned();
    let meta = v.at(&["metadata", "lockupMetadataViewModel"]);
    let title = text(meta.and_then(|m| m.get("title")));
    let rows = meta.and_then(|m| m.at(&["metadata", "contentMetadataViewModel", "metadataRows"]));
    let mut parts = rows.into_iter().flat_map(Json::items).flat_map(|r| r.get("metadataParts").into_iter().flat_map(Json::items));
    let first = parts.next();
    let channel = text(first.and_then(|p| p.get("text")));
    let channel_id = first
        .and_then(|p| p.at(&["text", "commandRuns", "0", "onTap", "innertubeCommand", "browseEndpoint", "browseId"]))
        .and_then(Json::str)
        .map(|s| s.into_owned())
        .unwrap_or_default();
    let (mut views, mut age) = (None, String::new());
    for p in parts {
        let t = text(p.get("text"));
        if views.is_none() && let Some(n) = count(&t) {
            views = Some(n);
        } else if age.is_empty() {
            age = t;
        }
    }
    let mut length = None;
    json::each(v.0, &["thumbnailBadgeViewModel"], |_, b| length = length.or_else(|| duration(&text(b.get("text")))));
    Some(Video { id, title, channel, channel_id, length, views, age, ..Video::default() })
}

/// `20:58` o `1:02:03` in secondi.
pub fn duration(t: &str) -> Option<u32> {
    let mut total = 0u32;
    let mut parts = 0;
    for p in t.trim().split(':') {
        total = total.checked_mul(60)?.checked_add(p.parse().ok()?)?;
        parts += 1;
    }
    (parts >= 2).then_some(total)
}

/// Le cifre di "2.771.680 visualizzazioni" o "1,234 views". Le forme brevi ("1,2 Mln") non sono un conteggio esatto e
/// non si leggono: in ricerca c'è sempre quella lunga.
pub fn count(t: &str) -> Option<u64> {
    let digits = t.split(|c: char| c.is_whitespace()).find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
    if digits.chars().any(|c| !c.is_ascii_digit() && c != '.' && c != ',' && c != '\u{a0}' && c != '\'') {
        return None;
    }
    let n: String = digits.chars().filter(char::is_ascii_digit).collect();
    n.parse().ok()
}

#[cfg(test)]
mod tests;

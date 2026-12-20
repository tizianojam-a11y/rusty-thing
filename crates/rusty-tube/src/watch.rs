//! Un video da guardare: i dettagli e i flussi (`POST /youtubei/v1/player`), e la playlist mista dei canali seguiti.
//!
//! Il cliente è quello dei creatori per iPhone ([`IOS_PRODUCER`]), e se non va quello Android: rispondono con gli indirizzi
//! dei flussi già pronti, senza la firma da sciogliere
//! col JavaScript del sito (provato il 2026-12-20: `WEB` chiede di ricaricare la pagina, `ANDROID_VR` e `TVHTML5`
//! vogliono l'accesso, `ANDROID` e `IOS` rispondono; i pezzi si scaricano a ~38 Mbit/s, senza freno). Fonti: yt-dlp
//! (`extractor/youtube/_base.py`, `INNERTUBE_CLIENTS`) e NewPipeExtractor (`YoutubeStreamExtractor`).
//!
//! I flussi sono MP4 a frammenti (DASH): video H.264 "Main" (CABAC e quadri B) senza suono, e il suono AAC a parte.

use super::{Video, escape, locale, text};
use crate::json::Json;
use alloc::{format, string::String, vec::Vec};
use rusty_web::{Connect, Error, Options};

/// La versione dell'app Android che ci si presenta (yt-dlp, marzo 2025: il server l'accetta ancora a dicembre 2026).
pub const ANDROID_VERSION: &str = "20.10.38";

pub const PLAYER: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";

/// Un flusso: solo video o solo suono.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stream {
    pub itag: u32,
    /// `video/mp4`, `audio/mp4`, `video/webm`…
    pub mime: String,
    /// `avc1.4D401E`, `mp4a.40.2`, `opus`…
    pub codecs: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Bit al secondo, in media.
    pub bitrate: u32,
    pub size: u64,
    /// Byte della testa (`moov`) e dell'indice dei frammenti (`sidx`), primo e ultimo compresi.
    pub init: Option<(u64, u64)>,
    pub index: Option<(u64, u64)>,
    pub url: String,
}

impl Stream {
    /// Video H.264 in MP4: quello che sa sciogliere la scheda.
    pub fn is_avc(&self) -> bool {
        self.mime == "video/mp4" && self.codecs.starts_with("avc1")
    }

    /// Suono AAC-LC in MP4 (`mp4a.40.2`; il `.5` è HE-AAC).
    pub fn is_aac_lc(&self) -> bool {
        self.mime == "audio/mp4" && self.codecs == "mp4a.40.2"
    }

    /// L'indirizzo di un pezzo, primo e ultimo byte compresi: col parametro `range`, che non chiede intestazioni.
    pub fn piece(&self, from: u64, to: u64) -> String {
        format!("{}&range={from}-{to}", self.url)
    }
}

/// Il video aperto.
#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    pub video: Video,
    /// La descrizione intera.
    pub description: String,
    /// Si può guardare; se no, il perché detto da YouTube.
    pub playable: Result<(), String>,
    pub live: bool,
    pub streams: Vec<Stream>,
}

impl Details {
    /// Il video H.264 più alto che non supera `most` righe, e il suono AAC-LC più ricco.
    pub fn pick(&self, most: u32) -> (Option<&Stream>, Option<&Stream>) {
        let video = self.streams.iter().filter(|s| s.is_avc() && s.height <= most).max_by_key(|s| (s.height, s.bitrate));
        let sound = self.streams.iter().filter(|s| s.is_aac_lc()).max_by_key(|s| s.bitrate);
        (video, sound)
    }
}

/// Chi ci si presenta a `player`: nome e versione dell'app, il suo numero, e le altre voci di `context.client`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Client {
    pub name: &'static str,
    pub version: &'static str,
    pub number: &'static str,
    /// Voci JSON in più, già scritte, che cominciano con la virgola.
    pub extra: &'static str,
}

/// L'app Android. Da dicembre 2026 molti video, senza il gettone di prova (PO token), si fermano dopo il primo minuto.
pub const ANDROID: Client =
    Client { name: "ANDROID", version: ANDROID_VERSION, number: "3", extra: r#","androidSdkVersion":30,"osName":"Android","osVersion":"11""# };
/// L'app dei creatori per iPhone (yt-dlp `ios_producer`, luglio 2026): niente gettone per i flussi, solo H.264 e AAC.
pub const IOS_PRODUCER: Client = Client { name: "IOS_PRODUCER", version: "0.147.945", number: "92", extra: r#","deviceMake":"Apple","deviceModel":"iPhone16,2""# };
/// Il visore di Apple (yt-dlp `visionos`, luglio 2026): niente gettone per i flussi.
pub const VISIONOS: Client =
    Client { name: "VISIONOS", version: "1.02", number: "101", extra: r#","deviceModel":"RealityDevice17,1","osName":"visionOS","osVersion":"26.5.23O471""# };

/// Il corpo della richiesta, col cliente Android.
pub fn player_body(id: &str, language: u32) -> String {
    player_body_as(&ANDROID, id, language)
}

/// Il corpo della richiesta, col cliente `c`.
pub fn player_body_as(c: &Client, id: &str, language: u32) -> String {
    let (hl, gl) = locale(language);
    format!(
        r#"{{"context":{{"client":{{"clientName":"{}","clientVersion":"{}"{},"hl":"{hl}","gl":"{gl}"}}}},"videoId":"{}","contentCheckOk":true,"racyCheckOk":true}}"#,
        c.name,
        c.version,
        c.extra,
        escape(id)
    )
}

/// Chiede dettagli e flussi di un video: prima come [`IOS_PRODUCER`], che non chiede il gettone di prova; se non dà un
/// video da guardare, come [`ANDROID`]. Con `ANDROID` molti video si fermano dopo il primo minuto: il server rifiuta (403)
/// ogni pezzo oltre i primi ~2,7 MB del file, comunque lo si chieda (provato dal PC il 2026-12-20, anche con pause e
/// partendo a metà); con `IOS_PRODUCER` lo stesso video si scarica anche a 100 MB dall'inizio.
pub async fn details(c: &mut impl Connect, id: &str, language: u32) -> Result<Details, Error> {
    match details_as(c, &IOS_PRODUCER, id, language).await {
        Ok(d) if d.playable.is_ok() && d.streams.iter().any(Stream::is_avc) => Ok(d),
        _ => details_as(c, &ANDROID, id, language).await,
    }
}

/// Come [`details`], presentandosi come `client`.
pub async fn details_as(c: &mut impl Connect, client: &Client, id: &str, language: u32) -> Result<Details, Error> {
    let body = player_body_as(client, id, language);
    let headers = [("X-YouTube-Client-Name", client.number), ("X-YouTube-Client-Version", client.version)];
    let o = Options { accept: "application/json", most: 2 << 20, headers: &headers, ..Options::default() };
    let r = rusty_web::post(c, PLAYER, "application/json", body.as_bytes(), &o).await?;
    if r.status() != 200 {
        return Err(Error::Strange);
    }
    parse_details(core::str::from_utf8(&r.body).map_err(|_| Error::Strange)?).ok_or(Error::Strange)
}

fn number(v: Option<Json>) -> Option<u64> {
    let v = v?;
    v.str().and_then(|s| s.parse().ok()).or_else(|| v.number().map(|n| n as u64))
}

fn range(v: Option<Json>) -> Option<(u64, u64)> {
    let v = v?;
    Some((number(v.get("start"))?, number(v.get("end"))?))
}

/// Legge la risposta di `player`.
pub fn parse_details(text_: &str) -> Option<Details> {
    let root = Json::parse(text_)?;
    let d = root.get("videoDetails")?;
    let status = root.at(&["playabilityStatus", "status"]).and_then(Json::str);
    let playable = match status.as_deref() {
        Some("OK") => Ok(()),
        _ => Err(root.at(&["playabilityStatus", "reason"]).map(|r| text(Some(r))).unwrap_or_default()),
    };
    let video = Video {
        id: d.get("videoId")?.str()?.into_owned(),
        title: text(d.get("title")),
        channel: text(d.get("author")),
        channel_id: text(d.get("channelId")),
        length: number(d.get("lengthSeconds")).map(|n| n as u32).filter(|&n| n > 0),
        views: number(d.get("viewCount")),
        ..Video::default()
    };
    let live = d.get("isLiveContent").is_some_and(|v| v.0 == "true");
    let mut streams = Vec::new();
    if let Some(sd) = root.get("streamingData") {
        for f in sd.get("adaptiveFormats").into_iter().flat_map(Json::items) {
            // Gli indirizzi cifrati (`signatureCipher`) vorrebbero il JavaScript del sito: si saltano.
            let Some(url) = f.get("url").and_then(Json::str) else { continue };
            let mime = text(f.get("mimeType"));
            let (kind, codecs) = match mime.split_once(';') {
                Some((k, rest)) => (k.trim().into(), rest.split_once("codecs=").map(|c| c.1.trim_matches(|c| c == '"' || c == ' ').into()).unwrap_or_default()),
                None => (mime.clone(), String::new()),
            };
            streams.push(Stream {
                itag: number(f.get("itag")).unwrap_or(0) as u32,
                mime: kind,
                codecs,
                width: number(f.get("width")).unwrap_or(0) as u32,
                height: number(f.get("height")).unwrap_or(0) as u32,
                fps: number(f.get("fps")).unwrap_or(0) as u32,
                bitrate: number(f.get("bitrate")).unwrap_or(0) as u32,
                size: number(f.get("contentLength")).unwrap_or(0),
                init: range(f.get("initRange")),
                index: range(f.get("indexRange")),
                url: url.into_owned(),
            });
        }
    }
    Some(Details { video, description: text(d.get("shortDescription")), playable, live, streams })
}

/// I video di un feed di canale come voci della lista.
pub fn from_feed(feed: &rusty_feed::Feed) -> Vec<Video> {
    feed.items
        .iter()
        .filter_map(|i| {
            Some(Video {
                id: i.video.clone()?,
                title: i.title.clone(),
                channel: if i.author.is_empty() { feed.title.clone() } else { i.author.clone() },
                channel_id: i.channel.clone().unwrap_or_default(),
                views: i.views,
                when: i.published,
                snippet: i.summary.chars().take(300).collect(),
                ..Video::default()
            })
        })
        .collect()
}

/// La playlist mista: a giri, dal più recente; ogni canale al massimo `per` video, così uno che pubblica tanto non
/// copre gli altri. `feeds` sono i video di ogni canale, anche disordinati.
pub fn mix(mut feeds: Vec<Vec<Video>>, per: usize) -> Vec<Video> {
    for f in feeds.iter_mut() {
        f.sort_by_key(|v| core::cmp::Reverse(v.when.unwrap_or(i64::MIN)));
        f.truncate(per);
    }
    let mut all: Vec<Video> = feeds.into_iter().flatten().collect();
    all.sort_by_key(|v| core::cmp::Reverse(v.when.unwrap_or(i64::MIN)));
    let mut seen = Vec::<&str>::new();
    let mut out = Vec::with_capacity(all.len());
    for v in all.iter() {
        if !seen.contains(&v.id.as_str()) {
            seen.push(&v.id);
            out.push(v.clone());
        }
    }
    out
}

/// Quanto tempo fa, detto in breve: "3 ore", "2 giorni". `now` e `when` in secondi dal 1970.
pub fn ago(now: i64, when: i64, english: bool) -> String {
    let s = (now - when).max(0);
    let (n, it, en) = match s {
        0..3600 => ((s / 60).max(1), ["minuto", "minuti"], ["minute", "minutes"]),
        3600..86_400 => (s / 3600, ["ora", "ore"], ["hour", "hours"]),
        86_400..2_592_000 => (s / 86_400, ["giorno", "giorni"], ["day", "days"]),
        2_592_000..31_536_000 => (s / 2_592_000, ["mese", "mesi"], ["month", "months"]),
        _ => (s / 31_536_000, ["anno", "anni"], ["year", "years"]),
    };
    let w = if english { en } else { it }[(n != 1) as usize];
    if english { format!("{n} {w} ago") } else { format!("{n} {w} fa") }
}

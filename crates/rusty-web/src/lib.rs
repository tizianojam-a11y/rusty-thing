//! Il client HTTP/1.1 delle app (tappa D1): GET su TLS 1.3, rinvii, risposte a pezzi, gzip, tempo massimo, limite di
//! grandezza, `ETag` e `If-Modified-Since` per non riscaricare ciò che non è cambiato (RFC 9110 e 9112).
//!
//! Il client non sa che cosa sia una rete: parla con un [`Connect`], che apre un [`Wire`] verso un nome. Sulla scheda e
//! nel simulatore è [`net::Net`] (feature `net`: presa di `rusty-sdk`, cifratura di `rusty-tls`); nelle prove è un
//! server finto. Ogni richiesta usa un collegamento suo e lo chiude (`Connection: close`): semplice, e i feed e le
//! API che servono alle app sono pochi e piccoli.

#![no_std]
// Le app girano su un solo filo: ai futuri non serve `Send`.
#![allow(async_fn_in_trait)]

extern crate alloc;

pub mod body;
pub mod json;
#[cfg(feature = "net")]
pub mod net;
pub mod url;
pub mod ws;

use alloc::{format, string::String, vec, vec::Vec};
pub use body::Head;
use body::{Body, gunzip};
pub use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// L'indirizzo non è `http` o `https`, o non si legge.
    Url,
    /// La rete: nome che non esiste, nessuno risponde, rete assente.
    Net,
    /// La cifratura: certificato sbagliato, ora mancante.
    Tls,
    /// Il server non parla HTTP/1.1 come si deve.
    Strange,
    /// Il corpo supera il limite.
    TooBig,
    /// Il collegamento si è chiuso prima della fine del corpo.
    Cut,
    /// Troppi rinvii di fila.
    Hops,
    /// Tempo scaduto.
    Late,
    /// Il gzip è rotto.
    Gzip,
}

/// Un collegamento aperto.
pub trait Wire {
    /// Aspetta almeno un byte. `Ok(0)`: l'altra parte ha chiuso.
    async fn read(&mut self, to: &mut [u8]) -> Result<usize, Error>;
    async fn write(&mut self, from: &[u8]) -> Result<(), Error>;
}

/// Chi apre i collegamenti, e sa che ora è.
pub trait Connect {
    type Wire: Wire;
    async fn open(&mut self, url: &Url) -> Result<Self::Wire, Error>;
    /// Microsecondi da un momento qualunque: servono solo le differenze.
    fn now(&self) -> u64;
}

/// Come fare una richiesta.
#[derive(Clone, Debug)]
pub struct Options<'a> {
    /// Byte massimi del corpo, aperto il gzip.
    pub most: usize,
    /// Rinvii seguiti al massimo (i browser ne seguono 20; un feed ne fa uno o due).
    pub hops: u8,
    /// Tempo massimo di tutta la richiesta, rinvii compresi, in microsecondi.
    pub patience: u64,
    /// Il valore di `Accept`.
    pub accept: &'a str,
    /// L'`ETag` della copia che si ha: se non è cambiato il server risponde 304 senza corpo.
    pub etag: Option<&'a str>,
    /// Il `Last-Modified` della copia che si ha, per i server senza `ETag`.
    pub modified: Option<&'a str>,
    /// Altre intestazioni, nome e valore.
    pub headers: &'a [(&'a str, &'a str)],
    /// Dove mettere il corpo, se lo si ha già: chi scarica pezzi grossi di continuo riusa sempre gli stessi due posti, e la
    /// memoria non si frammenta. Si prende all'arrivo della testa; se manca, il corpo se ne fa uno.
    pub room: Option<&'a Room>,
}

/// Un posto per il corpo di una risposta, da riusare: vedi [`Options::room`].
#[derive(Default)]
pub struct Room(pub core::cell::Cell<Vec<u8>>);

impl core::fmt::Debug for Room {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Room")
    }
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self { most: 4 << 20, hops: 5, patience: 20_000_000, accept: "*/*", etag: None, modified: None, headers: &[], room: None }
    }
}

/// Una risposta intera.
#[derive(Clone, Debug)]
pub struct Response {
    /// L'indirizzo dopo i rinvii.
    pub url: Url,
    pub head: Head,
    /// Il corpo, già aperto se era in gzip. Vuoto per 304.
    pub body: Vec<u8>,
}

impl Response {
    pub fn status(&self) -> u16 {
        self.head.status
    }

    /// 304: la copia che si ha è ancora buona.
    pub fn unchanged(&self) -> bool {
        self.head.status == 304
    }
}

/// Byte chiesti alla rete per volta.
const BITE: usize = 4096;

/// Chi siamo, per i server. Generico: niente che dica chi usa il tablet.
const AGENT: &str = "rusty-thing/0.1";

/// Un corpo da spedire: tipo e byte.
pub type Sent<'a> = Option<(&'a str, &'a [u8])>;

/// Scarica un indirizzo seguendo i rinvii.
pub async fn get(c: &mut impl Connect, url: &str, o: &Options<'_>) -> Result<Response, Error> {
    fetch(c, url, None, o).await
}

/// Spedisce un corpo (`POST`) e legge la risposta. Dopo un rinvio 301, 302 o 303 si continua con un `GET` senza corpo,
/// come i browser (RFC 9110, 15.4); dopo 307 e 308 il corpo si rispedisce.
pub async fn post(c: &mut impl Connect, url: &str, kind: &str, body: &[u8], o: &Options<'_>) -> Result<Response, Error> {
    fetch(c, url, Some((kind, body)), o).await
}

async fn fetch(c: &mut impl Connect, url: &str, mut sent: Sent<'_>, o: &Options<'_>) -> Result<Response, Error> {
    let deadline = c.now().saturating_add(o.patience);
    let mut url = Url::parse(url).ok_or(Error::Url)?;
    for _ in 0..=o.hops {
        let r = once(c, &url, sent, o, deadline).await?;
        if matches!(r.head.status, 301 | 302 | 303 | 307 | 308) {
            let to = r.head.get("location").ok_or(Error::Strange)?;
            url = url.join(to).ok_or(Error::Url)?;
            if r.head.status < 307 {
                sent = None;
            }
            continue;
        }
        return Ok(r);
    }
    Err(Error::Hops)
}

/// La testa della richiesta.
pub fn request(url: &Url, sent: Sent<'_>, o: &Options<'_>) -> String {
    let host = if url.host.contains(':') { format!("[{}]", url.host) } else { url.host.clone() };
    let host = if url.default_port() { host } else { format!("{host}:{}", url.port) };
    let method = if sent.is_some() { "POST" } else { "GET" };
    let mut r = format!(
        "{method} {} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {AGENT}\r\nAccept: {}\r\nAccept-Encoding: gzip\r\nConnection: close\r\n",
        url.path, o.accept
    );
    if let Some((kind, body)) = sent {
        r.push_str(&format!("Content-Type: {kind}\r\nContent-Length: {}\r\n", body.len()));
    }
    for (name, value) in o.headers {
        r.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(e) = o.etag {
        r.push_str(&format!("If-None-Match: {e}\r\n"));
    }
    if let Some(m) = o.modified {
        r.push_str(&format!("If-Modified-Since: {m}\r\n"));
    }
    r.push_str("\r\n");
    r
}

async fn once(c: &mut impl Connect, url: &Url, sent: Sent<'_>, o: &Options<'_>, deadline: u64) -> Result<Response, Error> {
    let mut wire = c.open(url).await?;
    let mut out = request(url, sent, o).into_bytes();
    if let Some((_, body)) = sent {
        out.extend_from_slice(body);
    }
    wire.write(&out).await?;
    let mut bite = vec![0; BITE];
    let mut all = Vec::new();
    // La testa; le risposte 1xx (100 Continue, 103 Early Hints) si saltano.
    let (head, mut rest) = loop {
        if c.now() > deadline {
            return Err(Error::Late);
        }
        if let Some((head, at)) = Head::parse(&all)? {
            if head.status < 200 {
                all.drain(..at);
                continue;
            }
            all.drain(..at);
            break (head, all);
        }
        let n = wire.read(&mut bite).await?;
        if n == 0 {
            return Err(Error::Cut);
        }
        all.extend_from_slice(&bite[..n]);
    };
    // Compresso, il corpo può essere al più grande quanto il limite.
    let mut body = Body::new_in(head.framing()?, o.most, o.room.map(|r| r.0.take()));
    body.feed(&rest)?;
    rest.clear();
    while !body.done() {
        if c.now() > deadline {
            return Err(Error::Late);
        }
        let n = wire.read(&mut bite).await?;
        if n == 0 {
            body.closed()?;
            break;
        }
        body.feed(&bite[..n])?;
    }
    let data = if head.gzip() && !body.out.is_empty() { gunzip(&body.out, o.most)? } else { body.out };
    Ok(Response { url: url.clone(), head, body: data })
}

#[cfg(test)]
mod tests;

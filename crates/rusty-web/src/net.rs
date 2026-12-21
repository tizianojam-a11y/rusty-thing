//! La rete vera delle app: presa TCP di `rusty-sdk`, e sopra la cifratura di `rusty-tls` per `https`.

use crate::{Connect, Error, Url, Wire};
use alloc::{string::String, vec::Vec};
use rusty_sdk::{aside::Shared, net};
use rusty_tls::Trust;

/// Apre collegamenti dall'app, coi certificati che si fidano del web ([`Trust::web`]) o di chi si vuole.
pub struct Net {
    pub trust: Trust,
}

impl Net {
    pub fn web() -> Self {
        // Le autorità sono quasi 150: la lista si fa una volta sola.
        static WEB: Shared<Option<Trust>> = Shared::new(None);
        let trust = WEB.with(|t| t.clone()).unwrap_or_else(|| {
            let t = Trust::web();
            WEB.with(|w| *w = Some(t.clone()));
            t
        });
        Self { trust }
    }
}

/// Un collegamento aperto che non serve a nessuno.
struct Idle {
    secure: bool,
    host: String,
    port: u16,
    since: u64,
    link: Link,
}

/// I collegamenti tenuti per tutta l'app, dal più vecchio.
static KEPT: Shared<Vec<Idle>> = Shared::new(Vec::new());
/// Quanti al più, e per quanto (microsecondi): ognuno occupa una delle quattro prese dell'app e circa 40 KB, e i server li
/// chiudono da sé dopo qualche minuto.
const MOST: usize = 2;
const REST: u64 = 60_000_000;
/// Quanto si aspetta una presa libera: il sistema ne tiene una occupata fino a 5 secondi per salutare.
const QUEUE: u64 = 8_000_000;

/// Una presa verso `url`. Se sono tutte occupate chiude i collegamenti a riposo, e aspetta che una si liberi.
async fn dial(url: &Url) -> Result<net::Stream, net::Error> {
    let deadline = rusty_sdk::now() + QUEUE;
    core::future::poll_fn(|_| match net::connect(&url.host, url.port) {
        Err(net::Error::Busy) if rusty_sdk::now() < deadline => {
            drop(KEPT.with(|k| (!k.is_empty()).then(|| k.remove(0))));
            core::task::Poll::Pending
        }
        r => core::task::Poll::Ready(r),
    })
    .await
}

/// La cifratura sta fuori dalla pila: più di un KB, e le pile delle app sono piccole.
pub enum Link {
    Plain(net::Stream),
    Secure(alloc::boxed::Box<rusty_tls::Stream>),
}

fn plain(e: net::Error) -> Error {
    match e {
        net::Error::Over => Error::Cut,
        _ => Error::Net,
    }
}

fn secure(e: rusty_tls::Error) -> Error {
    match e {
        rusty_tls::Error::Net(e) => plain(e),
        _ => Error::Tls,
    }
}

impl Wire for Link {
    async fn read(&mut self, to: &mut [u8]) -> Result<usize, Error> {
        match self {
            Link::Plain(s) => match s.read(to).await {
                Err(net::Error::Over) => Ok(0),
                r => r.map_err(plain),
            },
            // Chiusura detta (`close_notify`): fine. Chiusura muta: può essere un taglio, e resta un errore.
            Link::Secure(s) => match s.read(to).await {
                Err(rusty_tls::Error::Net(net::Error::Over)) => Ok(0),
                r => r.map_err(secure),
            },
        }
    }

    async fn write(&mut self, from: &[u8]) -> Result<(), Error> {
        match self {
            Link::Plain(s) => s.write_all(from).await.map_err(plain),
            Link::Secure(s) => s.write_all(from).await.map_err(secure),
        }
    }
}

impl Connect for Net {
    type Wire = Link;
    async fn open(&mut self, url: &Url) -> Result<Link, Error> {
        let socket = dial(url).await.map_err(plain)?;
        if url.secure {
            rusty_tls::Stream::over(&self.trust, &url.host, socket).await.map(|s| Link::Secure(alloc::boxed::Box::new(s))).map_err(secure)
        } else {
            Ok(Link::Plain(socket))
        }
    }

    const KEEPS: bool = true;

    fn idle(&mut self, url: &Url) -> Option<Link> {
        let now = rusty_sdk::now();
        let (old, found) = KEPT.with(|k| {
            let old: Vec<Idle> = k.extract_if(.., |i| now.saturating_sub(i.since) > REST).collect();
            let at = k.iter().rposition(|i| (i.secure, i.port) == (url.secure, url.port) && i.host == url.host);
            (old, at.map(|n| k.remove(n).link))
        });
        drop(old);
        found
    }

    fn keep(&mut self, url: &Url, link: Link) {
        let it = Idle { secure: url.secure, host: url.host.clone(), port: url.port, since: rusty_sdk::now(), link };
        let out = KEPT.with(|k| {
            k.push(it);
            (k.len() > MOST).then(|| k.remove(0))
        });
        drop(out);
    }

    fn now(&self) -> u64 {
        rusty_sdk::now()
    }
}

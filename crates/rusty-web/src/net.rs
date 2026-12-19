//! La rete vera delle app: presa TCP di `rusty-sdk`, e sopra la cifratura di `rusty-tls` per `https`.

use crate::{Connect, Error, Url, Wire};
use rusty_sdk::net;
use rusty_tls::Trust;

/// Apre collegamenti dall'app, coi certificati che si fidano del web ([`Trust::web`]) o di chi si vuole.
pub struct Net {
    pub trust: Trust,
}

impl Net {
    pub fn web() -> Self {
        Self { trust: Trust::web() }
    }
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
        if url.secure {
            rusty_tls::Stream::connect(&self.trust, &url.host, url.port).await.map(|s| Link::Secure(alloc::boxed::Box::new(s))).map_err(secure)
        } else {
            net::connect(&url.host, url.port).map(Link::Plain).map_err(plain)
        }
    }

    fn now(&self) -> u64 {
        rusty_sdk::now()
    }
}

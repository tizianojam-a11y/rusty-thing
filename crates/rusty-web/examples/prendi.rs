//! Scarica un indirizzo dal PC con `rusty-web` e la cifratura di `rusty-tls`, e dice com'è andata:
//! `cargo run -p rusty-web --example prendi -- https://…`. La presa è quella del PC, bloccante: qui conta il client.

use rusty_tls::{Session, Trust};
use rusty_web::{Connect, Error, Options, Url, Wire, get};
use std::{
    io::{Read, Write},
    net::TcpStream,
    time::Instant,
};

pub struct Pc(Instant, Trust);

pub fn pc() -> Pc {
    Pc(Instant::now(), Trust::web())
}

pub struct Link(TcpStream, Session);

impl Link {
    fn turn(&mut self) -> Result<bool, Error> {
        while self.1.step().map_err(|_| Error::Tls)? {}
        let out = self.1.leaving().to_vec();
        self.0.write_all(&out).map_err(|_| Error::Net)?;
        self.1.sent(out.len());
        Ok(true)
    }
    fn pull(&mut self) -> Result<bool, Error> {
        let mut b = [0; 16384];
        let n = self.0.read(&mut b).map_err(|_| Error::Net)?;
        self.1.feed(&b[..n]);
        Ok(n > 0)
    }
}

impl Wire for Link {
    async fn read(&mut self, to: &mut [u8]) -> Result<usize, Error> {
        loop {
            self.turn()?;
            let n = self.1.read(to);
            if n > 0 || self.1.over() {
                return Ok(n);
            }
            if !self.pull()? {
                return Err(Error::Cut);
            }
        }
    }
    async fn write(&mut self, from: &[u8]) -> Result<(), Error> {
        self.1.write(from).map_err(|_| Error::Tls)?;
        self.turn().map(|_| ())
    }
}

impl Connect for Pc {
    type Wire = Link;
    async fn open(&mut self, url: &Url) -> Result<Link, Error> {
        assert!(url.secure, "qui solo https");
        let tcp = TcpStream::connect((url.host.as_str(), url.port)).map_err(|_| Error::Net)?;
        let mut l = Link(tcp, Session::new(&self.1, &url.host).map_err(|_| Error::Tls)?);
        while !l.1.ready() {
            l.turn()?;
            if !l.1.ready() && !l.pull()? {
                return Err(Error::Cut);
            }
        }
        Ok(l)
    }
    fn now(&self) -> u64 {
        self.0.elapsed().as_micros() as u64
    }
}

fn main() {
    let url = std::env::args().nth(1).expect("un indirizzo");
    let mut pc = pc();
    let start = Instant::now();
    let r = futures_lite(get(&mut pc, &url, &Options::default()));
    let ms = start.elapsed().as_millis();
    match r {
        Ok(r) => {
            println!("{} in {ms} ms, {} byte, da {}", r.status(), r.body.len(), r.url);
            for h in ["content-type", "content-encoding", "etag", "last-modified"] {
                println!("  {h}: {:?}", r.head.get(h));
            }
            if let Some(e) = r.head.get("etag") {
                let o = Options { etag: Some(e), ..Options::default() };
                let again = futures_lite(get(&mut pc, &url, &o)).map(|r| r.status());
                println!("di nuovo con l'ETag: {again:?}");
            }
            let text = String::from_utf8_lossy(&r.body);
            println!("{}", text.chars().take(300).collect::<String>());
        }
        Err(e) => println!("errore {e:?} dopo {ms} ms"),
    }
}

pub fn futures_lite<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

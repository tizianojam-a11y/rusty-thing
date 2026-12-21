//! Prove contro un server finto: risposte scritte a mano, consegnate a pezzi piccoli.

use super::*;
use alloc::{boxed::Box, string::ToString};
use core::{future::Future, pin::pin, task::{Context, Poll, Waker}};

/// Fa girare un futuro che non aspetta mai davvero (il server finto risponde subito).
fn run<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Un server finto: per ogni indirizzo una risposta; registra le richieste.
struct Fake {
    answers: Vec<(String, Vec<u8>)>,
    asked: Vec<String>,
    clock: core::cell::Cell<u64>,
    /// Quanto avanza l'orologio a ogni lettura.
    tick: u64,
    step: usize,
}

struct FakeWire {
    data: Vec<u8>,
    at: usize,
    step: usize,
    sent: Box<Vec<u8>>,
    log: *mut Vec<String>,
    clock: *const core::cell::Cell<u64>,
    tick: u64,
}

impl Wire for FakeWire {
    async fn read(&mut self, to: &mut [u8]) -> Result<usize, Error> {
        // SAFETY: il server finto vive più a lungo dei suoi collegamenti, in ogni prova.
        let clock = unsafe { &*self.clock };
        clock.set(clock.get() + self.tick);
        let n = to.len().min(self.step).min(self.data.len() - self.at);
        to[..n].copy_from_slice(&self.data[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }

    async fn write(&mut self, from: &[u8]) -> Result<(), Error> {
        self.sent.extend_from_slice(from);
        // SAFETY: come sopra.
        unsafe { (*self.log).push(String::from_utf8_lossy(&self.sent).to_string()) };
        Ok(())
    }
}

impl Connect for Fake {
    type Wire = FakeWire;
    async fn open(&mut self, url: &Url) -> Result<FakeWire, Error> {
        let key = url.to_string();
        let data = self.answers.iter().find(|a| a.0 == key).map(|a| a.1.clone()).ok_or(Error::Net)?;
        Ok(FakeWire { data, at: 0, step: self.step, sent: Box::default(), log: &mut self.asked, clock: &self.clock, tick: self.tick })
    }
    fn now(&self) -> u64 {
        self.clock.get()
    }
}

fn fake(answers: &[(&str, &[u8])]) -> Fake {
    Fake {
        answers: answers.iter().map(|(u, a)| (u.to_string(), a.to_vec())).collect(),
        asked: Vec::new(),
        clock: Default::default(),
        tick: 0,
        step: 7,
    }
}

#[test]
fn una_pagina() {
    let mut f = fake(&[("https://a.b/feed", b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nETag: \"v1\"\r\n\r\nciao!")]);
    let r = run(get(&mut f, "https://a.b/feed", &Options::default())).unwrap();
    assert_eq!((r.status(), r.body.as_slice(), r.head.get("etag")), (200, &b"ciao!"[..], Some("\"v1\"")));
    assert_eq!(
        f.asked[0],
        "GET /feed HTTP/1.1\r\nHost: a.b\r\nUser-Agent: rusty-thing/0.1\r\nAccept: */*\r\nAccept-Encoding: gzip\r\nConnection: close\r\n\r\n"
    );
}

#[test]
fn rinvii_e_porta() {
    let mut f = fake(&[
        ("http://a.b/x", b"HTTP/1.1 301 Moved\r\nLocation: https://c.d:8443/y\r\nContent-Length: 0\r\n\r\n"),
        ("https://c.d:8443/y", b"HTTP/1.1 302 Found\r\nLocation: z?q=1\r\n\r\n"),
        ("https://c.d:8443/z?q=1", b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n"),
    ]);
    let r = run(get(&mut f, "http://a.b/x", &Options::default())).unwrap();
    assert_eq!((r.body.as_slice(), r.url.to_string()), (&b"ok"[..], "https://c.d:8443/z?q=1".to_string()));
    assert!(f.asked[1].contains("Host: c.d:8443\r\n"));
    let o = Options { hops: 1, ..Options::default() };
    assert_eq!(run(get(&mut f, "http://a.b/x", &o)).unwrap_err(), Error::Hops);
}

#[test]
fn non_cambiato() {
    let mut f = fake(&[("https://a.b/f", b"HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\n\r\n")]);
    let o = Options { etag: Some("\"v1\""), modified: Some("Sat, 19 Dec 2026 10:00:00 GMT"), ..Options::default() };
    let r = run(get(&mut f, "https://a.b/f", &o)).unwrap();
    assert!(r.unchanged() && r.body.is_empty());
    assert!(f.asked[0].contains("If-None-Match: \"v1\"\r\nIf-Modified-Since: Sat, 19 Dec 2026 10:00:00 GMT\r\n\r\n"));
}

#[test]
fn gzip_a_pezzi() {
    let plain = b"<feed>tante notizie, tante notizie, tante notizie</feed>".repeat(20);
    let raw = miniz_oxide::deflate::compress_to_vec(&plain, 6);
    let mut gz = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
    gz.extend_from_slice(&raw);
    let crc = body::crc32(&plain);
    gz.extend_from_slice(&crc.to_le_bytes());
    gz.extend_from_slice(&(plain.len() as u32).to_le_bytes());
    let mut wire = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    for piece in gz.chunks(10) {
        wire.extend_from_slice(format!("{:x}\r\n", piece.len()).as_bytes());
        wire.extend_from_slice(piece);
        wire.extend_from_slice(b"\r\n");
    }
    wire.extend_from_slice(b"0\r\n\r\n");
    let mut f = fake(&[("https://a.b/g", &wire)]);
    let r = run(get(&mut f, "https://a.b/g", &Options::default())).unwrap();
    assert_eq!(r.body, plain);
    let small = Options { most: 100, ..Options::default() };
    assert_eq!(run(get(&mut f, "https://a.b/g", &small)).unwrap_err(), Error::TooBig);
}

#[test]
fn errori() {
    let mut f = fake(&[
        ("https://a.b/cut", b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\npoco"),
        ("https://a.b/close", b"HTTP/1.1 200 OK\r\n\r\nfino alla fine"),
        ("https://a.b/nohead", b"HTTP/1.1 200 OK\r\n"),
        ("https://a.b/noloc", b"HTTP/1.1 302 Found\r\n\r\n"),
        ("https://a.b/junk", b"SSH-2.0-OpenSSH\r\n\r\n"),
    ]);
    let o = Options::default();
    assert_eq!(run(get(&mut f, "https://a.b/cut", &o)).unwrap_err(), Error::Cut);
    assert_eq!(run(get(&mut f, "https://a.b/close", &o)).unwrap().body, b"fino alla fine");
    assert_eq!(run(get(&mut f, "https://a.b/nohead", &o)).unwrap_err(), Error::Cut);
    assert_eq!(run(get(&mut f, "https://a.b/noloc", &o)).unwrap_err(), Error::Strange);
    assert_eq!(run(get(&mut f, "https://a.b/junk", &o)).unwrap_err(), Error::Strange);
    assert_eq!(run(get(&mut f, "https://a.b/none", &o)).unwrap_err(), Error::Net);
    assert_eq!(run(get(&mut f, "ftp://a.b/x", &o)).unwrap_err(), Error::Url);
}

#[test]
fn tempo_scaduto() {
    let mut f = fake(&[("https://a.b/slow", b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\n01234567890123456789012345678901234567890123456789")]);
    f.tick = 1_000_000;
    let o = Options { patience: 3_000_000, ..Options::default() };
    assert_eq!(run(get(&mut f, "https://a.b/slow", &o)).unwrap_err(), Error::Late);
    f.tick = 0;
    assert_eq!(run(get(&mut f, "https://a.b/slow", &o)).unwrap().body.len(), 50);
}

#[test]
fn spedire_un_corpo() {
    let mut f = fake(&[
        ("https://a.b/api", b"HTTP/1.1 307 Temporary\r\nLocation: /api2\r\n\r\n"),
        ("https://a.b/api2", b"HTTP/1.1 303 See Other\r\nLocation: /done\r\n\r\n"),
        ("https://a.b/done", b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}"),
    ]);
    let o = Options { headers: &[("X-Prova", "1")], ..Options::default() };
    let r = run(post(&mut f, "https://a.b/api", "application/json", b"{\"q\":1}", &o)).unwrap();
    assert_eq!(r.body, b"{}");
    let tail = "Content-Type: application/json\r\nContent-Length: 7\r\nX-Prova: 1\r\n\r\n{\"q\":1}";
    assert!(f.asked[0].starts_with("POST /api HTTP/1.1\r\n") && f.asked[0].ends_with(tail));
    // 307: stesso metodo e stesso corpo.
    assert!(f.asked[1].starts_with("POST /api2 ") && f.asked[1].ends_with(tail));
    // 303: si continua con GET, senza corpo.
    assert!(f.asked[2].starts_with("GET /done ") && !f.asked[2].contains("Content-Length"));
}

/// Un server che tiene aperti i collegamenti: ognuno dà le risposte in fila, poi si chiude.
struct Keeper {
    wires: Vec<Vec<&'static [u8]>>,
    kept: Vec<KeptWire>,
    opened: usize,
}

struct KeptWire {
    answers: Vec<&'static [u8]>,
    now: Vec<u8>,
}

impl Wire for KeptWire {
    async fn read(&mut self, to: &mut [u8]) -> Result<usize, Error> {
        let n = to.len().min(9).min(self.now.len());
        to[..n].copy_from_slice(&self.now[..n]);
        self.now.drain(..n);
        Ok(n)
    }
    async fn write(&mut self, from: &[u8]) -> Result<(), Error> {
        assert!(!String::from_utf8_lossy(from).contains("Connection: close"));
        if !self.answers.is_empty() {
            self.now = self.answers.remove(0).to_vec();
        }
        Ok(())
    }
}

impl Connect for Keeper {
    type Wire = KeptWire;
    const KEEPS: bool = true;
    async fn open(&mut self, _: &Url) -> Result<KeptWire, Error> {
        self.opened += 1;
        Ok(KeptWire { answers: self.wires.remove(0), now: Vec::new() })
    }
    fn idle(&mut self, _: &Url) -> Option<KeptWire> {
        self.kept.pop()
    }
    fn keep(&mut self, _: &Url, wire: KeptWire) {
        self.kept.push(wire);
    }
    fn now(&self) -> u64 {
        0
    }
}

#[test]
fn collegamenti_tenuti() {
    const ONE: &[u8] = b"HTTP/1.1 206 Partial Content\r\nContent-Length: 3\r\n\r\nuno";
    const LAST: &[u8] = b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 3\r\n\r\ndue";
    const CUT: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\ntre";
    let mut k = Keeper { wires: vec![vec![ONE, ONE], vec![LAST], vec![ONE, CUT]], kept: Vec::new(), opened: 0 };
    let o = Options::default();
    // Due domande sullo stesso collegamento; la terza lo trova chiuso e ne apre un altro senza che chi chiede lo sappia.
    for (want, opened, kept) in [("uno", 1, 1), ("uno", 1, 1), ("due", 2, 0), ("uno", 3, 1)] {
        let r = run(get(&mut k, "https://a.b/x", &o)).unwrap();
        assert_eq!((r.body.as_slice(), k.opened, k.kept.len()), (want.as_bytes(), opened, kept));
    }
    // Tagliata a metà: qualcosa era arrivato, quindi non si ripete da sé.
    assert_eq!(run(get(&mut k, "https://a.b/x", &o)).unwrap_err(), Error::Cut);
    assert_eq!((k.opened, k.kept.len()), (3, 0));
}

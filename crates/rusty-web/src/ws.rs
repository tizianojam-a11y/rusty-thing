//! WebSocket (RFC 6455) sopra un [`Wire`]: la stretta di mano HTTP, le cornici mascherate del client, i messaggi a
//! pezzi, ping e pong da soli, la chiusura educata. Serve a Home Assistant (passo H1), che manda lo stato della casa e
//! riceve i comandi da `/api/websocket`.
//!
//! Chi legge non si fida: cornici del server mascherate, codici riservati, comandi lunghi o spezzati, testo che non è
//! UTF-8 e messaggi oltre il limite danno [`Error::Strange`] o [`Error::TooBig`], mai un panico.

use crate::{AGENT, Connect, Error, Head, Url, Wire};
use alloc::{format, string::String, vec, vec::Vec};
use core::{future::Future, task::Poll};

/// Il numero che il server aggiunge alla chiave (RFC 6455, 1.3).
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// Un messaggio ricevuto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Text(String),
    Binary(Vec<u8>),
    /// Il server chiude, col suo codice se l'ha detto. La risposta è già partita.
    Close(Option<u16>),
}

const CONTINUATION: u8 = 0;
const TEXT: u8 = 1;
const BINARY: u8 = 2;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

/// Un collegamento WebSocket aperto.
pub struct Socket<W: Wire> {
    wire: W,
    /// Numeri a caso per le maschere (xorshift: la maschera serve ai proxy, non alla segretezza).
    random: u32,
    /// Byte arrivati e non ancora letti come cornici.
    inbox: Vec<u8>,
    /// Il messaggio a pezzi che si sta ricomponendo, e di che tipo è.
    parts: Vec<u8>,
    kind: Option<u8>,
    /// Il messaggio più lungo che si accetta.
    most: usize,
    /// La chiusura è già partita da qui.
    closing: bool,
}

/// La chiave della stretta di mano: 16 byte a caso in base64.
pub fn key(random: &mut u32) -> String {
    let mut k = [0u8; 16];
    for c in k.chunks_mut(4) {
        c.copy_from_slice(&next(random).to_le_bytes());
    }
    base64(&k)
}

/// Ciò che il server deve rispondere a `key`.
pub fn accept(key: &str) -> String {
    base64(&sha1(format!("{key}{GUID}").as_bytes()))
}

fn next(r: &mut u32) -> u32 {
    let mut x = if *r == 0 { 0x9E37_79B9 } else { *r };
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *r = x;
    x
}

/// Apre `url` (`ws://` o `wss://`). `seed` dà le maschere: un numero a caso del sistema. `headers` vanno nella stretta
/// di mano; `most` è il messaggio più lungo che si accetta.
pub async fn connect<C: Connect>(c: &mut C, url: &str, seed: u32, headers: &[(&str, &str)], most: usize) -> Result<Socket<C::Wire>, Error> {
    let http = if let Some(rest) = url.strip_prefix("ws://") {
        format!("http://{rest}")
    } else if let Some(rest) = url.strip_prefix("wss://") {
        format!("https://{rest}")
    } else {
        return Err(Error::Url);
    };
    let url = Url::parse(&http).ok_or(Error::Url)?;
    let mut wire = c.open(&url).await?;
    let mut random = seed;
    let key = key(&mut random);
    wire.write(handshake(&url, &key, headers).as_bytes()).await?;
    let mut all = Vec::new();
    let mut bite = vec![0; 1024];
    let (head, at) = loop {
        if let Some(found) = Head::parse(&all)? {
            break found;
        }
        if all.len() > 16 * 1024 {
            return Err(Error::Strange);
        }
        let n = wire.read(&mut bite).await?;
        if n == 0 {
            return Err(Error::Cut);
        }
        all.extend_from_slice(&bite[..n]);
    };
    let upgrade = head.get("upgrade").is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let connection = head.get("connection").is_some_and(|v| v.split(',').any(|t| t.trim().eq_ignore_ascii_case("upgrade")));
    if head.status != 101 || !upgrade || !connection || head.get("sec-websocket-accept") != Some(accept(&key).as_str()) {
        return Err(Error::Strange);
    }
    all.drain(..at);
    Ok(Socket { wire, random, inbox: all, parts: Vec::new(), kind: None, most, closing: false })
}

/// La testa della stretta di mano.
fn handshake(url: &Url, key: &str, headers: &[(&str, &str)]) -> String {
    let host = if url.host.contains(':') { format!("[{}]", url.host) } else { url.host.clone() };
    let host = if url.default_port() { host } else { format!("{host}:{}", url.port) };
    let mut r = format!(
        "GET {} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {AGENT}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n",
        url.path
    );
    for (name, value) in headers {
        r.push_str(&format!("{name}: {value}\r\n"));
    }
    r.push_str("\r\n");
    r
}

/// Una cornice del server: codice, fine del messaggio, contenuto, byte usati.
type Frame<'a> = (u8, bool, &'a [u8], usize);

/// La cornice all'inizio di `b`; `None` se non è ancora arrivata tutta.
fn frame(b: &[u8], most: usize) -> Result<Option<Frame<'_>>, Error> {
    if b.len() < 2 {
        return Ok(None);
    }
    let (fin, rsv, op) = (b[0] & 0x80 != 0, b[0] & 0x70, b[0] & 0x0F);
    if rsv != 0 || b[1] & 0x80 != 0 || !matches!(op, CONTINUATION | TEXT | BINARY | CLOSE | PING | PONG) {
        return Err(Error::Strange);
    }
    let (len, at) = match b[1] & 0x7F {
        126 if b.len() >= 4 => (u16::from_be_bytes([b[2], b[3]]) as u64, 4),
        127 if b.len() >= 10 => (u64::from_be_bytes(b[2..10].try_into().unwrap()), 10),
        126 | 127 => return Ok(None),
        n => (n as u64, 2),
    };
    if op >= CLOSE && (!fin || len > 125) {
        return Err(Error::Strange);
    }
    if len > most as u64 {
        return Err(Error::TooBig);
    }
    let end = at + len as usize;
    if b.len() < end {
        return Ok(None);
    }
    Ok(Some((op, fin, &b[at..end], end)))
}

impl<W: Wire> Socket<W> {
    /// Manda una cornice, mascherata come vuole il protocollo per i client.
    async fn send(&mut self, op: u8, payload: &[u8]) -> Result<(), Error> {
        let mut out = Vec::with_capacity(payload.len() + 14);
        out.push(0x80 | op);
        match payload.len() {
            n @ 0..=125 => out.push(0x80 | n as u8),
            n @ 126..=0xFFFF => {
                out.push(0x80 | 126);
                out.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                out.push(0x80 | 127);
                out.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        let mask = next(&mut self.random).to_le_bytes();
        out.extend_from_slice(&mask);
        out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.wire.write(&out).await
    }

    pub async fn send_text(&mut self, text: &str) -> Result<(), Error> {
        self.send(TEXT, text.as_bytes()).await
    }

    pub async fn send_binary(&mut self, data: &[u8]) -> Result<(), Error> {
        self.send(BINARY, data).await
    }

    /// Chiude col codice dato (1000: tutto normale). Il server risponde con la sua chiusura, che [`Socket::receive`] dà.
    pub async fn close(&mut self, code: u16) -> Result<(), Error> {
        if core::mem::replace(&mut self.closing, true) {
            return Ok(());
        }
        self.send(CLOSE, &code.to_be_bytes()).await
    }

    /// Il prossimo messaggio. Ai ping risponde da solo, i pong li salta, i pezzi li rimette insieme.
    pub async fn receive(&mut self) -> Result<Message, Error> {
        loop {
            if let Some(m) = self.receive_unless(|| false).await? {
                return Ok(m);
            }
        }
    }

    /// Come [`Socket::receive`], ma smette di aspettare (`None`) appena `stop` dice di sì: chi ha qualcosa da mandare
    /// riprende il collegamento. Si ferma solo dove non c'è una cornice a metà strada, quindi non si perde niente.
    pub async fn receive_unless(&mut self, mut stop: impl FnMut() -> bool) -> Result<Option<Message>, Error> {
        let mut bite = vec![0; 4096];
        loop {
            while let Some((op, fin, payload, used)) = frame(&self.inbox, self.most)? {
                let payload = payload.to_vec();
                self.inbox.drain(..used);
                match op {
                    PING => self.send(PONG, &payload).await?,
                    PONG => {}
                    CLOSE => {
                        let code = (payload.len() >= 2).then(|| u16::from_be_bytes([payload[0], payload[1]]));
                        if payload.len() == 1 {
                            return Err(Error::Strange);
                        }
                        if !core::mem::replace(&mut self.closing, true) {
                            self.send(CLOSE, &payload[..payload.len().min(2)]).await?;
                        }
                        return Ok(Some(Message::Close(code)));
                    }
                    _ => {
                        // Un messaggio nuovo mentre un altro è a metà, o un seguito senza inizio: il server sbaglia.
                        match (op, self.kind) {
                            (CONTINUATION, None) => return Err(Error::Strange),
                            (CONTINUATION, Some(_)) => {}
                            (_, Some(_)) => return Err(Error::Strange),
                            (op, None) => self.kind = Some(op),
                        }
                        if self.parts.len() + payload.len() > self.most {
                            return Err(Error::TooBig);
                        }
                        self.parts.extend_from_slice(&payload);
                        if fin {
                            let data = core::mem::take(&mut self.parts);
                            return match self.kind.take() {
                                Some(TEXT) => String::from_utf8(data).map(|t| Some(Message::Text(t))).map_err(|_| Error::Strange),
                                _ => Ok(Some(Message::Binary(data))),
                            };
                        }
                    }
                }
            }
            let n = {
                let mut read = core::pin::pin!(self.wire.read(&mut bite));
                core::future::poll_fn(|cx| match read.as_mut().poll(cx) {
                    Poll::Ready(r) => Poll::Ready(Some(r)),
                    Poll::Pending if stop() => Poll::Ready(None),
                    Poll::Pending => Poll::Pending,
                })
                .await
            };
            let Some(n) = n else { return Ok(None) };
            let n = n?;
            if n == 0 {
                return Err(Error::Cut);
            }
            self.inbox.extend_from_slice(&bite[..n]);
        }
    }
}

/// Base64 con il riempimento (RFC 4648).
fn base64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            s.push(if k <= c.len() { A[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

/// SHA-1 (RFC 3174): solo per la stretta di mano, dove il protocollo la vuole. Non protegge niente.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut m = data.to_vec();
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in m.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(block[4 * i..4 * i + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5A82_7999),
                20..40 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0; 20];
    for (i, x) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::rc::Rc;
    use core::{
        cell::RefCell,
        future::Future,
        pin::pin,
        task::{Context, Poll, Waker},
    };

    fn run<F: Future>(f: F) -> F::Output {
        let mut f = pin!(f);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    #[test]
    fn sha1_and_base64_match_the_standards() {
        let hex: String = sha1(b"abc").iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        // L'esempio della RFC 6455, 1.3.
        assert_eq!(accept("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    /// Un server finto: risponde alla stretta di mano con la chiave giusta (o sbagliata), poi dà le cornici scritte, a
    /// pezzi di `step` byte. Ciò che il client manda resta in `sent`.
    struct Server {
        replies: Vec<u8>,
        good: bool,
        step: usize,
        sent: Rc<RefCell<Vec<u8>>>,
    }

    struct Pipe {
        incoming: Vec<u8>,
        at: usize,
        step: usize,
        good: bool,
        replies: Vec<u8>,
        sent: Rc<RefCell<Vec<u8>>>,
    }

    impl Wire for Pipe {
        async fn read(&mut self, to: &mut [u8]) -> Result<usize, Error> {
            let n = to.len().min(self.step).min(self.incoming.len() - self.at);
            to[..n].copy_from_slice(&self.incoming[self.at..self.at + n]);
            self.at += n;
            Ok(n)
        }

        async fn write(&mut self, from: &[u8]) -> Result<(), Error> {
            let first = self.sent.borrow().is_empty();
            self.sent.borrow_mut().extend_from_slice(from);
            if first {
                let text = String::from_utf8_lossy(from);
                let key = text.lines().find_map(|l| l.strip_prefix("Sec-WebSocket-Key: ")).unwrap().trim();
                let answer = if self.good { accept(key) } else { String::from("sbagliata") };
                self.incoming.extend_from_slice(format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {answer}\r\n\r\n").as_bytes());
                self.incoming.extend_from_slice(&core::mem::take(&mut self.replies));
            }
            Ok(())
        }
    }

    impl Connect for Server {
        type Wire = Pipe;
        async fn open(&mut self, url: &Url) -> Result<Pipe, Error> {
            assert_eq!((url.host.as_str(), url.port, url.path.as_str()), ("casa.local", 8123, "/api/websocket"));
            Ok(Pipe { incoming: Vec::new(), at: 0, step: self.step, good: self.good, replies: core::mem::take(&mut self.replies), sent: self.sent.clone() })
        }
        fn now(&self) -> u64 {
            0
        }
    }

    /// Una cornice del server (mai mascherata).
    fn server(op: u8, fin: bool, payload: &[u8]) -> Vec<u8> {
        let mut f = vec![(fin as u8) << 7 | op];
        match payload.len() {
            n @ 0..=125 => f.push(n as u8),
            n @ 126..=0xFFFF => {
                f.push(126);
                f.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                f.push(127);
                f.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        f.extend_from_slice(payload);
        f
    }

    /// Le cornici che il client ha mandato dopo la stretta di mano, smascherate.
    fn client_frames(sent: &[u8]) -> Vec<(u8, Vec<u8>)> {
        let start = sent.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let mut b = &sent[start..];
        let mut out = Vec::new();
        while !b.is_empty() {
            assert!(b[1] & 0x80 != 0, "il client deve mascherare");
            let (len, at) = match b[1] & 0x7F {
                126 => (u16::from_be_bytes([b[2], b[3]]) as usize, 4),
                127 => (u64::from_be_bytes(b[2..10].try_into().unwrap()) as usize, 10),
                n => (n as usize, 2),
            };
            let mask = &b[at..at + 4];
            let data = b[at + 4..at + 4 + len].iter().enumerate().map(|(i, x)| x ^ mask[i % 4]).collect();
            out.push((b[0] & 0x0F, data));
            b = &b[at + 4 + len..];
        }
        out
    }

    fn open(replies: Vec<u8>, step: usize, good: bool) -> (Result<Socket<Pipe>, Error>, Rc<RefCell<Vec<u8>>>) {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let mut s = Server { replies, good, step, sent: sent.clone() };
        (run(connect(&mut s, "ws://casa.local:8123/api/websocket", 7, &[], 1 << 20)), sent)
    }

    #[test]
    fn a_conversation_with_pieces_pings_and_a_close() {
        let mut replies = server(TEXT, true, br#"{"type":"auth_required"}"#);
        replies.extend(server(PING, true, b"ci sei?"));
        replies.extend(server(TEXT, false, b"{\"a\":"));
        replies.extend(server(CONTINUATION, false, b"\"\xC3"));
        replies.extend(server(PONG, true, b""));
        replies.extend(server(CONTINUATION, true, b"\xA8\"}"));
        let big: Vec<u8> = (0..70_000u32).map(|i| i as u8).collect();
        replies.extend(server(BINARY, true, &big));
        replies.extend(server(CLOSE, true, &1001u16.to_be_bytes()));
        for step in [1, 7, 4096] {
            let (socket, sent) = open(replies.clone(), step, true);
            let mut socket = socket.unwrap();
            let head = String::from_utf8_lossy(&sent.borrow()).into_owned();
            assert!(head.starts_with("GET /api/websocket HTTP/1.1\r\nHost: casa.local:8123\r\n"), "{head}");
            assert!(head.contains("Sec-WebSocket-Version: 13\r\n"));
            assert_eq!(run(socket.receive()), Ok(Message::Text(String::from(r#"{"type":"auth_required"}"#))));
            run(socket.send_text(r#"{"type":"auth"}"#)).unwrap();
            assert_eq!(run(socket.receive()), Ok(Message::Text(String::from("{\"a\":\"è\"}"))));
            assert_eq!(run(socket.receive()), Ok(Message::Binary(big.clone())));
            assert_eq!(run(socket.receive()), Ok(Message::Close(Some(1001))));
            let frames = client_frames(&sent.borrow());
            assert_eq!(frames, [(TEXT, br#"{"type":"auth"}"#.to_vec()), (PONG, b"ci sei?".to_vec()), (CLOSE, 1001u16.to_be_bytes().to_vec())]);
        }
    }

    #[test]
    fn long_messages_are_sent_with_the_long_lengths() {
        let (socket, sent) = open(Vec::new(), 4096, true);
        let mut socket = socket.unwrap();
        let mid = "x".repeat(300);
        let long = vec![5u8; 70_000];
        run(socket.send_text(&mid)).unwrap();
        run(socket.send_binary(&long)).unwrap();
        run(socket.close(1000)).unwrap();
        run(socket.close(1000)).unwrap();
        let frames = client_frames(&sent.borrow());
        assert_eq!(frames, [(TEXT, mid.into_bytes()), (BINARY, long), (CLOSE, 1000u16.to_be_bytes().to_vec())]);
    }

    #[test]
    fn a_wrong_server_is_refused() {
        assert_eq!(open(Vec::new(), 4096, false).0.err(), Some(Error::Strange));
        let bad = [
            // Mascherata dal server.
            vec![0x81, 0x81, 1, 2, 3, 4, 0],
            // Codice riservato.
            vec![0x83, 0],
            // Comando spezzato.
            vec![0x09, 0],
            // Seguito senza inizio.
            vec![0x80, 0],
            // Testo che non è UTF-8.
            server(TEXT, true, b"\xFF\xFE"),
            // Due inizi di fila.
            [server(TEXT, false, b"a"), server(TEXT, true, b"b")].concat(),
        ];
        for b in bad {
            let mut s = open(b.clone(), 3, true).0.unwrap();
            assert_eq!(run(s.receive()), Err(Error::Strange), "{b:?}");
        }
        let mut s = open(server(BINARY, true, &[0; 100]), 4096, true).0.unwrap();
        s.most = 50;
        assert_eq!(run(s.receive()), Err(Error::TooBig));
        // Chiude a metà.
        let mut s = open(vec![0x81, 10, b'a'], 4096, true).0.unwrap();
        assert_eq!(run(s.receive()), Err(Error::Cut));
        assert_eq!(run(connect(&mut Server { replies: Vec::new(), good: true, step: 1, sent: Rc::default() }, "http://casa.local:8123/", 1, &[], 10)).err(), Some(Error::Url));
    }
}

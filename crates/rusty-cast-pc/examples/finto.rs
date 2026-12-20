//! Un finto tablet, per provare il ricevitore sul PC senza la scheda: aspetta il saluto sulla porta 5004, poi manda una
//! clip H.264 (Annex B, la prima unità un quadro chiave) a 30 quadri al secondo come la manda il tablet, sigillata con
//! una chiave di prova fatta di soli 0x11. Trasmette per `acceso` secondi, tace per `spento`, riprende per `acceso`, e
//! poi tace per sempre.
//!
//! `cargo run -p rusty-cast-pc --example finto -- clip.264 [acceso] [spento]`, e in un'altra finestra
//! `rusty-cast-pc --tablet 127.0.0.1 --finestra --senza-audio --chiave 1111…` (64 cifre 1).

use std::net::UdpSocket;
use std::time::{Duration, Instant};

use rusty_cast::h264::units;
use rusty_cast::history::History;
use rusty_cast::send::Sender;
use rusty_cast::seal::Seal;
use rusty_cast::{clock, kind};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let clip = std::fs::read(&args[1]).expect("la clip");
    let on: u64 = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(5);
    let off: u64 = args.get(3).and_then(|a| a.parse().ok()).unwrap_or(5);
    // I quadri: le unità fino a una fetta compresa (tipi 1 e 5).
    let mut frames: Vec<Vec<&[u8]>> = vec![Vec::new()];
    for u in units(&clip) {
        frames.last_mut().unwrap().push(u);
        if matches!(u[0] & 0x1f, 1 | 5) {
            frames.push(Vec::new());
        }
    }
    frames.pop();
    let socket = UdpSocket::bind(("0.0.0.0", 5004)).expect("porta 5004");
    let mut buf = [0u8; 2048];
    let mut history = Box::new(History::<256>::new());
    let mut sender = Sender::new(0x5445_5354, kind::H264, Seal::new(&[0x11; 32]), 1000, &mut history);
    eprintln!("finto tablet: {} quadri, aspetto il saluto", frames.len());
    let (_, to) = loop {
        let (n, from) = socket.recv_from(&mut buf).expect("rete");
        if buf[..n].starts_with(b"RCST") {
            break (n, from);
        }
    };
    let mut hello = b"RCST".to_vec();
    hello.extend((sender.newest() + 1).to_le_bytes());
    socket.send_to(&hello, to).unwrap();
    socket.set_read_timeout(Some(Duration::from_millis(1))).unwrap();
    let start = Instant::now();
    let mut send = |p: &[u8]| _ = socket.send_to(p, to);
    for round in 0..2 {
        eprintln!("trasmetto per {on} s");
        let begin = Instant::now();
        let mut n = 0usize;
        while begin.elapsed() < Duration::from_secs(on) {
            let frame = &frames[n % frames.len()];
            let time = (start.elapsed().as_micros() as u64 * clock::VIDEO as u64 / 1_000_000) as u32;
            for (k, u) in frame.iter().enumerate() {
                sender.unit(u, time, k + 1 == frame.len(), &mut send);
            }
            n += 1;
            std::thread::sleep(Duration::from_millis(33));
        }
        if round == 0 {
            eprintln!("taccio per {off} s");
            std::thread::sleep(Duration::from_secs(off));
        }
    }
    eprintln!("taccio per sempre");
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

//! Il ricevitore della trasmissione dello schermo del tablet, per il PC (piano T).
//!
//! Saluta il tablet sulla porta 5004 ogni secondo (`RCST`), riceve i pacchetti sigillati, li rimette in ordine, chiede
//! di nuovo quelli persi (NACK), ricompone le unità H.264 e le passa a `ffplay` a schermo intero, e se richiesto le
//! registra. Ogni 5 secondi scrive le misure.
//!
//! Uso: `rusty-cast-pc --chiave <64 cifre esadecimali> [--tablet <indirizzo>] [--registra <file.h264>] [--finestra]
//! [--senza-video]`. Senza `--tablet` il saluto va a tutta la rete locale e si usa chi risponde.
//! La chiave, per ora, si legge nel log del tablet; l'abbinamento col codice a 4 cifre la sostituirà.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use rusty_cast::assemble::Assembler;
use rusty_cast::nack;
use rusty_cast::order::Order;
use rusty_cast::rtp::{HEADER, Header};
use rusty_cast::seal::Seal;

const PORT: u16 = 5004;
/// Chi siamo nei NACK (RFC 4585 vuole un numero per chi manda il riscontro).
const RECEIVER: u32 = 0x5250_4331;
/// Un perso si chiede dopo 3 ms (i pacchetti di un quadro arrivano in pochi ms), poi ogni 10 ms, e dopo 40 ms si
/// rinuncia: oltre, il quadro arriverebbe troppo tardi per servire.
const WAIT: u64 = 3_000;
const RETRY: u64 = 10_000;
const PATIENCE: u64 = 40_000;

struct Options {
    key: [u8; 32],
    tablet: Option<IpAddr>,
    record: Option<String>,
    window: bool,
    video: bool,
}

fn options() -> Result<Options, String> {
    let mut args = std::env::args().skip(1);
    let (mut key, mut tablet, mut record, mut window, mut video) = (None, None, None, false, true);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--chiave" => key = Some(args.next().ok_or("manca la chiave")?),
            "--tablet" => tablet = Some(args.next().ok_or("manca l'indirizzo")?.parse().map_err(|_| "indirizzo non valido")?),
            "--registra" => record = Some(args.next().ok_or("manca il file")?),
            "--finestra" => window = true,
            "--senza-video" => video = false,
            other => return Err(format!("non conosco {other}")),
        }
    }
    let key = key.or_else(|| std::env::var("RUSTY_CAST_KEY").ok()).ok_or("serve --chiave (nel log del tablet)")?;
    let key = hex(&key).ok_or("la chiave sono 64 cifre esadecimali")?;
    Ok(Options { key, tablet, record, window, video })
}

fn hex(s: &str) -> Option<[u8; 32]> {
    let s = s.trim();
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// `ffplay` col minimo di attesa: niente memoria di riserva, nessuna analisi all'avvio, nessun orologio.
fn player(window: bool) -> std::io::Result<Child> {
    let mut c = Command::new("ffplay");
    c.args(["-hide_banner", "-loglevel", "error", "-window_title", "Rusty-Thing"]);
    c.args(["-fflags", "nobuffer", "-flags", "low_delay", "-probesize", "32", "-analyzeduration", "0"]);
    // Il flusso grezzo non porta i tempi: ffplay li inventerebbe a 25 quadri al secondo, e con 30 in arrivo la coda
    // crescerebbe di 5 quadri ogni secondo (misurato). Con tutti i tempi a zero ogni quadro si mostra appena decodificato.
    c.args(["-framedrop", "-sync", "ext", "-vf", "setpts=0"]);
    if !window {
        c.arg("-fs");
    }
    c.args(["-f", "h264", "-i", "-"]);
    c.stdin(Stdio::piped()).spawn()
}

#[derive(Default)]
struct Measures {
    frames: u64,
    bytes: u64,
    /// Dal primo pacchetto di un quadro alla sua consegna al decodificatore.
    gather: Vec<u64>,
    bad_seal: u64,
    /// Quadri non mostrati perché dopo un pezzo perso, in attesa del quadro chiave.
    held: u64,
    keys: u64,
}

fn main() {
    let o = match options() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    // Il saluto a tutta la rete esce dalla scheda a cui è legata la presa: si lega a quella che porta verso internet
    // (Windows con VMware o VPN ne ha altre, e il saluto finirebbe lì). `connect` su UDP non spedisce niente.
    let lan = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|s| s.connect((Ipv4Addr::new(8, 8, 8, 8), 53)).and_then(|()| s.local_addr()))
        .map(|a| a.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let socket = UdpSocket::bind((lan, 0)).expect("presa UDP");
    socket.set_broadcast(true).expect("saluto a tutta la rete");
    socket.set_read_timeout(Some(Duration::from_millis(2))).expect("attesa breve");
    let mut tablet: SocketAddr = (o.tablet.unwrap_or(IpAddr::V4(Ipv4Addr::BROADCAST)), PORT).into();
    let mut found = o.tablet.is_some();

    let mut play = if o.video { Some(player(o.window).expect("ffplay non parte: è installato e nel PATH?")) } else { None };
    let mut screen: Option<ChildStdin> = play.as_mut().and_then(|p| p.stdin.take());
    let mut record = o.record.as_ref().map(|f| BufWriter::new(File::create(f).expect("file della registrazione")));

    let seal = Seal::new(&o.key);
    let mut order = Order::new(WAIT, RETRY, PATIENCE);
    let mut asm = Assembler::default();
    let mut started = false;
    let mut source = 0u32;
    let start = Instant::now();
    let now = || start.elapsed().as_micros() as u64;
    let (mut greeted, mut reported) = (0u64, now());
    let mut first_seen: HashMap<u32, u64> = HashMap::new();
    let mut m = Measures::default();
    let mut lost = Vec::new();
    let mut buf = [0u8; 2048];
    let mut frame = Vec::with_capacity(256 * 1024);
    // Dopo un pezzo perso per sempre i quadri P sarebbero rovinati fino al prossimo quadro chiave: si chiede quello e
    // intanto resta l'ultima immagine buona. Anche all'inizio si aspetta il primo quadro chiave.
    let (mut need_key, mut asked_key, mut trouble) = (true, 0u64, 0u64);
    eprintln!("in ascolto: saluto {tablet} ogni secondo");

    loop {
        let t = now();
        if t >= greeted + 1_000_000 {
            greeted = t;
            _ = socket.send_to(b"RCST\x01", tablet);
        }
        match socket.recv_from(&mut buf) {
            Ok((n, from)) => {
                let p = &mut buf[..n];
                if n == 12 && p.starts_with(b"RCST") {
                    if !found {
                        eprintln!("trovato il tablet: {}", from.ip());
                        (tablet, found) = (SocketAddr::new(from.ip(), PORT), true);
                    }
                    if !started {
                        order.expect_near(u64::from_le_bytes(p[4..12].try_into().unwrap()));
                    }
                } else if let Some(h) = Header::read(p) {
                    let index = order.index(h.seq);
                    match seal.open(index, p) {
                        Some(len) => {
                            started = true;
                            source = h.source;
                            first_seen.entry(h.time).or_insert(t);
                            order.put(index, t, &p[..len]);
                        }
                        None => m.bad_seal += 1,
                    }
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            // Windows segnala così un pacchetto respinto da un indirizzo che non risponde: si va avanti.
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
            Err(e) => panic!("rete: {e}"),
        }
        let t = now();
        lost.clear();
        order.missing(t, &mut lost);
        for chunk in lost.chunks(17 * nack::MAX).take(4) {
            let mut req = [0u8; 12 + 4 * nack::MAX];
            let n = nack::write(RECEIVER, source, chunk, &mut req);
            _ = socket.send_to(&req[..n], tablet);
        }
        let now_trouble = order.stats.lost + asm.broken;
        if now_trouble > trouble {
            need_key = true;
        }
        trouble = now_trouble;
        if need_key && t >= asked_key + 100_000 && found {
            asked_key = t;
            _ = socket.send_to(b"RCSI", tablet);
        }
        while let Some((index, p)) = order.take(t) {
            let Some(h) = Header::read(p) else { continue };
            if let Some((unit, end)) = asm.push(index, h.marker, &p[HEADER..]) {
                frame.extend_from_slice(unit);
                if end {
                    if has_key(&frame) {
                        need_key = false;
                        m.keys += 1;
                    }
                    if need_key {
                        m.held += 1;
                        frame.clear();
                        continue;
                    }
                    if let Some(s) = &mut screen
                        && s.write_all(&frame).and_then(|()| s.flush()).is_err()
                    {
                        eprintln!("la finestra è chiusa");
                        finish(&mut record);
                        return;
                    }
                    if let Some(r) = &mut record {
                        r.write_all(&frame).expect("registrazione");
                    }
                    m.frames += 1;
                    m.bytes += frame.len() as u64;
                    if let Some(at) = first_seen.remove(&h.time) {
                        m.gather.push(t - at);
                    }
                    frame.clear();
                }
            }
        }
        first_seen.retain(|_, at| t < *at + 1_000_000);
        if t >= reported + 5_000_000 {
            report(&mut m, &mut order, &asm, t - reported);
            trouble = asm.broken;
            reported = t;
        }
    }
}

fn report(m: &mut Measures, order: &mut Order, asm: &Assembler, span: u64) {
    let s = std::mem::take(&mut order.stats);
    m.gather.sort_unstable();
    let pick = |q: usize| m.gather.get(m.gather.len().saturating_sub(1) * q / 100).copied().unwrap_or(0);
    eprintln!(
        "{:.1} quadri/s, {} kbit/s; raccolta del quadro mediana {} us, 95% {} us; pacchetti {}, chiesti {}, recuperati {}, persi {}, doppi {}, tardi {}; unità rotte {}, sigilli rifiutati {}; quadri chiave {}, quadri tenuti fermi {}",
        m.frames as f64 * 1e6 / span as f64,
        m.bytes * 8_000 / span,
        pick(50),
        pick(95),
        s.received,
        s.asked,
        s.recovered,
        s.lost,
        s.twice,
        s.late,
        asm.broken,
        m.bad_seal,
        m.keys,
        m.held
    );
    *m = Measures::default();
}

/// Il quadro contiene un'unità IDR (tipo 5)?
fn has_key(frame: &[u8]) -> bool {
    frame.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 5)
}

fn finish(record: &mut Option<BufWriter<File>>) {
    if let Some(r) = record {
        _ = r.flush();
    }
}

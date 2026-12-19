//! Il viaggio intero: quadri video dal tablet al ricevitore su una rete finta che perde, scambia e raddoppia pacchetti.

use std::collections::BTreeMap;

use rusty_cast::assemble::Assembler;
use rusty_cast::order::Order;
use rusty_cast::rtp::{HEADER, Header};
use rusty_cast::seal::{Seal, TAG};
use rusty_cast::history::History;
use rusty_cast::send::Sender;
use rusty_cast::{audio, kind, nack};

const KEY: [u8; 32] = [0x2a; 32];
const VIDEO: u32 = 0x5652_0001;
const RECEIVER: u32 = 0x5252_0002;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, per_thousand: u64) -> bool {
        self.below(1000) < per_thousand
    }
}

/// Una rete: ogni pacchetto arriva dopo 2-3,5 ms, o non arriva, o arriva due volte.
struct Net {
    rng: Rng,
    loss: u64,
    queue: BTreeMap<(u64, u64), Vec<u8>>,
    serial: u64,
}

impl Net {
    fn send(&mut self, now: u64, packet: &[u8]) {
        if self.rng.chance(self.loss) {
            return;
        }
        let copies = if self.rng.chance(10) { 2 } else { 1 };
        for _ in 0..copies {
            let at = now + 2000 + self.rng.below(1500);
            self.serial += 1;
            self.queue.insert((at, self.serial), packet.to_vec());
        }
    }
    fn due(&mut self, now: u64) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while let Some(e) = self.queue.first_entry() {
            if e.key().0 > now {
                break;
            }
            out.push(e.remove());
        }
        out
    }
}

/// Le unità di prova: il numero dell'unità nei primi byte dopo il tipo, poi contenuto a caso.
fn frames(rng: &mut Rng, count: usize) -> Vec<Vec<Vec<u8>>> {
    let mut n = 0u32;
    (0..count)
        .map(|f| {
            let units = 1 + rng.below(4) as usize;
            (0..units)
                .map(|_| {
                    let big = if rng.chance(100) { 40_000 } else { 4_000 };
                    let len = 5 + rng.below(big) as usize;
                    let mut u = vec![if f % 60 == 0 { 0x65 } else { 0x41 }];
                    u.extend_from_slice(&n.to_be_bytes());
                    u.extend((5..len).map(|_| rng.next() as u8));
                    n += 1;
                    u
                })
                .collect()
        })
        .collect()
}

struct Run {
    units: Vec<Vec<u8>>,
    frames_closed: usize,
    order: Order,
    broken: u64,
    resent: usize,
}

/// Manda `frames` a 60 quadri al secondo; il ricevitore chiede i persi se `ask`.
fn run(seed: u64, loss: u64, ask: bool, first: u16, frames: &[Vec<Vec<u8>>]) -> Run {
    let mut ring = Box::new(History::<128>::new());
    let mut sender = Sender::new(VIDEO, kind::H264, Seal::new(&KEY), first, &mut ring);
    let open = Seal::new(&KEY);
    let mut there = Net { rng: Rng(seed), loss, queue: BTreeMap::new(), serial: 0 };
    let mut back = Net { rng: Rng(seed ^ 0x9e37_79b9), loss, queue: BTreeMap::new(), serial: 0 };
    let mut order = Order::new(1_000, 6_000, 30_000);
    let mut asm = Assembler::default();
    let (mut units, mut frames_closed, mut resent) = (Vec::new(), 0, 0);
    let mut lost = Vec::new();
    let end = frames.len() as u64 * 16_667 + 100_000;
    let mut now = 0u64;
    while now < end {
        // Il tablet: un quadro ogni 16,667 ms, e le richieste dei persi.
        let f = (now / 16_667) as usize;
        if now % 16_667 < 500 && f < frames.len() {
            let time = f as u32 * 1500;
            let n = frames[f].len();
            for (i, u) in frames[f].iter().enumerate() {
                sender.unit(u, time, i + 1 == n, &mut |p| there.send(now, p));
            }
        }
        for req in back.due(now) {
            assert_eq!(nack::read(&req, |seq| resent += sender.resend(seq, &mut |p| there.send(now, p)) as usize), Some(VIDEO));
        }
        // Il ricevitore.
        for mut p in there.due(now) {
            let h = Header::read(&p).expect("intestazione nostra");
            let index = order.index(h.seq);
            let len = open.open(index, &mut p).expect("sigillo buono");
            order.put(index, now, &p[..len]);
        }
        if ask {
            lost.clear();
            order.missing(now, &mut lost);
            for chunk in lost.chunks(17 * nack::MAX).take(4) {
                let mut req = [0u8; 12 + 4 * nack::MAX];
                let n = nack::write(RECEIVER, VIDEO, chunk, &mut req);
                back.send(now, &req[..n]);
            }
        }
        while let Some((index, p)) = order.take(now) {
            let marker = Header::read(p).unwrap().marker;
            if let Some((u, end_of_frame)) = asm.push(index, marker, &p[HEADER..]) {
                assert_eq!(&u[..4], &[0, 0, 0, 1]);
                units.push(u[4..].to_vec());
                frames_closed += end_of_frame as usize;
            }
        }
        now += 500;
    }
    Run { units, frames_closed, broken: asm.broken, order, resent }
}

#[test]
fn con_le_richieste_arriva_tutto_anche_col_tre_per_cento_perso() {
    let mut rng = Rng(0x5eed);
    let frames = frames(&mut rng, 240);
    let all: Vec<Vec<u8>> = frames.iter().flatten().cloned().collect();
    // Si parte vicino alla fine del contatore a 16 bit: il giro avviene durante la prova.
    let r = run(7, 30, true, 65_000, &frames);
    let s = r.order.stats;
    println!("{s:?}, rimandati {}", r.resent);
    assert!(s.asked > 0 && s.recovered > 0 && s.twice > 0, "la rete ha perso e raddoppiato davvero");
    assert_eq!(s.lost, 0);
    assert_eq!(r.broken, 0);
    assert_eq!(r.units.len(), all.len());
    assert!(r.units == all, "ogni unità arriva identica e in ordine");
    assert_eq!(r.frames_closed, frames.len());
}

#[test]
fn senza_richieste_si_perde_ma_non_si_rompe_niente() {
    let mut rng = Rng(0xfeed);
    let frames = frames(&mut rng, 240);
    let all: Vec<Vec<u8>> = frames.iter().flatten().cloned().collect();
    let r = run(11, 30, false, 0, &frames);
    let s = r.order.stats;
    println!("{s:?}, unità arrivate {} su {}, rotte {}", r.units.len(), all.len(), r.broken);
    assert!(s.lost > 0 && r.units.len() < all.len());
    // Ogni unità consegnata è una vera, intera, e l'ordine è quello di partenza.
    let mut last = None;
    for u in &r.units {
        let n = u32::from_be_bytes([u[1], u[2], u[3], u[4]]) as usize;
        assert_eq!(u, &all[n], "unità {n} rovinata");
        assert!(last < Some(n));
        last = Some(n);
    }
}

#[test]
fn i_pacchetti_estranei_o_toccati_non_entrano() {
    let mut ring = History::<16>::new();
    let mut sender = Sender::new(VIDEO, kind::L16, Seal::new(&KEY), 9, &mut ring);
    let mut sent = Vec::new();
    let samples: Vec<i16> = (0..2 * audio::BLOCK as i16).map(|i| i * 37).collect();
    sender.sound(&samples, 480, true, &mut |p| sent.push(p.to_vec()));
    let p = &sent[0];
    assert_eq!(p.len(), HEADER + 4 * audio::BLOCK + TAG);
    let open = Seal::new(&KEY);
    let mut good = p.clone();
    let len = open.open(9, &mut good).unwrap();
    let mut back = vec![0i16; samples.len()];
    assert_eq!(audio::unpack(&good[HEADER..len], &mut back), samples.len());
    assert_eq!(back, samples);
    assert!(Header::read(&good).unwrap().marker);

    for at in [1, 5, 9, HEADER, p.len() - 1] {
        let mut bad = p.clone();
        bad[at] ^= 4;
        assert_eq!(open.open(9, &mut bad), None, "byte {at} toccato");
    }
    assert_eq!(Seal::new(&[1; 32]).open(9, &mut p.clone()), None);
}

/// SPS e PPS dello schermo, in `target/sim/parametri.h264`: `ffprobe` li deve leggere come 1024 × 600, Baseline vincolato 4.1.
#[test]
fn i_parametri_per_ffprobe() {
    use rusty_cast::syntax::{Shape, pps, sps};
    let mut out = vec![0u8; 64];
    let n = sps(Shape { width: 1024, height: 600 }, &mut out);
    let m = pps(26, &mut out[n..]);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/sim");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("parametri.h264"), &out[..n + m]).unwrap();
}

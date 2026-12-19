//! La trasmissione dello schermo (piano T): quando un ricevitore guarda, il codificatore H.264 legge il quadro sullo
//! schermo e lo consegna alla rete ([`rusty_net::cast`]). Si trasmette tutto, sistema compreso: è il quadro finito.
//!
//! Quadri P, che portano solo ciò che è cambiato, e un quadro chiave all'inizio, quando il ricevitore ha perso un pezzo
//! (lo chiede) e ogni 5 s. Il passo lo dà il Wi-Fi: un quadro nuovo parte solo quando il precedente è uscito tutto.

use core::sync::atomic::Ordering;

use log::{error, info};
use rusty_bsp::h264::{Encoder, Outer, Source, outer_sizes};
use rusty_bsp::panel::FRONT;
use rusty_cast::syntax::{NAL_IDR, NAL_SLICE, Shape, pps, slice_header, sps};
use rusty_net::cast;
use rusty_rt as rt;

const STREAM: usize = 512 * 1024;
const SIZES: (usize, usize) = outer_sizes(64, 38);
/// La PSRAM che serve al codificatore: il ricostruito e il flusso.
pub const ROOM: usize = SIZES.0 + SIZES.1 + STREAM;
const QP: u8 = 26;
/// Al più 30 quadri al secondo, per cominciare.
const PERIOD: u64 = 33_333;
/// Un quadro chiave almeno ogni tanto, anche se nessuno lo chiede.
const KEY_EVERY: u64 = 5_000_000;

pub fn run(memory: &'static mut [u8]) -> ! {
    let (db12, rest) = memory.split_at_mut(SIZES.0);
    let (db4, stream) = rest.split_at_mut(SIZES.1);
    let mut encoder = Encoder::new(1024, 600, Outer { db12, db4, stream });
    // Dove si era fermato prima del riavvio, se si era fermato qui (vedi `STEP`): 1 nell'invio.
    let last = rusty_bsp::h264::STEP.swap(0, Ordering::Relaxed);
    if last != 0 {
        error!("trasmissione: prima del riavvio era al passo {last}");
    }
    let mut key = [0u8; 64];
    let shape = Shape { width: 1024, height: 600 };
    let n = sps(shape, &mut key);
    let n = n + pps(QP, &mut key[n..]);
    // Il chip comincia dall'intestazione di fetta: codice d'inizio e intestazione NAL li mettiamo noi. Il quadro chiave
    // porta anche SPS e PPS, così chi arriva o ha perso qualcosa riparte da lì.
    key[n..n + 5].copy_from_slice(&[0, 0, 0, 1, NAL_IDR]);
    let key = &key[..n + 5];
    let predicted = [0, 0, 0, 1, NAL_SLICE];
    let (mut id, mut frame) = (0u16, 0u8);
    // Il primo quadro è chiave, poi solo quando serve: un ricevitore che ha perso un pezzo, un errore, o ogni 5 s.
    let (mut idr, mut last_idr) = (true, 0u64);
    let mut next = rt::now();
    let (mut count, mut keys, mut busy, mut bytes, mut since) = (0u32, 0u32, 0u64, 0u64, rt::now());
    loop {
        if !cast::watching() {
            rt::sleep(100_000);
            (next, idr) = (rt::now(), true);
            continue;
        }
        let now = rt::now();
        if now < next {
            rt::sleep(next - now);
        }
        next = next.max(rt::now() - PERIOD) + PERIOD;
        idr |= cast::take_refresh() || rt::now() >= last_idr + KEY_EVERY;
        let screen = FRONT.load(Ordering::Acquire);
        let header = if idr {
            // Due quadri chiave di fila devono avere numeri diversi.
            id = id.wrapping_add(1);
            frame = 0;
            slice_header(true, 0, id & 1, 0)
        } else {
            // `frame_num` su 4 bit (SPS): da 1 a 15, poi di nuovo da 0.
            frame = (frame + 1) % 16;
            slice_header(false, frame, 0, 0)
        };
        let start = rt::now();
        match encoder.encode(Source::Rgb565(screen as *const u8), QP, (header.bits, header.len), idr, || rt::sleep(500)) {
            Ok(done) => {
                busy += done.micros;
                bytes += done.bytes as u64;
                count += 1;
                keys += idr as u32;
                if idr {
                    last_idr = start;
                }
                rusty_bsp::h264::STEP.store(1, Ordering::Relaxed);
                cast::send(encoder.framed(if idr { key } else { &predicted }, done.bytes), start);
                rusty_bsp::h264::STEP.store(0, Ordering::Relaxed);
                idr = false;
            }
            Err(stuck) => {
                error!("trasmissione: il codificatore si è fermato a {stuck:?}");
                idr = true;
                rt::sleep(100_000);
            }
        }
        if rt::now() >= since + 5_000_000 {
            info!(
                "trasmissione: {count} quadri codificati ({keys} chiave), {} us e {} byte l'uno",
                busy / count.max(1) as u64,
                bytes / count.max(1) as u64
            );
            (count, keys, busy, bytes, since) = (0, 0, 0, 0, rt::now());
        }
    }
}

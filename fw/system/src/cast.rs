//! La trasmissione dello schermo (piano T): quando un ricevitore guarda, il codificatore H.264 legge il quadro sullo
//! schermo e lo consegna alla rete ([`rusty_net::cast`]). Si trasmette tutto, sistema compreso: è il quadro finito.
//!
//! Per ora ogni quadro è un quadro I, indipendente: un pacchetto perso rovina al più un quadro. I quadri P, molto più
//! piccoli, vengono dopo. Il passo lo dà il Wi-Fi: un quadro nuovo parte solo quando il precedente è uscito tutto.

use core::sync::atomic::Ordering;

use log::{error, info};
use rusty_bsp::h264::{Encoder, Outer, Source, outer_sizes};
use rusty_bsp::panel::FRONT;
use rusty_cast::syntax::{NAL_IDR, Shape, pps, slice_header, sps};
use rusty_net::cast;
use rusty_rt as rt;

const STREAM: usize = 512 * 1024;
const SIZES: (usize, usize) = outer_sizes(64, 38);
/// La PSRAM che serve al codificatore: il ricostruito e il flusso.
pub const ROOM: usize = SIZES.0 + SIZES.1 + STREAM;
const QP: u8 = 26;
/// Al più 30 quadri al secondo, per cominciare.
const PERIOD: u64 = 33_333;

pub fn run(memory: &'static mut [u8]) -> ! {
    let (db12, rest) = memory.split_at_mut(SIZES.0);
    let (db4, stream) = rest.split_at_mut(SIZES.1);
    let mut encoder = Encoder::new(1024, 600, Outer { db12, db4, stream });
    let mut head = [0u8; 64];
    let shape = Shape { width: 1024, height: 600 };
    let n = sps(shape, &mut head);
    let n = n + pps(QP, &mut head[n..]);
    // Il chip comincia dall'intestazione di fetta: codice d'inizio e intestazione NAL li mettiamo noi.
    head[n..n + 5].copy_from_slice(&[0, 0, 0, 1, NAL_IDR]);
    let head = &head[..n + 5];
    let mut id = 0u16;
    let mut next = rt::now();
    let (mut count, mut busy, mut since) = (0u32, 0u64, rt::now());
    loop {
        if !cast::watching() {
            rt::sleep(100_000);
            next = rt::now();
            continue;
        }
        let now = rt::now();
        if now < next {
            rt::sleep(next - now);
        }
        next = next.max(rt::now() - PERIOD) + PERIOD;
        let screen = FRONT.load(Ordering::Acquire);
        // Due quadri I di fila devono avere numeri diversi.
        let header = slice_header(true, 0, id & 1, 0);
        id = id.wrapping_add(1);
        let start = rt::now();
        match encoder.intra(Source::Rgb565(screen as *const u8), QP, (header.bits, header.len), || rt::sleep(500)) {
            Ok(done) => {
                busy += done.micros;
                count += 1;
                cast::send(encoder.framed(head, done.bytes), start);
            }
            Err(stuck) => {
                error!("trasmissione: il codificatore si è fermato a {stuck:?}");
                rt::sleep(1_000_000);
            }
        }
        if rt::now() >= since + 5_000_000 {
            info!("trasmissione: {count} quadri codificati, {} us l'uno", busy / count.max(1) as u64);
            (count, busy, since) = (0, 0, rt::now());
        }
    }
}

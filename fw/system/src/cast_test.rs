//! Prova del codificatore H.264 (piano T1): un quadro di un colore solo, generato dal chip, e uno dello schermo. Il
//! flusso, con le nostre intestazioni davanti, esce nel log in esadecimale: `tools/h264dump.py` lo rimette in un file per
//! `ffprobe` e `ffmpeg`.

use log::{error, info};
use rusty_bsp::h264::{Encoder, Outer, Source, outer_sizes, snapshot};
use rusty_cast::syntax::{Shape, pps, slice_header, sps};
use rusty_rt as rt;

const STREAM: usize = 512 * 1024;
const SIZES: (usize, usize) = outer_sizes(64, 38);
/// La PSRAM che serve: il ricostruito e il flusso.
pub const ROOM: usize = SIZES.0 + SIZES.1 + STREAM;
const QP: u8 = 26;

fn dump(name: &str, data: &[u8]) {
    for (i, chunk) in data.chunks(48).enumerate() {
        let mut hex = [0u8; 96];
        for (k, b) in chunk.iter().enumerate() {
            hex[2 * k] = b"0123456789abcdef"[(b >> 4) as usize];
            hex[2 * k + 1] = b"0123456789abcdef"[(b & 15) as usize];
        }
        info!("H264 {name} {:06x} {}", i * 48, core::str::from_utf8(&hex[..2 * chunk.len()]).unwrap_or(""));
    }
    info!("H264 {name} fine {}", data.len());
}

pub fn run(memory: &'static mut [u8], screen: usize) {
    // La home è già disegnata.
    rt::sleep(8_000_000);
    let (db12, rest) = memory.split_at_mut(SIZES.0);
    let (db4, stream) = rest.split_at_mut(SIZES.1);
    let mut encoder = Encoder::new(1024, 600, Outer { db12, db4, stream });
    let mut head = [0u8; 64];
    let shape = Shape { width: 1024, height: 600 };
    let n = sps(shape, &mut head);
    let n = n + pps(QP, &mut head[n..]);
    let sources = [("prova", Source::Test { y: 81, u: 90, v: 240 }), ("schermo", Source::Rgb565(screen as *const u8))];
    for (name, source) in sources {
        let header = slice_header(true, 0, 0, 0);
        info!("H264 {name}: intestazione {:016x} di {} bit", header.bits, header.len);
        match encoder.intra(source, QP, (header.bits, header.len)) {
            Ok(done) => {
                info!(
                    "H264 {name}: {} byte, {} us, {} bit, QP medio {}",
                    done.bytes,
                    done.micros,
                    done.bits,
                    done.qp_sum / (64 * 38)
                );
                let data = encoder.stream(done.bytes.min(96 * 1024));
                dump(name, &head[..n]);
                // Il flusso grezzo, così com'è: se il chip scrive da solo codice d'inizio o intestazione NAL lo si vede qui.
                dump(name, data);
            }
            Err(stuck) => error!("H264 {name}: fermo a {stuck:?}, registri {:08x?}", snapshot()),
        }
        rt::sleep(500_000);
    }
}

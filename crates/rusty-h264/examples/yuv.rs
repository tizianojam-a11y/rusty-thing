//! Prova dal PC: decodifica un flusso Annex B (`.264`) e scrive i quadri ritagliati in YUV 4:2:0, per confrontarli
//! con quelli di ffmpeg. `cargo run --release --example yuv -- in.264 out.yuv`

use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let data = std::fs::read(&args[1]).unwrap();
    let mut out = Vec::new();
    let mut d = rusty_h264::Decoder::new();
    // Con la feature `profile`, `H264_SKIP` spegne dei pezzi per misurarne il costo (vedi `profile::SKIP`).
    #[cfg(feature = "profile")]
    if let Ok(v) = std::env::var("H264_SKIP") {
        rusty_h264::profile::SKIP.store(v.parse().unwrap(), std::sync::atomic::Ordering::Relaxed);
    }
    let t = Instant::now();
    let mut frames = 0;
    let write = |d: &mut rusty_h264::Decoder, out: &mut Vec<u8>, frames: &mut usize| {
        while let Some(f) = d.take() {
            let c = d.crop;
            for (k, p) in f.planes.iter().enumerate() {
                let s = if k == 0 { 1 } else { 2 };
                let (x0, x1) = (c[0] as usize / s, p.width - c[1] as usize / s);
                let (y0, y1) = (c[2] as usize / s, p.height - c[3] as usize / s);
                for y in y0..y1 {
                    out.extend_from_slice(&p.data[y * p.width + x0..y * p.width + x1]);
                }
            }
            *frames += 1;
            d.recycle(f);
        }
    };
    let mut i = 0;
    let starts: Vec<usize> = (0..data.len().saturating_sub(3)).filter(|&k| data[k] == 0 && data[k + 1] == 0 && data[k + 2] == 1).collect();
    for (n, &s) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map_or(data.len(), |&e| if data[e - 1] == 0 { e - 1 } else { e });
        if let Err(e) = d.nal(&data[s + 3..end]) {
            eprintln!("NAL {n} (tipo {}): {e:?}", data[s + 3] & 31);
        }
        write(&mut d, &mut out, &mut frames);
        i += 1;
    }
    d.flush();
    write(&mut d, &mut out, &mut frames);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    eprintln!("{i} NAL, {frames} quadri in {ms:.1} ms ({:.2} ms a quadro)", ms / frames.max(1) as f64);
    #[cfg(feature = "trace")]
    for (k, ns) in rusty_h264::PLANE_NS.iter().enumerate() {
        eprintln!("{} {}: {:.3} ms a quadro", if k < 3 { "piano" } else { "miscela" }, k % 3, ns.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6 / frames.max(1) as f64);
    }
    #[cfg(feature = "trace")]
    for ((area, frac, bi), n) in rusty_h264::COUNTS.lock().unwrap().iter() {
        eprintln!("blocchi {area:3} px, {frac} frazionarie, bi {bi}: {n} ({} a quadro)", n / frames.max(1) as u64);
    }
    std::fs::write(&args[2], out).unwrap();
}

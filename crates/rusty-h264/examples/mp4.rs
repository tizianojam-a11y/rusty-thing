//! Prova dal PC: decodifica la traccia H.264 di un MP4 a frammenti (anche tagliato: solo i pezzi interi) e scrive i
//! quadri in YUV 4:2:0. `cargo run --release --example mp4 -- in.mp4 out.yuv`

use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let data = std::fs::read(&args[1]).unwrap();
    let (head, sidx) = rusty_mp4::layout(&data).expect("testa");
    let track = rusty_mp4::track(&data[..head]).unwrap();
    let rusty_mp4::Codec::Avc { width, height, profile, level, nal_length, sps, pps } = &track.codec else { panic!("non H.264") };
    eprintln!("{width}x{height}, profilo {profile}, livello {level}");
    let (at, len) = sidx.unwrap();
    let index = rusty_mp4::index(&data[at..at + len], at as u64).unwrap();
    let mut d = rusty_h264::Decoder::new();
    // Con `H264_PAR=1` le immagini non di riferimento le decodifica un secondo filo.
    d.parallel = std::env::var("H264_PAR").is_ok();
    let (to_worker, jobs) = std::sync::mpsc::channel::<rusty_h264::Job>();
    let (back, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for j in jobs {
            back.send(j.run()).unwrap();
        }
    });
    let mut sent = 0usize;
    for n in sps.iter().chain(pps) {
        d.nal(n).unwrap();
    }
    let (mut out, mut frames, mut samples) = (Vec::new(), 0, 0);
    let write = |d: &mut rusty_h264::Decoder, out: &mut Vec<u8>, frames: &mut usize| {
        while let Some(f) = d.take() {
            let c = d.crop;
            for (k, p) in f.planes.iter().enumerate() {
                let s = if k == 0 { 1 } else { 2 };
                for y in c[2] as usize / s..p.height - c[3] as usize / s {
                    out.extend_from_slice(&p.data[y * p.width + c[0] as usize / s..y * p.width + p.width - c[1] as usize / s]);
                }
            }
            *frames += 1;
            d.recycle(f);
        }
    };
    let t = Instant::now();
    for p in &index.pieces {
        let (a, b) = (p.at as usize, p.at as usize + p.len as usize);
        if b > data.len() {
            break;
        }
        let piece = &data[a..b];
        for s in rusty_mp4::samples(piece, &track).unwrap() {
            for nal in rusty_mp4::nals(&piece[s.at..s.at + s.len as usize], *nal_length) {
                if let Err(e) = d.nal(nal) {
                    eprintln!("campione {samples}: {e:?}");
                }
            }
            samples += 1;
            while let Some(j) = d.job() {
                to_worker.send(j).unwrap();
                sent += 1;
            }
            // Si aspetta l'altro filo solo quando il prossimo quadro da mostrare è suo.
            while let Ok(r) = done.try_recv() {
                d.done(r);
                sent -= 1;
            }
            write(&mut d, &mut out, &mut frames);
            if sent > 1 {
                d.done(done.recv().unwrap());
                sent -= 1;
                write(&mut d, &mut out, &mut frames);
            }
        }
    }
    d.flush();
    while let Some(j) = d.job() {
        to_worker.send(j).unwrap();
        sent += 1;
    }
    for _ in 0..sent {
        d.done(done.recv().unwrap());
    }
    write(&mut d, &mut out, &mut frames);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    eprintln!("{samples} campioni, {frames} quadri in {ms:.1} ms ({:.2} ms a quadro)", ms / frames.max(1) as f64);
    std::fs::write(&args[2], out).unwrap();
}

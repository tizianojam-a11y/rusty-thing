//! Clip fatte da noi con ffmpeg (`testsrc2` 176x144, libx264 profilo Main): i quadri devono uscire identici a quelli
//! che ffmpeg stesso decodifica. Si confronta l'impronta FNV-1a a 64 bit di tutti i quadri YUV 4:2:0 in fila.
//!
//! - `prova-p.264`: `-bf 0` (quadri I e P, filtro acceso);
//! - `prova-b-temporale.264`: `-bf 3 -x264-params direct=temporal`;
//! - `prova-b-piramide.264`: `-bf 3 -x264-params weightp=2:b-pyramid=normal:ref=4`, 2 secondi;
//! - `prova-high-intra.264`: profilo High con rumore, soli quadri I a blocchi 8x8 e 4x4 (`partitions=i8x8,i4x4`);
//! - `prova-high-b.264`: 320x192, profilo High, `8x8dct=1:bframes=3:b-pyramid=2:weightp=2:direct=temporal:partitions=all`;
//! - `prova-360.264`: 640x360 come i video di YouTube (profilo Main, CABAC, quadri B, pesi), 3 secondi.
//!
//! L'impronta è della parte visibile, dopo il ritaglio: è quella del file `.yuv` che scrive ffmpeg. E ogni quadro esce
//! anche nel formato del PPA ([`rusty_h264::packed`]), che deve avere gli stessi punti.

fn fnv(h: &mut u64, data: &[u8]) {
    for &b in data {
        *h = (*h ^ b as u64).wrapping_mul(0x100000001b3);
    }
}

/// Il DMA finto del [`rusty_h264::packed::Mover`]: copia subito, e controlla ciò che il DMA vero pretende.
unsafe fn copy(to: *mut u8, from: *const u8, len: usize) {
    assert!(to as usize % 128 == 0 && from as usize % 128 == 0 && len % 128 == 0 && len <= 16 * 1024, "copia storta");
    // SAFETY: lo promette chi chiama.
    unsafe { to.copy_from_nonoverlapping(from, len) };
}

fn mover() -> rusty_h264::packed::Mover {
    rusty_h264::packed::Mover::new(vec![0u8; 15 * 1024 + 100].leak(), copy, || ())
}

fn decode(data: &[u8]) -> (usize, u64) {
    let serial = decode_with(data, false);
    assert_eq!(decode_with(data, true), serial, "in parallelo deve uscire lo stesso");
    serial
}

/// Con `parallel` i lavori si tengono e si fanno tardi, a due a due e dall'ultimo, come se li facesse un altro filo lento.
fn decode_with(data: &[u8], parallel: bool) -> (usize, u64) {
    decode_as(data, parallel, false)
}

/// Con `light` le immagini che nessuna usa per predire restano senza il filtro dei bordi.
fn decode_as(data: &[u8], parallel: bool, light: bool) -> (usize, u64) {
    let mut d = rusty_h264::Decoder::new();
    d.parallel = parallel;
    d.packed = true;
    d.mover = Some(mover());
    let mut other = mover();
    let mut h = 0xcbf29ce484222325u64;
    let mut frames = 0;
    let mut held = Vec::new();
    let starts: Vec<usize> = (0..data.len() - 3).filter(|&k| data[k..k + 3] == [0, 0, 1]).collect();
    let mut take = |d: &mut rusty_h264::Decoder| {
        while let Some(f) = d.take() {
            let [l, r, t, b] = d.crop.map(|c| c as usize);
            for (i, p) in f.planes.iter().enumerate() {
                let k = if i == 0 { 1 } else { 2 };
                for row in p.data.chunks_exact(p.width).take(p.height - b / k).skip(t / k) {
                    fnv(&mut h, &row[l / k..p.width - r / k]);
                }
            }
            let packed = f.packed.as_ref().expect("formato del PPA");
            let w = packed.width;
            for (y, row) in packed.bytes().chunks_exact(w * 3 / 2).take(packed.height).enumerate() {
                let c = &f.planes[1 + y % 2];
                let want: Vec<u8> = (0..w / 2).flat_map(|x| [c.data[y / 2 * c.width + x], f.planes[0].data[y * w + 2 * x], f.planes[0].data[y * w + 2 * x + 1]]).collect();
                assert!(row == &want[..], "riga {y} del formato del PPA");
            }
            frames += 1;
            d.recycle(f);
        }
    };
    for (n, &s) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map_or(data.len(), |&e| if data[e - 1] == 0 { e - 1 } else { e });
        d.nal(&data[s + 3..end]).unwrap();
        held.extend(core::iter::from_fn(|| d.job()));
        if held.len() >= 2 {
            while let Some(mut j) = held.pop() {
                if light {
                    j.light();
                }
                d.done(j.run_with(Some(&mut other)));
            }
        }
        take(&mut d);
    }
    d.flush();
    held.extend(core::iter::from_fn(|| d.job()));
    while let Some(mut j) = held.pop() {
        if light {
            j.light();
        }
        d.done(j.run());
    }
    take(&mut d);
    assert_eq!(d.pending(), 0);
    (frames, h)
}

/// L'impronta del solo formato del PPA, decodificando in parallelo, con o senza `slim` e con la memoria riservata.
fn packed_only(data: &[u8], slim: bool) -> (usize, u64, usize) {
    let mut d = rusty_h264::Decoder::new();
    d.parallel = true;
    d.packed = true;
    d.slim = slim;
    d.mover = Some(mover());
    let mut other = mover();
    let (mut h, mut frames, mut thin) = (0xcbf29ce484222325u64, 0, 0);
    let starts: Vec<usize> = (0..data.len() - 3).filter(|&k| data[k..k + 3] == [0, 0, 1]).collect();
    let mut take = |d: &mut rusty_h264::Decoder| {
        while let Some(f) = d.take() {
            fnv(&mut h, f.packed.as_ref().expect("formato del PPA").bytes());
            thin += f.planes[0].data.is_empty() as usize;
            frames += 1;
            d.recycle(f);
        }
    };
    for (n, &s) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map_or(data.len(), |&e| if data[e - 1] == 0 { e - 1 } else { e });
        d.nal(&data[s + 3..end]).unwrap();
        if n == 1 {
            assert!(d.reserve(5, 8) > 0, "dopo SPS e PPS la memoria si riserva");
        }
        while let Some(j) = d.job() {
            d.done(j.run_with(Some(&mut other)));
        }
        take(&mut d);
    }
    d.flush();
    while let Some(j) = d.job() {
        d.done(j.run());
    }
    take(&mut d);
    (frames, h, thin)
}

/// La staffetta: due fili prendono le immagini nell'ordine in cui escono, riferimenti compresi, e chi predice aspetta le
/// righe che legge. Gli stessi quadri, a ogni giro.
#[test]
fn staffetta() {
    use std::sync::{Mutex, atomic::{AtomicBool, AtomicUsize, Ordering}};
    static WAITS: AtomicUsize = AtomicUsize::new(0);
    fn wait() {
        WAITS.fetch_add(1, Ordering::Relaxed);
        std::thread::yield_now();
    }
    for data in [&include_bytes!("data/prova-b-piramide.264")[..], &include_bytes!("data/prova-360.264")[..]] {
        let (frames, h, _) = packed_only(data, true);
        for _ in 0..4 {
            let (todo, done, stop) = (Mutex::new(std::collections::VecDeque::<rusty_h264::Job>::new()), Mutex::new(Vec::new()), AtomicBool::new(false));
            let run = |own: &mut rusty_h264::packed::Mover| {
                let Some(mut job) = todo.lock().unwrap().pop_front() else { return false };
                job.idle = wait;
                let d = job.run_with(Some(own));
                done.lock().unwrap().push(d);
                true
            };
            let got = std::thread::scope(|s| {
                for _ in 0..2 {
                    s.spawn(|| {
                        let mut own = mover();
                        while !stop.load(Ordering::Relaxed) {
                            if !run(&mut own) {
                                std::thread::yield_now();
                            }
                        }
                    });
                }
                let mut d = rusty_h264::Decoder::new();
                (d.parallel, d.packed, d.slim, d.relay) = (true, true, true, true);
                let (mut print, mut count, mut out) = (0xcbf29ce484222325u64, 0, 0usize);
                let starts: Vec<usize> = (0..data.len() - 3).filter(|&k| data[k..k + 3] == [0, 0, 1]).collect();
                for n in 0..=starts.len() {
                    if let Some(&s) = starts.get(n) {
                        let end = starts.get(n + 1).map_or(data.len(), |&e| if data[e - 1] == 0 { e - 1 } else { e });
                        d.nal(&data[s + 3..end]).unwrap();
                    } else {
                        d.flush();
                    }
                    while let Some(j) = d.job() {
                        out += 1;
                        todo.lock().unwrap().push_back(j);
                    }
                    // Al più quattro immagini in giro, come sulla scheda.
                    while out > if n < starts.len() { 4 } else { 0 } {
                        for x in core::mem::take(&mut *done.lock().unwrap()) {
                            d.done(x);
                            out -= 1;
                        }
                        std::thread::yield_now();
                    }
                    while let Some(f) = d.take() {
                        fnv(&mut print, f.packed.as_ref().expect("formato del PPA").bytes());
                        count += 1;
                        d.recycle(f);
                    }
                }
                stop.store(true, Ordering::Relaxed);
                (count, print)
            });
            assert_eq!(got, (frames, h));
        }
    }
    assert!(WAITS.load(Ordering::Relaxed) > 0, "qualche volta si è aspettato davvero");
}

/// L'impronta del formato del PPA che `cinema` controlla sulla scheda: vale perché [`decode`] prova che è fatto dei piani di
/// ffmpeg.
#[test]
fn impronta_di_cinema() {
    let (frames, h, _) = packed_only(include_bytes!("data/prova-360.264"), true);
    assert_eq!((frames, h), (90, 0x43b611443dde359f));
}

#[test]
fn quadri_magri_uguali() {
    for data in [&include_bytes!("data/prova-b-piramide.264")[..], &include_bytes!("data/prova-360.264")[..]] {
        let (frames, h, thin) = packed_only(data, false);
        assert_eq!(thin, 0);
        let (slim_frames, slim_h, slim_thin) = packed_only(data, true);
        assert_eq!((slim_frames, slim_h), (frames, h), "magri, il formato del PPA resta lo stesso");
        assert!(slim_thin > 0, "i quadri non di riferimento lasciano i piani");
    }
}

#[test]
fn quadri_i_e_p() {
    assert_eq!(decode(include_bytes!("data/prova-p.264")), (20, 0x2be9f5cd6b56a33d));
}

#[test]
fn quadri_b_diretto_temporale() {
    assert_eq!(decode(include_bytes!("data/prova-b-temporale.264")), (20, 0x5e08156fc295f898));
}

#[test]
fn quadri_b_piramide_pesi_e_riferimenti() {
    assert_eq!(decode(include_bytes!("data/prova-b-piramide.264")), (50, 0x66e060eb045fd4df));
}

#[test]
fn come_youtube_360p() {
    assert_eq!(decode(include_bytes!("data/prova-360.264")), (90, 0xc9921efe96426b76));
}

/// Il profilo High: trasformata e predizione intra a blocchi 8x8, mescolate a quelle 4x4.
#[test]
fn high() {
    assert_eq!(decode(include_bytes!("data/prova-high-intra.264")), (25, 0x1ca1c11ed6b77218));
    assert_eq!(decode(include_bytes!("data/prova-high-b.264")), (50, 0xec109e712807e622));
}

/// In fretta: come `ffmpeg -skip_loop_filter noref`, bit per bit. Cambiano 43 quadri su 90.
#[test]
fn senza_filtro_in_ritardo() {
    assert_eq!(decode_as(include_bytes!("data/prova-360.264"), true, true), (90, 0xe729ab6a90d3c98b));
}

#[test]
fn rotto_non_cade() {
    // Byte a caso dopo i parametri veri: errori sì, panico no.
    let data = include_bytes!("data/prova-p.264");
    let mut d = rusty_h264::Decoder::new();
    let mut x = 12345u32;
    let mut junk = data.to_vec();
    for b in junk.iter_mut().skip(200) {
        x = x.wrapping_mul(1103515245).wrapping_add(12345);
        if x >> 28 == 0 {
            *b = (x >> 16) as u8;
        }
    }
    for chunk in junk.split(|&b| b == 1) {
        let _ = d.nal(chunk);
    }
    d.flush();
}

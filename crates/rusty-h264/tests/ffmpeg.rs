//! Clip fatte da noi con ffmpeg (`testsrc2` 176x144, libx264 profilo Main): i quadri devono uscire identici a quelli
//! che ffmpeg stesso decodifica. Si confronta l'impronta FNV-1a a 64 bit di tutti i quadri YUV 4:2:0 in fila.
//!
//! - `prova-p.264`: `-bf 0` (quadri I e P, filtro acceso);
//! - `prova-b-temporale.264`: `-bf 3 -x264-params direct=temporal`;
//! - `prova-b-piramide.264`: `-bf 3 -x264-params weightp=2:b-pyramid=normal:ref=4`, 2 secondi.

fn fnv(h: &mut u64, data: &[u8]) {
    for &b in data {
        *h = (*h ^ b as u64).wrapping_mul(0x100000001b3);
    }
}

fn decode(data: &[u8]) -> (usize, u64) {
    let serial = decode_with(data, false);
    assert_eq!(decode_with(data, true), serial, "in parallelo deve uscire lo stesso");
    serial
}

/// Con `parallel` i lavori si tengono e si fanno tardi, a due a due e dall'ultimo, come se li facesse un altro filo lento.
fn decode_with(data: &[u8], parallel: bool) -> (usize, u64) {
    let mut d = rusty_h264::Decoder::new();
    d.parallel = parallel;
    let mut h = 0xcbf29ce484222325u64;
    let mut frames = 0;
    let mut held = Vec::new();
    let starts: Vec<usize> = (0..data.len() - 3).filter(|&k| data[k..k + 3] == [0, 0, 1]).collect();
    let mut take = |d: &mut rusty_h264::Decoder| {
        while let Some(f) = d.take() {
            for p in &f.planes {
                fnv(&mut h, &p.data);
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
            while let Some(j) = held.pop() {
                d.done(j.run());
            }
        }
        take(&mut d);
    }
    d.flush();
    held.extend(core::iter::from_fn(|| d.job()));
    while let Some(j) = held.pop() {
        d.done(j.run());
    }
    take(&mut d);
    assert_eq!(d.pending(), 0);
    (frames, h)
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

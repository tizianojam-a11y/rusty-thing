//! Il decodificatore JPEG del chip visto da un'app: la stessa foto del programma, molto prima; e i file rovinati non
//! fermano niente.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::vec::Vec;
use rusty_image::{Picture, Want, decode};
use rusty_sdk::{
    App,
    abi::{Error, Span, jpeg::Plan},
    jpeg::{Photo, Ready, chip},
    log, now, wait_until,
};

rusty_sdk::app!(main);

const PICTURES: [(&str, &[u8]); 8] = [
    ("4:4:4", include_bytes!("../../data/jpeg/full.jpg")),
    ("4:2:2", include_bytes!("../../data/jpeg/half.jpg")),
    ("4:2:0", include_bytes!("../../data/jpeg/quarter.jpg")),
    ("con ripartenze", include_bytes!("../../data/jpeg/restart.jpg")),
    ("codici su misura", include_bytes!("../../data/jpeg/optimized.jpg")),
    ("grigia", include_bytes!("../../data/jpeg/gray.jpg")),
    ("dispari", include_bytes!("../../data/jpeg/odd.jpg")),
    ("12 megapixel", include_bytes!("../../data/jpeg/photo.jpg")),
];

/// Scarto medio, in centesimi di 255esimi.
fn distance(a: &Picture, b: &Picture) -> u64 {
    if (a.width, a.height, a.full) != (b.width, b.height, b.full) {
        return 99_999;
    }
    let split = |v: u16| [(v >> 11) as i32 * 8, (v >> 5 & 63) as i32 * 4, (v & 31) as i32 * 8];
    let sum: u64 = a.pixels.iter().zip(&b.pixels).flat_map(|(a, b)| split(*a).into_iter().zip(split(*b))).map(|(a, b)| (a - b).unsigned_abs() as u64).sum();
    sum * 100 / (a.pixels.len() as u64 * 3)
}

fn main(_: App) {
    for side in [400, 1024] {
        let want = Want { width: side, height: side, under: [0; 3], as_is: false };
        for (name, data) in PICTURES {
            let t = now();
            let Some(p) = chip(data, want) else {
                log!("photos: {name}, il chip dice di no");
                continue;
            };
            let chip = now() - t;
            let t = now();
            let Ok(ours) = decode(data, want) else { return log!("photos: {name}, il programma dice di no") };
            log!("photos: {name} in {}x{}: chip {chip} us, programma {} us, scarto {} centesimi", p.width, p.height, now() - t, distance(&p, &ours));
            wait_until(now() + 15_000);
        }
    }
    // Quanto ci mette il solo chip, senza guardare le righe.
    let big = PICTURES[7].1;
    if let Ok(ready) = Ready::new(big) {
        let t = now();
        if let Ok(mut photo) = Photo::open(big, &ready) {
            while let Ok(Some(_)) = photo.next() {}
            log!("photos: 12 megapixel senza guardarli in {} us", now() - t);
        }
        // Lasciata a metà, poi da capo.
        let t = now();
        for _ in 0..50 {
            let _ = Photo::open(big, &ready).map(|mut p| p.next().map(|r| r.is_some()));
        }
        log!("photos: 50 volte lasciata a metà, {} us l'una", (now() - t) / 50);
        lies(&ready.plan, big);
    }
    ruined();
    let want = Want { width: 400, height: 400, under: [0; 3], as_is: false };
    let d = chip(PICTURES[2].1, want).zip(decode(PICTURES[2].1, want).ok()).map(|(a, b)| distance(&a, &b));
    log!("photos: dopo tutto questo funziona ancora, scarto {d:?}");
}

/// Piani che mentono: il sistema deve dire di no a tutti.
fn lies(good: &Plan, data: &[u8]) {
    let ask = |p: &Plan| -> Result<u32, Error> {
        let a: u32;
        // SAFETY: la chiamata legge solo `p`; se il piano passasse scriverebbe in `bands`, che qui non è mai memoria nostra.
        unsafe {
            core::arch::asm!("ecall", in("a7") rusty_sdk::abi::call::JPEG, inlateout("a0") p as *const Plan as u32 => a,
                inlateout("a1") size_of::<Plan>() as u32 => _, clobber_abi("C"));
        }
        Error::check(a)
    };
    let here = Span { start: data.as_ptr() as u32, len: data.len() as u32 };
    let code = Span { start: data.as_ptr() as u32 & !127, len: 1 << 18 };
    let wrong = [
        ("nel kernel", Plan { data: here, bands: Span { start: 0x4FF4_0000, len: 1 << 18 }, ..*good }),
        ("nel programma", Plan { data: here, bands: code, ..*good }),
        ("legge il kernel", Plan { data: Span { start: 0x4FF4_0000, len: 1024 }, bands: code, ..*good }),
        ("oltre la fine", Plan { data: here, bands: Span { start: 0xFFFF_FF80, len: 1 << 18 }, ..*good }),
        ("larga zero", Plan { data: here, width: 0, ..*good }),
        ("genere 9", Plan { data: here, sampling: 9, ..*good }),
    ];
    for (name, plan) in wrong {
        log!("photos: bugia, {name}: {:?}", ask(&plan));
    }
}

/// File rovinati a caso: dati, tabelle, misure.
fn ruined() {
    let (mut x, mut fine, mut no, mut worst) = (0x1234_5678u32, 0, 0, 0);
    let mut dice = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    let t = now();
    for round in 0..400 {
        let mut data: Vec<u8> = PICTURES[round % 7].1.to_vec();
        let head = Ready::new(&data).map_or(600, |r| r.scan + 14);
        for _ in 0..1 + dice() % 4 {
            // Metà nelle intestazioni e metà nei dati.
            let most = if dice() % 2 == 0 { head } else { data.len() };
            let at = dice() as usize % most;
            data[at] = dice() as u8;
        }
        if round % 5 == 0 {
            data.truncate(dice() as usize % data.len());
        }
        let t = now();
        match chip(&data, Want { width: 400, height: 400, under: [0; 3], as_is: false }) {
            Some(_) => fine += 1,
            None => no += 1,
        }
        worst = worst.max(now() - t);
    }
    log!("photos: 400 file rovinati, {fine} con un'immagine e {no} rifiutati, il più lento {worst} us, {} ms in tutto", (now() - t) / 1000);
}

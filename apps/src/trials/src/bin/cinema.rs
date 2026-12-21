//! Misura il decodificatore H.264 sulla scheda: decodifica la clip nostra a 360p (`rusty-h264`,
//! `tests/data/prova-360.264`, fatta con ffmpeg come i video di YouTube: profilo Main, CABAC, quadri B, pesi) e ne mostra
//! i quadri al centro dello schermo. Nel log i tempi: prima tutto, poi senza una fase alla volta (`profile::SKIP`: senza
//! filtro, senza moto, senza residuo, solo la lettura del flusso), così la differenza dice quanto costa. L'ultimo giro
//! usa i due core: le immagini non di riferimento (`Decoder::parallel`) le decodifica il secondo.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::{collections::VecDeque, sync::Arc, vec::Vec};
use rusty_h264::{Decoder, Done, Frame, Job, packed::Mover};
use rusty_sdk::{
    App, Picture,
    aside::{self, Shared},
    log, now,
    video,
};

rusty_sdk::app!(main);

const CLIP: &[u8] = include_bytes!("../../../../../crates/rusty-h264/tests/data/prova-360.264");

/// Lo sfondo nero intorno al video: si disegna nei primi tre quadri, uno per framebuffer, che poi lo ricordano.
struct Black;

impl Picture for Black {
    fn paint(&self, rows: &mut [u16], _width: usize, _y: usize) {
        rows.fill(0);
    }
}

/// Ciò che i due core si passano: le immagini da decodificare e quelle decodificate.
struct Talk {
    todo: VecDeque<Job>,
    done: VecDeque<Done>,
}

static TALK: Shared<Talk> = Shared::new(Talk { todo: VecDeque::new(), done: VecDeque::new() });

/// Quante immagini al più si danno al secondo core prima di farne qui: ognuna tiene circa 600 KB.
const QUEUE: usize = 3;

/// Quanto costa leggere una parola da 32 bit da un indirizzo non multiplo di 4, rispetto a uno allineato.
fn unaligned() {
    let buf = alloc::vec![1u8; 8192 + 8];
    let p0 = (buf.as_ptr() as usize + 3) & !3;
    for off in [0usize, 1, 2, 3] {
        let t = now();
        let mut sum = 0u32;
        for _ in 0..64 {
            for i in 0..2048 {
                let addr = p0 + off + 4 * i;
                let v: u32;
                // SAFETY: `addr..addr + 4` sta dentro `buf` (2048 parole più 8 byte di margine); si legge e basta.
                unsafe { core::arch::asm!("lw {0}, 0({1})", out(reg) v, in(reg) addr, options(readonly, nostack, preserves_flags)) };
                sum = sum.wrapping_add(v);
            }
        }
        log!("cinema: parole a +{off}: 131072 letture in {} us (somma {sum:#x})", now() - t);
    }
}

fn main(mut app: App) {
    unaligned();
    // La memoria interna dell'app, metà per filo: lì si compone il formato del PPA, che poi il DMA porta in PSRAM.
    let fast = core::mem::take(&mut app.fast);
    log!("cinema: memoria interna {} byte", fast.len());
    // SAFETY: la scheda è un P4 dalla revisione 3.0 e il sistema accende l'unità vettoriale per ogni task.
    let (bad, first) = unsafe { rusty_h264::pie::check(20_000) };
    log!("cinema: filtro vettoriale contro quello in Rust: {bad} casi sbagliati su 20000, primo {first:?}");
    // SAFETY: come sopra.
    let (bad, first) = unsafe { rusty_h264::pie::check_bilinear(20_000) };
    log!("cinema: croma vettoriale contro quello in Rust: {bad} righe sbagliate, prima {first:?}");
    // SAFETY: come sopra.
    let (bad, tried, first) = unsafe { rusty_h264::pie::check_weigh(30_000) };
    log!("cinema: miscela vettoriale contro la formula: {bad} sbagliate su {tried}, prima {first:?}");
    log!("cinema: filtro dei bordi vettoriale contro la formula, casi sbagliati (luma, croma, croma forte, copie girate): {:?} su 30000", rusty_h264::edges::check(30_000));
    log!("cinema: centro vettoriale contro la formula: {} quadrati sbagliati su 5000", rusty_h264::center::check(5000));
    log!("cinema: blocchi vettoriali contro le formule, sbagliati (copia, media, mezzo da 8, da 16): {:?} su 20000", rusty_h264::blocks::check(20_000));
    log!("cinema: righe per il PPA intrecciate contro quelle a parole: {} sbagliate su 5000", rusty_h264::blocks::check_weave(5000));
    let (here, there) = fast.split_at_mut(fast.len() / 2);
    let mut mover = Some(Mover::new(here, video::copy, video::sync));
    let mut other = Mover::new(there, video::copy, video::sync);
    let starts: Vec<usize> = (0..CLIP.len() - 3).filter(|&k| CLIP[k..k + 3] == [0, 0, 1]).map(|k| k + 3).collect();
    let (sw, sh) = app.screen.size();
    let bands = app.screen.bands();
    aside::start(move |side| {
        loop {
            match TALK.with(|t| t.todo.pop_front()) {
                Some(job) => {
                    let done = side.work(|| job.run_with(Some(&mut other)));
                    TALK.with(|t| t.done.push_back(done));
                    side.ring();
                }
                None => side.rest(),
            }
        }
    });
    // L'ultimo giro controlla: l'impronta FNV-1a dei quadri nel formato del PPA dev'essere quella calcolata sul PC, dove è
    // provata contro ffmpeg (`tests/ffmpeg.rs`, `impronta_di_cinema`). I suoi tempi contano anche l'impronta.
    for (round, (check, two)) in [(false, false), (false, true), (true, true)].into_iter().enumerate() {
        let mut print = 0xcbf29ce484222325u64;
        let mut d = Decoder::new();
        d.parallel = two;
        // Con due core la staffetta: anche le immagini di riferimento sono lavori, presi in ordine dai due.
        (d.relay, d.slim) = (two, two);
        // I quadri escono anche nel formato del PPA: li copia il filtro dei bordi, a righe ancora in cache.
        d.packed = true;
        d.mover = mover.take();
        // Le immagini date al secondo core e non ancora tornate; quelle fatte qui e là; il tempo passato ad aspettarlo.
        let (mut out, mut here, mut there, mut wait) = (0usize, 0u32, 0u32, 0u64);
        let (mut frames, mut decode, mut worst, mut draw) = (0u32, 0u64, 0u64, 0u64);
        // Il quadro nel formato del PPA, e se ce n'è uno dato al PPA e non ancora mandato a schermo. Tempi: riordino,
        // chiamata, attesa del PPA e del pannello.
        let mut shown: Option<Arc<Frame>> = None;
        let (mut pack, mut call, mut show) = (0u64, 0u64, 0u64);
        let t0 = now();
        for (n, &s) in starts.iter().enumerate() {
            let end = starts.get(n + 1).map_or(CLIP.len(), |&e| e - 3 - (CLIP[e - 4] == 0) as usize);
            let t = now();
            if let Err(e) = d.nal(&CLIP[s..end]) {
                log!("cinema: NAL {n}: {e:?}");
            }
            let spent = now() - t;
            decode += spent;
            worst = worst.max(spent);
            if n + 1 == starts.len() {
                d.flush();
            }
            // Le immagini non di riferimento in coda al secondo core; se la coda è lunga, l'ultima la si fa qui.
            let t = now();
            while let Some(job) = d.job() {
                TALK.with(|talk| talk.todo.push_back(job));
                out += 1;
                aside::ring();
            }
            loop {
                for done in TALK.with(|talk| core::mem::take(&mut talk.done)) {
                    d.done(done);
                    out -= 1;
                    there += 1;
                }
                let last = n + 1 == starts.len();
                if out <= QUEUE && !(last && out > 0) {
                    break;
                }
                if let Some(job) = TALK.with(|talk| talk.todo.pop_front()) {
                    let done = job.run_with(d.mover.as_mut());
                    d.done(done);
                    out -= 1;
                    here += 1;
                } else {
                    let w = now();
                    core::hint::spin_loop();
                    wait += now() - w;
                }
            }
            decode += now() - t;
            while let Some(frame) = d.take() {
                frames += 1;
                let crop = d.crop.map(|c| c as usize);
                if check && let Some(k) = &frame.packed {
                    k.bytes().iter().for_each(|&v| print = (print ^ v as u64).wrapping_mul(0x100000001b3));
                }
                let t = now();
                // Il quadro di prima va a schermo adesso: il PPA ha lavorato mentre si decodificava questo. Poi la sua
                // memoria torna al decodificatore.
                if let Some(old) = shown.take() {
                    app.screen.show();
                    d.recycle(old);
                }
                let t1 = now();
                show += t1 - t;
                if frames <= 3 {
                    app.screen.draw(&Black, 0..bands);
                }
                let t2 = now();
                pack += t2 - t1;
                let Some(packed) = &frame.packed else { continue };
                let (w, h) = (packed.width - crop[0] - crop[1], packed.height - crop[2] - crop[3]);
                let scale = video::fit(w as u32, h as u32, (sw as u32, sh as u32));
                let (ow, oh) = (video::scaled(w as u32, scale), video::scaled(h as u32, scale));
                let at = [((sw as u32 - ow) / 2 & !1) as u16, ((sh as u32 - oh) / 2 & !1) as u16];
                let colors = if d.bt709 { video::BT709 } else { 0 } | if d.full_range { video::FULL } else { 0 };
                let rect = [crop[0] as u16, crop[2] as u16, w as u16, h as u16];
                if let Err(e) = video::show(packed.bytes(), (packed.width, packed.height), rect, at, [scale as u16; 2], colors) {
                    log!("cinema: video {e:?}");
                }
                shown = Some(frame);
                call += now() - t2;
                draw += now() - t;
            }
        }
        if let Some(old) = shown.take() {
            let t = now();
            app.screen.show();
            show += now() - t;
            draw += now() - t;
            d.recycle(old);
        }
        let all = now() - t0;
        mover = d.mover.take();
        let per = |x: u64| x / frames.max(1) as u64;
        if check {
            log!("cinema: impronta {print:#x}, {}", if print == 0x43b611443dde359f { "uguale a ffmpeg" } else { "DIVERSA da ffmpeg" });
        }
        log!("cinema: col PPA, a quadro: sfondo {} us, chiamata {} us, attesa dello schermo {} us", per(pack), per(call), per(show));
        log!(
            "cinema: giro {round}, due core {two} ({here} qui, {there} là, attesa {wait} us): {frames} quadri, decodifica {} us a quadro (il NAL più lento {} us), disegno {} us, in tutto {} ms ({} quadri al secondo)",
            decode / frames.max(1) as u64,
            worst,
            draw / frames.max(1) as u64,
            all / 1000,
            frames as u64 * 1_000_000 / all.max(1)
        );
    }
}

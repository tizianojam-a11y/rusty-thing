//! Misura il decodificatore H.264 sulla scheda: decodifica la clip nostra a 360p (`rusty-h264`,
//! `tests/data/prova-360.264`, fatta con ffmpeg come i video di YouTube: profilo Main, CABAC, quadri B, pesi) e ne mostra
//! i quadri al centro dello schermo. Nel log i tempi: prima tutto, poi senza una fase alla volta (`profile::SKIP`: senza
//! filtro, senza moto, senza residuo, solo la lettura del flusso), così la differenza dice quanto costa. L'ultimo giro
//! usa i due core: le immagini non di riferimento (`Decoder::parallel`) le decodifica il secondo.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::{collections::VecDeque, sync::Arc, vec::Vec};
use rusty_h264::{Decoder, Done, Frame, Job};
use rusty_sdk::{
    App, Picture,
    aside::{self, Shared},
    log, now,
};

rusty_sdk::app!(main);

const CLIP: &[u8] = include_bytes!("../../../../../crates/rusty-h264/tests/data/prova-360.264");

/// Un quadro YUV 4:2:0 al centro di uno schermo nero, convertito in RGB565 riga per riga (BT.601, gamma ridotta).
struct Show {
    frame: Arc<Frame>,
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
}

/// Ciò che i due core si passano: le immagini da decodificare e quelle decodificate.
struct Talk {
    todo: VecDeque<Job>,
    done: VecDeque<Done>,
}

static TALK: Shared<Talk> = Shared::new(Talk { todo: VecDeque::new(), done: VecDeque::new() });

/// Quante immagini al più si danno al secondo core prima di farne qui: ognuna tiene circa 600 KB.
const QUEUE: usize = 4;

impl Picture for Show {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        let [py, pu, pv] = &self.frame.planes;
        for (k, row) in rows.chunks_exact_mut(width).enumerate() {
            let yy = y + k;
            if yy < self.y0 || yy >= self.y0 + self.h {
                row.fill(0);
                continue;
            }
            let (sy, cy) = (yy - self.y0, (yy - self.y0) / 2);
            row[..self.x0].fill(0);
            row[self.x0 + self.w..].fill(0);
            let (l, u, v) = (&py.data[sy * py.width..], &pu.data[cy * pu.width..], &pv.data[cy * pv.width..]);
            // Due pixel per coppia di campioni croma: i termini del colore si calcolano una volta.
            for (x, px) in row[self.x0..self.x0 + self.w].chunks_exact_mut(2).enumerate() {
                let (d, e) = (u[x] as i32 - 128, v[x] as i32 - 128);
                let (rv, guv, bu) = (409 * e + 128, 128 - 100 * d - 208 * e, 516 * d + 128);
                for (k, px) in px.iter_mut().enumerate() {
                    let c = 298 * (l[2 * x + k] as i32 - 16);
                    let r = ((c + rv) >> 8).clamp(0, 255) as u16;
                    let g = ((c + guv) >> 8).clamp(0, 255) as u16;
                    let b = ((c + bu) >> 8).clamp(0, 255) as u16;
                    *px = (r >> 3) << 11 | (g >> 2) << 5 | b >> 3;
                }
            }
        }
    }
}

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
    let starts: Vec<usize> = (0..CLIP.len() - 3).filter(|&k| CLIP[k..k + 3] == [0, 0, 1]).map(|k| k + 3).collect();
    let (sw, sh) = app.screen.size();
    let bands = app.screen.bands();
    aside::start(|side| {
        loop {
            match TALK.with(|t| t.todo.pop_front()) {
                Some(job) => {
                    let done = side.work(|| job.run());
                    TALK.with(|t| t.done.push_back(done));
                    side.ring();
                }
                None => side.rest(),
            }
        }
    });
    for (round, (skip, two)) in [(0, false)].into_iter().enumerate() {
        rusty_h264::profile::SKIP.store(skip, core::sync::atomic::Ordering::Relaxed);
        let mut d = Decoder::new();
        d.parallel = two;
        // Le immagini date al secondo core e non ancora tornate; quelle fatte qui e là; il tempo passato ad aspettarlo.
        let (mut out, mut here, mut there, mut wait) = (0usize, 0u32, 0u32, 0u64);
        let (mut frames, mut decode, mut worst, mut draw) = (0u32, 0u64, 0u64, 0u64);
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
                if let Some(job) = TALK.with(|talk| if last { None } else { talk.todo.pop_back() }) {
                    d.done(job.run());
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
                let (w, h) = (frame.planes[0].width - d.crop[0] as usize - d.crop[1] as usize, frame.planes[0].height - d.crop[2] as usize - d.crop[3] as usize);
                let t = now();
                let show = Show { frame, x0: (sw - w) / 2, y0: (sh - h) / 2, w, h };
                app.screen.draw(&show, 0..bands);
                app.screen.show();
                draw += now() - t;
                d.recycle(show.frame);
            }
        }
        let all = now() - t0;
        log!(
            "cinema: giro {round}, senza {skip}, due core {two} ({here} qui, {there} là, attesa {wait} us): {frames} quadri, decodifica {} us a quadro (il NAL più lento {} us), disegno {} us, in tutto {} ms ({} quadri al secondo)",
            decode / frames.max(1) as u64,
            worst,
            draw / frames.max(1) as u64,
            all / 1000,
            frames as u64 * 1_000_000 / all.max(1)
        );
    }
}

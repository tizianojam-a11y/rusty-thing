//! I documenti di testo sulla scheda: aprirne uno lungo, mostrarne uno schermo, scriverci una lettera, salvarlo; e quanta
//! pila serve.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::format;
use rusty_sdk::{App, log, now, wait_until};
use rusty_type::Type;
use rusty_word::{Change, Doc, Kind, Spot};
use word::lay::Lay;

rusty_sdk::app!(main);

/// Quanti byte di pila si segnano per vedere fin dove si arriva.
const MARKED: usize = 56 * 1024;

#[inline(never)]
fn mark() -> usize {
    let mut room = [0xA5u8; MARKED];
    core::hint::black_box(&mut room).as_ptr() as usize
}

fn used(low: usize) -> usize {
    // SAFETY: i byte da `low` in su sono pila di questo filo, segnata da `mark` e mappata; si leggono soltanto.
    let free = (0..MARKED).take_while(|i| unsafe { ((low + i) as *const u8).read_volatile() } == 0xA5).count();
    MARKED - free
}

fn main(_: App) {
    let low = mark();
    let t = now();
    let mut doc = Doc::new();
    log!("words: vuoto in {} us", now() - t);
    let mut s = Spot::default();
    let t = now();
    for n in 0..3000 {
        if n % 20 == 0 {
            doc.change((s, s), Change::Kind(Kind::Head1));
        }
        let e = doc.write(s, &format!("{n}. Si parte presto, quando il sole è ancora dietro alle colline e la strada è tutta per noi; il mare si vede dopo l'ultima curva."), None);
        if n % 5 == 0 {
            doc.change((Spot::new(s.para, 4), Spot::new(s.para, 20)), Change::Bold(true));
        }
        s = doc.enter(e);
        if n % 100 == 0 {
            wait_until(now() + 2_000);
        }
    }
    log!("words: 3000 paragrafi scritti in {} us", now() - t);
    let t = now();
    let bytes = doc.save();
    log!("words: salvato, {} KB in {} us, pila {}", bytes.len() / 1024, now() - t, used(low));
    drop(doc);
    wait_until(now() + 50_000);
    let t = now();
    let Ok(mut doc) = Doc::open(bytes) else { return log!("words: non si riapre") };
    log!("words: aperto in {} us, pila {}", now() - t, used(low));
    wait_until(now() + 50_000);
    let (mut lay, mut letters) = (Lay::new(824), Type::new());
    let t = now();
    lay.reset(&doc);
    log!("words: altezze stimate in {} us", now() - t);
    for round in 0..3 {
        let t = now();
        lay.show(&doc, &mut letters, 20_000 * round, 600);
        log!("words: uno schermo nuovo, giro {round}, in {} us, pila {}", now() - t, used(low));
    }
    let (mut most, mut sum) = (0, 0);
    let mut at = Spot::new(doc.paras.len() / 3, 30);
    let y = lay.top(lay.block_of(at.para));
    lay.show(&doc, &mut letters, y, 600);
    for _ in 0..50 {
        let t = now();
        at = doc.write(at, "a", None);
        for x in doc.news() {
            lay.splice(&doc, x.at, x.old, x.new);
        }
        lay.show(&doc, &mut letters, y, 600);
        let us = now() - t;
        (most, sum) = (most.max(us), sum + us);
        wait_until(now() + 2_000);
    }
    log!("words: una lettera in {} us, al più {most}", sum / 50);
    let t = now();
    let to = doc.enter(at);
    doc.news().into_iter().for_each(|x| _ = lay.splice(&doc, x.at, x.old, x.new));
    lay.show(&doc, &mut letters, y, 600);
    log!("words: un a capo in {} us, paragrafo {}", now() - t, to.para);
    let t = now();
    let n = doc.save().len();
    log!("words: salvato di nuovo, {} KB in {} us, pila {}", n / 1024, now() - t, used(low));
}

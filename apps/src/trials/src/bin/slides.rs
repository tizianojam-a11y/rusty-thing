//! Le presentazioni sulla scheda: farne una di venti diapositive, salvarla, riaprirla, dipingerne una, scriverci una
//! lettera, spostare un riquadro; e quanta pila serve.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::{format, sync::Arc, vec::Vec};
use prez::easel::{self, Back, Gallery, Sheet};
use rusty_sdk::{App, log, now, wait_until};
use rusty_show::{
    blank::blank,
    deck::{Deck, Figure},
    scene::Choice,
    stage::Frame,
};
use rusty_type::faces::Faces;

rusty_sdk::app!(main);

/// Quanti byte di pila si segnano per vedere fin dove si arriva.
const MARKED: usize = 48 * 1024;
const PHOTO: &[u8] = include_bytes!("../../data/jpeg/quarter.jpg");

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

fn at(x: f32, y: f32, w: f32, h: f32) -> Frame {
    Frame { off: [x, y], size: [w, h], ..Frame::default() }
}

fn write(d: &mut Deck, faces: &Faces, i: usize, node: usize, text: &str) {
    let s = d.scene(faces, i, true);
    let Some(at) = s.spots(node).next().map(|s| s.at) else { return };
    let Some(mut b) = d.body(i, node, at) else { return };
    b.insert(b.len(), text);
    d.set_body(i, node, at, &b);
    d.fit(faces, i, node, at);
}

fn main(_: App) {
    let low = mark();
    easel::start();
    let faces = Arc::new(Faces::new());
    let t = now();
    let Ok(mut d) = Deck::open(blank(false)) else { return log!("slides: la vuota non si apre") };
    log!("slides: vuota in {} us", now() - t);
    let t = now();
    d.begin(0);
    write(&mut d, &faces, 0, 0, "Il giardino dietro casa");
    write(&mut d, &faces, 0, 1, "Che cosa piantare, e quando");
    for n in 1..20 {
        d.insert(n, if n % 3 == 2 { 4 } else { 1 });
        write(&mut d, &faces, n, 0, &format!("Parte {n}"));
        if n % 3 == 2 {
            for (k, color) in (1..=6).enumerate() {
                let f = at(60.0 + 290.0 * (k % 3) as f32, 150.0 + 180.0 * (k / 3) as f32, 260.0, 150.0);
                let node = d.add(n, Figure::Round, f);
                d.set_fill(n, node, Some(&format!("<a:schemeClr val=\"accent{color}\"/>")));
                write(&mut d, &faces, n, node, "Riquadro");
            }
        } else {
            write(&mut d, &faces, n, 1, "Ulivo e alloro vicino al muro\nRosmarino, salvia, timo\nUna siepe bassa verso la strada, che non copra il sole\nIl prato dietro, con un albero da frutto\nAcqua la sera, d’estate");
        }
    }
    d.add_photo(3, PHOTO.to_vec(), "jpeg", at(500.0, 150.0, 400.0, 300.0));
    log!("slides: 20 diapositive scritte in {} us, pila {}", now() - t, used(low));
    wait_until(now() + 50_000);
    let t = now();
    let bytes = d.save();
    log!("slides: salvata, {} KB in {} us, pila {}", bytes.len() / 1024, now() - t, used(low));
    drop(d);
    wait_until(now() + 50_000);
    let t = now();
    let Ok(mut d) = Deck::open(bytes) else { return log!("slides: non si riapre") };
    log!("slides: aperta in {} us, pila {}", now() - t, used(low));
    let (mut gallery, size) = (Gallery::default(), d.size);
    let choice = Choice { hints: true, without: None };
    for (what, i) in [("copertina", 0), ("testo", 1), ("riquadri", 2), ("foto", 3)] {
        wait_until(now() + 30_000);
        let t = now();
        let scene = Arc::new(d.scene(&faces, i, true));
        let made = now() - t;
        for (name, room) in [("grande", (824, 500)), ("a tutto schermo", (1024, 600)), ("miniatura", (152, 200))] {
            let mut sheet = Sheet::new(size, room);
            let needs = scene.photos(sheet.scale);
            let t = now();
            while !gallery.want(&needs, |n| d.photo(n)) {
                wait_until(now() + 500);
                gallery.tick();
            }
            let photos = now() - t;
            let t = now();
            sheet.draw(&scene, &faces, gallery.prints(&needs), choice);
            log!("slides: {what}, {name}: scena {made} us, immagini {photos} us, dipinta in {} us, pila {}", now() - t, used(low));
            wait_until(now() + 10_000);
        }
    }
    // Una lettera alla volta, come da tastiera.
    let mut sheet = Sheet::new(size, (824, 500));
    for (what, i, node) in [("titolo", 0, 0), ("testo", 1, 1), ("riquadro", 2, 1)] {
        let mut scene = Arc::new(d.scene(&faces, i, true));
        sheet.spoil(None);
        sheet.draw(&scene, &faces, gallery.prints(&[]), choice);
        let (mut most, mut sum, mut laid) = (0, 0, 0);
        for c in "una prova di scrittura".chars() {
            let t = now();
            d.begin(7);
            write(&mut d, &faces, i, node, c.encode_utf8(&mut [0; 4]));
            let before = scene.bounds(node);
            scene = Arc::new(d.scene(&faces, i, true));
            laid += now() - t;
            for part in [before, scene.bounds(node)].into_iter().flatten() {
                sheet.spoil(Some(part));
            }
            sheet.draw(&scene, &faces, gallery.prints(&[]), choice);
            let us = now() - t;
            (most, sum) = (most.max(us), sum + us);
            wait_until(now() + 5_000);
        }
        log!("slides: una lettera nel {what} in {} us, al più {most}; di cui testo {}, pila {}", sum / 22, laid / 22, used(low));
    }
    // Un riquadro che cambia grandezza sotto al dito: la scena da capo, ogni volta.
    d.begin(0);
    let t = now();
    for n in 0..20 {
        d.set_frame(2, 1, at(60.0, 150.0, 260.0 + n as f32, 150.0));
        core::hint::black_box(d.scene(&faces, 2, true));
    }
    log!("slides: un riquadro tirato, {} us ogni volta", (now() - t) / 20);
    // Il secondo filo, da solo.
    let (mut back, scene) = (Back::default(), Arc::new(d.scene(&faces, 2, false)));
    let t = now();
    back.start(Sheet::new(size, (1024, 600)), &scene, &faces, gallery.prints(&[]), Choice { hints: false, without: None });
    while back.tick().is_none() {
        wait_until(now() + 500);
    }
    log!("slides: la prossima, dal secondo filo, in {} us", now() - t);
    let t = now();
    let undone = core::iter::from_fn(|| d.undo()).count();
    log!("slides: {undone} passi annullati in {} us", now() - t);
    let data: Vec<u8> = d.save();
    log!("slides: fine, {} KB, pila {}", data.len() / 1024, used(low));
}

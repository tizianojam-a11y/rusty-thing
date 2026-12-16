//! Rusty-Pr3z: si apre una presentazione, si scrive, si sposta, si aggiunge, si mostra a tutto schermo, si salva.

mod robot;

use robot::{Robot, put, ready};
use rusty_sdk::{
    App,
    files::{self, Error},
    pc::Reader,
};
use rusty_show::{
    blank::blank,
    body::{Change, Shape},
    deck::{Deck, Figure, Sort},
    stage::Frame,
};
use rusty_type::faces::Faces;
use std::sync::OnceLock;

const PLAN: &str = "1/Documenti/Il giardino.pptx";

fn photo() -> Vec<u8> {
    let (w, h) = (800u16, 600u16);
    let dot = |x: u16, y: u16| if y < 320 { [60 + (y / 4) as u8, 130 + (y / 4) as u8, 220] } else { [60 + (x / 16) as u8, 150 - (y / 8) as u8, 60] };
    let rgb: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |x| dot(x, y))).collect();
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 85).encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

fn at(x: f32, y: f32, w: f32, h: f32) -> Frame {
    Frame { off: [x, y], size: [w, h], ..Frame::default() }
}

fn plan() -> Vec<u8> {
    let faces = Faces::new();
    let mut d = Deck::open(blank(false)).unwrap();
    let write = |d: &mut Deck, i: usize, node: usize, text: &str| {
        let s = d.scene(&faces, i, true);
        let at = s.spots(node).next().unwrap().at;
        let mut b = d.body(i, node, at).unwrap();
        b.insert(0, text);
        if text.contains('\n') {
            b.reshape(13..14, Shape::Level(1));
            b.restyle(0..6, Change::Bold(true));
        }
        d.set_body(i, node, at, &b);
        d.fit(&faces, i, node, at);
    };
    write(&mut d, 0, 0, "Il giardino dietro casa");
    write(&mut d, 0, 1, "Che cosa piantare, e quando");
    let next = d.next_layout(0);
    d.insert(1, next);
    write(&mut d, 1, 0, "Prima le piante che durano");
    write(&mut d, 1, 1, "Ulivo e alloro\nvicino al muro, dove c’è più sole\nRosmarino, salvia, timo\nUna siepe bassa verso la strada");
    let body = d.frame(&faces, 1, 1).unwrap();
    d.set_frame(1, 1, Frame { size: [480.0, body.size[1]], ..body });
    d.add_photo(1, photo(), "jpeg", at(560.0, 140.0, 352.0, 264.0));
    d.insert(2, 4);
    write(&mut d, 2, 0, "Come si fa");
    for (n, (x, color)) in [(80.0, "accent1"), (370.0, "accent2"), (660.0, "accent3")].into_iter().enumerate() {
        let k = d.add(2, Figure::Round, at(x, 200.0, 220.0, 130.0));
        d.set_fill(2, k, Some(&format!("<a:schemeClr val=\"{color}\"/>")));
        write(&mut d, 2, k, ["Scavare", "Piantare", "Innaffiare"][n]);
    }
    d.add(2, Figure::Arrow, at(308.0, 245.0, 54.0, 40.0));
    d.add(2, Figure::Arrow, at(598.0, 245.0, 54.0, 40.0));
    d.save()
}

static LEFT: OnceLock<Vec<u8>> = OnceLock::new();

async fn fill() -> Result<(), Error> {
    files::make_folder("1/Documenti").await?;
    files::make_folder("1/Foto").await?;
    put("1/Foto/prato.jpg", &photo()).await?;
    put(PLAN, &plan()).await
}

fn main(app: App) {
    files::wait(fill()).unwrap();
    ready();
    ::prez::main(app);
    // Com'è rimasto il file, letto dalla scheda.
    let left = files::wait(async {
        let f = files::open(PLAN).await?;
        let (mut all, mut room) = (Vec::new(), files::Buffer::new(files::Buffer::MOST));
        while (all.len() as u64) < f.size {
            let n;
            (room, n) = f.read(all.len() as u64, room).await?;
            all.extend_from_slice(&room[..n]);
        }
        Ok::<_, Error>(all)
    });
    LEFT.set(left.unwrap()).unwrap();
}

#[test]
fn a_presentation_is_changed_shown_and_saved() {
    let (r, app) = Robot::open(Reader::blank(64), main, PLAN);
    // Le miniature arrivano una alla volta.
    std::thread::sleep(std::time::Duration::from_secs(4));
    r.save("prez");
    r.assert_idle("una presentazione ferma");
    // Il titolo: un tocco lo sceglie, due ci scrivono dentro.
    r.tap(500, 300);
    r.save("prez-picked");
    r.tap(900, 330);
    r.save("prez-keys");
    r.write(" e davanti");
    r.save("prez-typed");
    r.assert_idle("il cursore fermo");
    r.hold(300, 120);
    r.save("prez-word");
    // Il pannello, e un colore.
    r.tap(48, 124);
    r.save("prez-panel");
    r.tap(10 + 84 * 6 + 39, 240 + 12 + 84 + 36);
    r.save("prez-color");
    r.tap(48, 48);
    r.save("prez-back");
    // La terza diapositiva: si sposta un riquadro, e si allarga una freccia.
    r.tap(90, 88 + 2 * 117 + 40);
    r.save("prez-third");
    r.tap(350, 340);
    r.save("prez-shape");
    r.drag(300, 340, 440);
    r.save("prez-moved");
    r.tap(824, 48);
    r.save("prez-undone");
    r.tap(900, 48);
    r.tap(48 + 280, 48);
    r.save("prez-shape-keys");
    r.tap(48, 48);
    // Una diapositiva nuova.
    r.tap(128, 48);
    r.save("prez-choose");
    r.tap(550, 200);
    r.save("prez-new");
    // Una foto dalla scheda.
    r.tap(280 + 76 * 5 + 36, 48);
    r.save("prez-pick");
    r.tap(400, 200);
    r.tap(400, 136);
    r.save("prez-photo");
    // Il menù di una miniatura.
    r.tap(90, 88 + 2 * 117 + 40);
    r.tap(90, 88 + 2 * 117 + 40);
    r.save("prez-menu");
    r.tap(90, 130);
    // A tutto schermo.
    r.tap(220, 48);
    r.save("prez-show");
    for n in 1..=4 {
        r.tap(900, 300);
        r.save(&format!("prez-show-{n}"));
    }
    r.tap(900, 300);
    r.save("prez-after");
    r.tap(48, 48);
    r.save("prez-ask");
    r.tap(387, 358);
    assert_eq!(app.join().unwrap(), 0);
    let d = Deck::open(LEFT.get().unwrap().clone()).unwrap();
    assert_eq!(d.len(), 4);
    let title = &d.slide(0).unwrap().nodes[0];
    assert!(title.contains("dietro casa e davanti"), "{title}");
    // Il riquadro è sceso di cento punti dello schermo, e basta. Del dito finto può perdersi l'inizio della corsa.
    let moved = d.frame(&Faces::new(), 2, 1).unwrap();
    assert!((moved.off[0] - 80.0).abs() < 8.0 && (290.0..320.0).contains(&moved.off[1]), "{moved:?}");
    assert!((moved.size[0] - 220.0).abs() < 1.0 && (moved.size[1] - 130.0).abs() < 1.0, "{moved:?}");
    assert!((0..d.slide(3).unwrap().nodes.len()).any(|n| d.sort(3, n) == Sort::Photo));
}

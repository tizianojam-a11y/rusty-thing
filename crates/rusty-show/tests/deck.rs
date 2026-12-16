//! Una presentazione intera: si apre, si cambia, si salva, e si ritrova.

use rusty_pen::Area;
use rusty_show::{
    blank::blank,
    body::{Change, Shape},
    deck::{Deck, Figure},
    scene::{Choice, NoPhotos, Scene, Tools, View, What},
    stage::Frame,
};
use rusty_type::faces::Faces;
use rusty_zip::{Archive, parts::links};

fn at(x: f32, y: f32, w: f32, h: f32) -> Frame {
    Frame { off: [x, y], size: [w, h], ..Frame::default() }
}

/// Scrive nel testo `n` di una diapositiva.
fn write(d: &mut Deck, faces: &Faces, i: usize, node: usize, text: &str) {
    let s = d.scene(faces, i, true);
    let spot = s.spots(node).next().expect("ci si scrive").clone();
    let mut b = d.body(i, node, spot.at).unwrap();
    let end = b.len();
    b.insert(end, text);
    d.begin(0);
    d.set_body(i, node, spot.at, &b);
}

fn letters(s: &Scene) -> usize {
    s.marks.iter().map(|m| if let What::Text(f) = &m.what { if m.hint { 0 } else { f.letters.len() } } else { 0 }).sum()
}

/// Ogni collegamento porta a una parte che c'è, e ogni parte è dichiarata una volta sola.
fn sound(data: &[u8]) {
    let a = Archive::open(data.to_vec()).unwrap();
    let names: Vec<String> = a.names().map(|n| n.to_owned()).collect();
    for n in names.iter().filter(|n| !n.ends_with(".rels")).map(String::as_str).chain([""]) {
        for l in links(&a, n).iter().filter(|l| !l.outside) {
            assert!(a.has(&l.target), "{n} -> {}", l.target);
        }
    }
    let types = a.text("[Content_Types].xml", 1 << 20).unwrap().unwrap();
    for part in types.split("PartName=\"/").skip(1).map(|p| p.split('"').next().unwrap()) {
        assert!(a.has(part), "{part}");
        assert_eq!(types.matches(&format!("PartName=\"/{part}\"")).count(), 1, "{part}");
    }
}

#[test]
fn a_new_one_is_written_and_read_again() {
    let faces = Faces::new();
    for dark in [false, true] {
        let mut d = Deck::open(blank(dark)).unwrap();
        assert_eq!((d.len(), d.size, d.layouts(0).count(), d.template()), (1, [960.0, 540.0], 6, false));
        // Da vuota si vede solo dove si scrive.
        let s = d.scene(&faces, 0, true);
        assert!(letters(&s) == 0 && s.marks.iter().filter(|m| m.hint).count() == 4 && s.things.len() == 2);
        assert_eq!(d.scene(&faces, 0, false).marks.len(), 0);
        write(&mut d, &faces, 0, 0, "Il mio progetto");
        assert_eq!(letters(&d.scene(&faces, 0, false)), 13);
        // Una seconda, con titolo e testo, e un elenco.
        let layout = d.next_layout(0);
        d.insert(1, layout);
        write(&mut d, &faces, 1, 0, "Perché");
        write(&mut d, &faces, 1, 1, "Primo\nSecondo");
        let s = d.scene(&faces, 1, true);
        let (f, _) = s.text(s.spots(1).next().unwrap());
        assert_eq!(f.letters.len(), 5 + 7 + 2, "due pallini");
        let figure = d.add(1, Figure::Ellipse, at(100.0, 200.0, 200.0, 120.0));
        d.set_fill(1, figure, Some("<a:schemeClr val=\"accent3\"/>"));
        d.set_line(1, figure, Some("<a:schemeClr val=\"tx1\"/>"));
        d.add(1, Figure::Line, at(50.0, 50.0, 100.0, 0.0));
        let photo = d.add_photo(1, vec![0xFF, 0xD8, 1, 2, 3], "jpeg", at(500.0, 200.0, 160.0, 90.0));
        assert_eq!(d.scene(&faces, 1, true).photos(1.0), [(0, 160, 90)]);

        let saved = d.save();
        sound(&saved);
        let mut e = Deck::open(saved).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(letters(&e.scene(&faces, 1, false)), letters(&d.scene(&faces, 1, false)));
        assert_eq!(e.frame(&faces, 1, figure), Some(at(100.0, 200.0, 200.0, 120.0)));
        e.scene(&faces, 1, false);
        assert_eq!((e.photo(0), photo), (Some(vec![0xFF, 0xD8, 1, 2, 3]), 4));
    }
}

#[test]
fn slides_come_and_go() {
    let faces = Faces::new();
    let mut d = Deck::open(blank(false)).unwrap();
    write(&mut d, &faces, 0, 0, "Uno");
    d.duplicate(0);
    d.duplicate(1);
    write(&mut d, &faces, 2, 0, " e tre");
    d.shift(2, 0);
    let title = |d: &Deck, i: usize| d.body(i, 0, d.slide(i).unwrap().nodes[0].find("<p:txBody").unwrap()).unwrap().text();
    assert_eq!([title(&d, 0), title(&d, 1), title(&d, 2)], ["Uno e tre", "Uno", "Uno"]);
    sound(&d.save());
    // Si tolgono le prime due, fra cui quella che era nel file.
    d.delete(0);
    d.delete(0);
    let saved = d.save();
    sound(&saved);
    let e = Deck::open(saved).unwrap();
    assert_eq!((e.len(), title(&e, 0)), (1, "Uno".to_owned()));
    // Indietro fino all'inizio, e di nuovo avanti.
    let mut steps = 0;
    while d.undo().is_some() {
        steps += 1;
    }
    assert_eq!((steps, d.len(), title(&d, 0).as_str()), (7, 1, ""));
    while d.redo().is_some() {}
    assert_eq!((d.len(), title(&d, 0).as_str()), (1, "Uno"));
    d.delete(0);
    sound(&d.save());
    assert_eq!(Deck::open(d.save()).unwrap().len(), 0);
}

#[test]
fn text_changes_its_look_and_fits() {
    let faces = Faces::new();
    let mut d = Deck::open(blank(false)).unwrap();
    d.insert(1, 1);
    let long = "Una riga che si ripete tante volte per riempire tutto il posto\n".repeat(20);
    write(&mut d, &faces, 1, 1, &long);
    let spot = d.scene(&faces, 1, true).spots(1).next().unwrap().clone();
    d.fit(&faces, 1, 1, spot.at);
    assert!(d.slide(1).unwrap().nodes[1].contains("fontScale="), "{}", d.slide(1).unwrap().nodes[1]);
    let s = d.scene(&faces, 1, true);
    let spot = s.spots(1).next().unwrap();
    let (f, _) = s.text(spot);
    assert!(f.height <= 368.0, "{}", f.height);
    let mut b = d.body(1, 1, spot.at).unwrap();
    b.restyle(0..8, Change::Bold(true));
    b.reshape(0..1, Shape::Number);
    d.set_body(1, 1, spot.at, &b);
    let raw = &d.slide(1).unwrap().nodes[1];
    assert!(raw.contains("b=\"1\"") && raw.contains("buAutoNum"));
    sound(&d.save());
}

#[test]
fn it_paints_in_bands_like_in_one_go() {
    let faces = Faces::new();
    let mut d = Deck::open(blank(true)).unwrap();
    write(&mut d, &faces, 0, 0, "Prova àèìòù");
    d.add(0, Figure::Arrow, at(60.0, 60.0, 200.0, 100.0));
    let s = d.scene(&faces, 0, true);
    let view = View { scale: 0.5, left: 0.0, top: 0.0 };
    let draw = |rows: usize| {
        let mut px = vec![0u16; 480 * 270];
        for (i, band) in px.chunks_mut(480 * rows).enumerate() {
            let y = (i * rows) as i32;
            s.paint(view, Area::new(0, y, 480, y + (band.len() / 480) as i32), band, &mut Tools::default(), &faces, &NoPhotos, Choice { hints: true, without: None });
        }
        px
    };
    let all = draw(270);
    assert!(all == draw(16) && all == draw(1));
    assert_eq!(s.hit([100.0, 110.0], 4.0), Some(2));
}

//! Apre una presentazione, la cambia in tutti i modi, e la salva: `remix <file | chiara | scura> <nuovo file> [foto]`.
use rusty_show::{
    blank::blank,
    body::{Change, Shape},
    deck::{Deck, Figure},
    stage::Frame,
};
use rusty_type::faces::Faces;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let data = match a[1].as_str() {
        "chiara" => blank(false),
        "scura" => blank(true),
        f => std::fs::read(f).unwrap(),
    };
    let faces = Faces::new();
    let mut d = Deck::open(data).unwrap();
    let at = |x: f32, y: f32, w: f32, h: f32| Frame { off: [x, y], size: [w, h], ..Frame::default() };
    let next = d.next_layout(0);
    d.insert(1, next);
    for (i, text) in [(0, "Scritta da Rusty-Pr3z"), (1, "Un titolo nuovo")] {
        let s = d.scene(&faces, i, true);
        if let Some(p) = s.spots.first().cloned() {
            let mut b = d.body(i, p.node, p.at).unwrap();
            let n = b.len();
            b.erase(0..n);
            b.insert(0, text);
            b.restyle(0..7, Change::Italic(true));
            d.set_body(i, p.node, p.at, &b);
            d.fit(&faces, i, p.node, p.at);
        }
    }
    let s = d.scene(&faces, 1, true);
    if let Some(p) = s.spots.get(1).cloned() {
        let mut b = d.body(1, p.node, p.at).unwrap();
        b.insert(0, "Primo punto\nSecondo, più lungo del primo\nTerzo & ultimo <punto>");
        b.reshape(12..13, Shape::Level(1));
        d.set_body(1, p.node, p.at, &b);
    }
    let [w, h] = d.size;
    let e = d.add(1, Figure::Ellipse, at(w * 0.6, h * 0.4, w * 0.2, h * 0.2));
    d.set_fill(1, e, Some("<a:schemeClr val=\"accent3\"/>"));
    d.set_line(1, e, Some("<a:schemeClr val=\"tx1\"/>"));
    let r = d.add(1, Figure::Round, Frame { turn: 15.0, ..at(w * 0.7, h * 0.55, w * 0.2, h * 0.15) });
    let p = d.scene(&faces, 1, true).spots(r).next().unwrap().clone();
    let mut b = d.body(1, r, p.at).unwrap();
    b.insert(0, "Girato");
    d.set_body(1, r, p.at, &b);
    d.add(1, Figure::Arrow, at(w * 0.45, h * 0.75, w * 0.15, h * 0.1));
    d.add(1, Figure::Line, Frame { flip: [false, true], ..at(w * 0.1, h * 0.8, w * 0.3, h * 0.1) });
    let t = d.add(1, Figure::Text, at(w * 0.1, h * 0.65, w * 0.3, 40.0));
    let p = d.scene(&faces, 1, true).spots(t).next().unwrap().clone();
    let mut b = d.body(1, t, p.at).unwrap();
    b.insert(0, "Una casella che cresce con quello che ci si scrive dentro");
    d.set_body(1, t, p.at, &b);
    d.fit(&faces, 1, t, p.at);
    if let Some(f) = a.get(3) {
        d.add_photo(1, std::fs::read(f).unwrap(), "jpeg", at(w * 0.75, h * 0.05, w * 0.2, h * 0.25));
    }
    d.copy(&faces, 1, e);
    // Le altre: una copiata, una tolta, una spostata.
    let n = d.len();
    if n > 3 {
        d.duplicate(n - 1);
        d.delete(2);
        d.shift(2, 3);
    }
    d.duplicate(1);
    std::fs::write(&a[2], d.save()).unwrap();
    println!("{}: {} diapositive", a[2], d.len());
}

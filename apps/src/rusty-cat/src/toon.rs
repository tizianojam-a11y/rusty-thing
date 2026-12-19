//! Il gatto e il cane, disegnati come un cartone animato: forme morbide date da funzioni di distanza, un contorno
//! d'inchiostro più spesso dal lato in ombra e appena irregolare come a mano, una tinta piatta con la sua ombra e un
//! riflesso, occhi grandi. Tutto si fa all'avvio in RGB565 con la trasparenza, e nel quadro si dipinge sopra la PPU:
//! niente pixel, ogni bordo è sfumato. Disegni nostri.
//!
//! Le coordinate dei disegni hanno l'origine fra i piedi, sul marciapiede; y cresce verso il basso come sullo schermo.

use alloc::{vec, vec::Vec};
use core::f32::consts::{PI, TAU};
use libm::atan2f;
use rusty_fx::math::{cosf, floorf, sinf, sqrtf};
use rusty_fx::{Mask, Picture};

type V = (f32, f32);

fn add(a: V, b: V) -> V {
    (a.0 + b.0, a.1 + b.1)
}

fn sub(a: V, b: V) -> V {
    (a.0 - b.0, a.1 - b.1)
}

fn mul(a: V, k: f32) -> V {
    (a.0 * k, a.1 * k)
}

fn len(a: V) -> f32 {
    sqrtf(a.0 * a.0 + a.1 * a.1)
}

fn turn(a: V, r: f32) -> V {
    if r == 0.0 {
        return a;
    }
    let (s, c) = (sinf(r), cosf(r));
    (a.0 * c - a.1 * s, a.0 * s + a.1 * c)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Quanto un punto è coperto, dalla sua distanza in punti dal bordo: sfumato su un punto.
fn cover(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}

/// Un colore con i canali da 0 a 1.
#[derive(Clone, Copy)]
struct Rgb(f32, f32, f32);

impl Rgb {
    const fn hex(c: u32) -> Self {
        Self(((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0)
    }

    fn mix(self, o: Rgb, t: f32) -> Rgb {
        Rgb(lerp(self.0, o.0, t), lerp(self.1, o.1, t), lerp(self.2, o.2, t))
    }

    fn tint(self, o: Rgb) -> Rgb {
        Rgb(self.0 * o.0, self.1 * o.1, self.2 * o.2)
    }

    fn rgb565(self) -> u16 {
        let q = |v: f32, m: f32| (v.clamp(0.0, 1.0) * m + 0.5) as u16;
        q(self.0, 31.0) << 11 | q(self.1, 63.0) << 5 | q(self.2, 31.0)
    }
}

/// L'inchiostro: quasi nero, caldo.
const INK: Rgb = Rgb::hex(0x1C1018);
/// L'ombra moltiplica la tinta: viola freddo, è notte.
const SHADOW: Rgb = Rgb::hex(0xA890C8);
/// Le zampe e le orecchie dall'altra parte, un po' più scure.
const FAR: Rgb = Rgb::hex(0xC8BCD8);
const GLEAM: Rgb = Rgb::hex(0xFFF6E0);
const WHITE: Rgb = Rgb::hex(0xFFFFFF);
const PUPIL: Rgb = Rgb::hex(0x140C14);
const MOUTH: Rgb = Rgb::hex(0x5A1426);
const TONGUE: Rgb = Rgb::hex(0xF06A84);

const FUR: Rgb = Rgb::hex(0xF58A2C);
const STRIPE: Rgb = Rgb::hex(0xC4561C);
const CREAM: Rgb = Rgb::hex(0xFFEAD0);
const PINK: Rgb = Rgb::hex(0xFF9AAE);
const NOSE: Rgb = Rgb::hex(0xE85A78);

const TAN: Rgb = Rgb::hex(0xC88E58);
const BROWN: Rgb = Rgb::hex(0x704630);
const MUZZLE: Rgb = Rgb::hex(0xF4DEB8);
const SNOUT: Rgb = Rgb::hex(0x241A1E);
const COLLAR: Rgb = Rgb::hex(0xD8323C);
const STUD: Rgb = Rgb::hex(0xE6EAF2);
const STAR: Rgb = Rgb::hex(0xFFDC3C);

/// La luce viene dall'alto a sinistra dello schermo: un punto in quella direzione.
const LIGHT: V = (-0.55, -0.835);

fn circle(q: V, c: V, r: f32) -> f32 {
    len(sub(q, c)) - r
}

/// Un angolo già in seno e coseno: nei cicli per punto non si ricalcolano.
#[derive(Clone, Copy)]
struct Rot(f32, f32);

impl Rot {
    const ZERO: Rot = Rot(0.0, 1.0);

    fn new(a: f32) -> Self {
        Self(sinf(a), cosf(a))
    }
}

/// Un'ellisse coi raggi `r`, girata di `a`: la distanza è approssimata, giusta vicino al bordo.
fn oval(q: V, c: V, r: V, a: Rot) -> f32 {
    let d = sub(q, c);
    let p = (d.0 * a.1 + d.1 * a.0, -d.0 * a.0 + d.1 * a.1);
    let k0 = len((p.0 / r.0, p.1 / r.1));
    let k1 = len((p.0 / (r.0 * r.0), p.1 / (r.1 * r.1)));
    if k1 < 1e-5 { -r.0.min(r.1) } else { k0 * (k0 - 1.0) / k1 }
}

/// Distanza dal segmento `a`-`b`, e dove cade lungo il segmento (0..1).
fn seg(q: V, a: V, b: V) -> (f32, f32) {
    let (pa, ba) = (sub(q, a), sub(b, a));
    let t = ((pa.0 * ba.0 + pa.1 * ba.1) / (ba.0 * ba.0 + ba.1 * ba.1).max(1e-6)).clamp(0.0, 1.0);
    (len(sub(pa, mul(ba, t))), t)
}

/// Un cilindro che si assottiglia da `ra` a `rb`: braccia, zampe, coda.
fn limb(q: V, a: V, b: V, ra: f32, rb: f32) -> f32 {
    let (d, t) = seg(q, a, b);
    d - lerp(ra, rb, t)
}

/// L'unione morbida: le due forme si fondono senza spigolo, su `k`.
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// Un poligono chiuso, con la distanza giusta anche dentro.
fn poly(q: V, v: &[V]) -> f32 {
    let mut d = f32::MAX;
    let mut s = 1.0;
    let mut j = v.len() - 1;
    for i in 0..v.len() {
        let (e, w) = (sub(v[j], v[i]), sub(q, v[i]));
        let t = ((w.0 * e.0 + w.1 * e.1) / (e.0 * e.0 + e.1 * e.1).max(1e-6)).clamp(0.0, 1.0);
        let b = sub(w, mul(e, t));
        d = d.min(b.0 * b.0 + b.1 * b.1);
        let c = (q.1 >= v[i].1, q.1 < v[j].1, e.0 * w.1 > e.1 * w.0);
        if (c.0 && c.1 && c.2) || (!c.0 && !c.1 && !c.2) {
            s = -s;
        }
        j = i;
    }
    s * sqrtf(d)
}

/// La curva di Bézier quadratica da `a` a `c`, in otto pezzi.
fn bez(a: V, b: V, c: V) -> [V; 9] {
    core::array::from_fn(|i| {
        let t = i as f32 / 8.0;
        let u = 1.0 - t;
        (u * u * a.0 + 2.0 * u * t * b.0 + t * t * c.0, u * u * a.1 + 2.0 * u * t * b.1 + t * t * c.1)
    })
}

/// Il ginocchio di una zampa lunga `l` dalla radice `a` al piede `b`: piegato all'indietro, verso sinistra.
fn knee(a: V, b: V, l: V) -> V {
    let d = sub(b, a);
    let n = len(d).clamp(0.01, l.0 + l.1 - 0.01);
    let along = (l.0 * l.0 - l.1 * l.1 + n * n) / (2.0 * n);
    let up = sqrtf((l.0 * l.0 - along * along).max(0.0));
    let (ux, uy) = (d.0 / len(d).max(0.01), d.1 / len(d).max(0.01));
    add(a, add(mul((ux, uy), along), mul((-uy, ux), up)))
}

/// Il tratto a mano: lo spessore varia un poco, lentamente, lungo il contorno.
fn wobble(q: V) -> f32 {
    0.86 + 0.14 * wave(q.0 * 0.37 + q.1 * 0.21) + 0.12 * wave(q.1 * 0.53 - q.0 * 0.17 + 1.7)
}

/// Un'onda come il seno, da -1 a 1 con periodo 2π, ma a parabole: costa poco.
fn wave(x: f32) -> f32 {
    let t = x * (0.5 / PI);
    let f = t - floorf(t) - 0.5;
    -16.0 * f * (0.5 - f.abs())
}

/// Come stringere, allungare e girare tutto il disegno, attorno a `pivot`; poi in scala, ed eventualmente allo specchio.
#[derive(Clone, Copy)]
struct Shape {
    sx: f32,
    sy: f32,
    sin: f32,
    cos: f32,
    pivot: V,
    scale: f32,
    flip: bool,
    /// Gli inversi, per tornare indietro senza dividere.
    inv: (f32, f32, f32),
}

impl Shape {
    fn new(sx: f32, sy: f32, angle: f32, pivot: V, scale: f32, flip: bool) -> Self {
        Self { sx, sy, sin: sinf(angle), cos: cosf(angle), pivot, scale, flip, inv: (1.0 / sx, 1.0 / sy, 1.0 / scale) }
    }

    /// Dal disegno al foglio, rispetto all'origine.
    fn to(&self, p: V) -> V {
        let d = sub(p, self.pivot);
        let (x, y) = (d.0 * self.sx, d.1 * self.sy);
        let p = mul(add((x * self.cos - y * self.sin, x * self.sin + y * self.cos), self.pivot), self.scale);
        if self.flip { (-p.0, p.1) } else { p }
    }

    /// Dal foglio al disegno.
    fn back(&self, p: V) -> V {
        let p = if self.flip { (-p.0, p.1) } else { p };
        let d = sub(mul(p, self.inv.2), self.pivot);
        let (x, y) = (d.0 * self.cos + d.1 * self.sin, -d.0 * self.sin + d.1 * self.cos);
        add((x * self.inv.0, y * self.inv.1), self.pivot)
    }

    /// Punti del foglio per unità del disegno.
    fn k(&self) -> f32 {
        self.scale * sqrtf(self.sx * self.sy)
    }
}

/// Che cosa c'è in una cella di 4 × 4 punti.
#[derive(Clone, Copy, PartialEq)]
enum Cell {
    Out,
    Deep,
    Edge,
}

/// Come si colora una forma: spessore dell'inchiostro, larghezza dell'ombra e del riflesso, in punti dello schermo.
#[derive(Clone, Copy)]
struct Look {
    ink: f32,
    shade: f32,
    light: f32,
    /// Quanto scura è l'ombra, da 0 a 1.
    dark: f32,
}

const BODY: Look = Look { ink: 2.6, shade: 6.0, light: 4.4, dark: 0.85 };
const HEAD: Look = Look { ink: 2.6, shade: 4.6, light: 4.4, dark: 0.75 };
const PART: Look = Look { ink: 2.2, shade: 4.0, light: 3.0, dark: 0.85 };
const THIN: Look = Look { ink: 1.6, shade: 2.6, light: 0.0, dark: 0.4 };
const SHINY: Look = Look { ink: 1.4, shade: 1.6, light: 2.0, dark: 0.8 };
const FLAT: Look = Look { ink: 0.0, shade: 0.0, light: 0.0, dark: 0.0 };

/// Un foglio su cui si dipinge un disegno, a colori in virgola con la trasparenza.
struct Sheet {
    w: usize,
    h: usize,
    /// Dove sta l'origine del disegno, in punti del foglio.
    o: V,
    px: Vec<[f32; 4]>,
    shape: Shape,
    k: f32,
    /// Un punto del foglio verso la luce, nel disegno.
    lit: V,
}

impl Sheet {
    fn new(w: usize, h: usize, o: V, shape: Shape) -> Self {
        let lit = sub(shape.back(LIGHT), shape.back((0.0, 0.0)));
        Self { w, h, o, px: vec![[0.0; 4]; w * h], shape, k: shape.k(), lit }
    }

    fn put(&mut self, i: usize, c: Rgb, a: f32) {
        let d = &mut self.px[i];
        if a >= 1.0 {
            *d = [c.0, c.1, c.2, 1.0];
            return;
        }
        let out = a + d[3] * (1.0 - a);
        if out <= 0.0 {
            return;
        }
        let (keep, inv) = (d[3] * (1.0 - a), 1.0 / out);
        *d = [(c.0 * a + d[0] * keep) * inv, (c.1 * a + d[1] * keep) * inv, (c.2 * a + d[2] * keep) * inv, out];
    }

    /// Per ogni punto del foglio dentro il riquadro `bb` del disegno (più `pad` punti): `f` dice colore e copertura.
    /// Il riquadro si percorre a celle di 4 × 4: `near` guarda il centro di ogni cella e dice se saltarla
    /// ([`Cell::Out`]), se è tutta ben dentro ([`Cell::Deep`]) o se va guardata punto per punto. `f` riceve anche questo.
    fn each(&mut self, bb: (V, V), pad: f32, near: impl Fn(V) -> Cell, mut f: impl FnMut(V, Cell) -> Option<(Rgb, f32)>) {
        let corners = [bb.0, (bb.1.0, bb.0.1), bb.1, (bb.0.0, bb.1.1)].map(|c| self.shape.to(c));
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for c in corners {
            (x0, y0, x1, y1) = (x0.min(c.0), y0.min(c.1), x1.max(c.0), y1.max(c.1));
        }
        let clamp = |v: f32, n: usize| (v.max(0.0) as usize).min(n);
        let (x0, x1) = (clamp(x0 + self.o.0 - pad, self.w), clamp(x1 + self.o.0 + pad + 1.0, self.w));
        let (y0, y1) = (clamp(y0 + self.o.1 - pad, self.h), clamp(y1 + self.o.1 + pad + 1.0, self.h));
        for cy in (y0..y1).step_by(4) {
            for cx in (x0..x1).step_by(4) {
                let cell = near(self.shape.back((cx as f32 + 2.0 - self.o.0, cy as f32 + 2.0 - self.o.1)));
                if cell == Cell::Out {
                    continue;
                }
                for y in cy..(cy + 4).min(y1) {
                    for x in cx..(cx + 4).min(x1) {
                        let q = self.shape.back((x as f32 + 0.5 - self.o.0, y as f32 + 0.5 - self.o.1));
                        if let Some((c, a)) = f(q, cell) {
                            self.put(y * self.w + x, c, a);
                        }
                    }
                }
            }
        }
    }

    /// Una forma piena: contorno d'inchiostro, la tinta che dà `tone`, l'ombra dal lato opposto alla luce e il riflesso.
    fn blob(&mut self, bb: (V, V), look: Look, sdf: impl Fn(V) -> f32, tone: impl Fn(V, f32) -> Rgb) {
        let (k, lit) = (self.k, self.lit);
        let pad = look.ink * 1.8 + 2.0;
        // Dal centro di una cella ai suoi angoli ci sono meno di tre punti; con margine, perché le distanze sono stimate.
        let reach = look.ink * 1.8 + 1.0 + 4.5;
        let deep = -(look.shade.max(look.light) * 1.25 + 2.0 + 4.5);
        self.each(
            bb,
            pad,
            |q| match sdf(q) * k {
                d if d >= reach => Cell::Out,
                d if d < deep => Cell::Deep,
                _ => Cell::Edge,
            },
            |q, cell| {
            if cell == Cell::Deep {
                return Some((tone(q, k), 1.0));
            }
            let d = sdf(q) * k;
            if d > look.ink * 1.8 + 1.0 {
                return None;
            }
            // Le distanze non crescono più in fretta dello spostamento: ben dentro la forma, contorno, ombra e riflesso
            // non arrivano, e non si calcolano.
            let (ink, fill) = if look.ink > 0.0 && d > -1.0 {
                // Dal lato in ombra il tratto è più grasso: la forma spostata via dalla luce allarga il contorno.
                let heavy = sdf(add(q, mul(lit, look.ink * 0.6))) * k;
                (cover(d.min(heavy) - look.ink * wobble(q)), cover(d))
            } else {
                (cover(d), cover(d))
            };
            if ink <= 0.0 {
                return None;
            }
            if fill <= 0.0 {
                return Some((INK, ink));
            }
            let base = tone(q, k);
            let mut c = base;
            if look.shade > 0.0 && d > -(look.shade * 1.25 + 1.0) {
                let s = (0.5 + sdf(sub(q, mul(lit, look.shade))) * k).clamp(0.0, 1.0);
                c = base.mix(base.tint(SHADOW), s * look.dark);
            }
            if look.light > 0.0 && d > -(look.light * 1.25 + 1.0) {
                let l = (0.5 + sdf(add(q, mul(lit, look.light))) * k).clamp(0.0, 1.0) * cover(d + look.ink * 0.4 + 1.4);
                c = c.mix(base.mix(GLEAM, 0.55), l * 0.9);
            }
            Some((INK.mix(c, fill / ink), ink))
            },
        );
    }

    /// Un tratto di pennello lungo `pts`: largo `w.0` all'inizio e `w.1` alla fine, più `belly` a metà. In punti.
    fn line(&mut self, pts: &[V], w: V, belly: f32, color: Rgb) {
        let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        let mut at = Vec::with_capacity(pts.len());
        let mut total = 0.0;
        for (i, p) in pts.iter().enumerate() {
            lo = (lo.0.min(p.0), lo.1.min(p.1));
            hi = (hi.0.max(p.0), hi.1.max(p.1));
            if i > 0 {
                total += len(sub(*p, pts[i - 1]));
            }
            at.push(total);
        }
        let k = self.k;
        let wide = (w.0.max(w.1) + belly) / k;
        self.each((sub(lo, (wide, wide)), add(hi, (wide, wide))), 2.0, |_| Cell::Edge, |q, _| {
            let mut d = f32::MAX;
            for i in 1..pts.len() {
                let (e, t) = seg(q, pts[i - 1], pts[i]);
                let s = (at[i - 1] + t * (at[i] - at[i - 1])) / total.max(1e-3);
                let r = (lerp(w.0, w.1, s) + belly * 4.0 * s * (1.0 - s)) * 0.5;
                d = d.min(e * k - r);
            }
            let a = cover(d);
            (a > 0.0).then_some((color, a))
        });
    }

    /// Ritaglia il foglio attorno al disegno e lo porta in RGB565.
    fn done(self) -> Toon {
        let (mut x0, mut y0, mut x1, mut y1) = (self.w, self.h, 0, 0);
        for (i, p) in self.px.iter().enumerate() {
            if p[3] > 0.5 / 32.0 {
                let (x, y) = (i % self.w, i / self.w);
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
        if x0 >= x1 {
            return Toon { pic: Picture::new(1, 1), ax: 0, ay: 0 };
        }
        let mut pic = Picture::new(x1 - x0, y1 - y0);
        for y in y0..y1 {
            for x in x0..x1 {
                let p = self.px[y * self.w + x];
                let i = (y - y0) * pic.w + x - x0;
                pic.px[i] = Rgb(p[0], p[1], p[2]).rgb565();
                pic.alpha[i] = (p[3] * 32.0 + 0.5) as u8;
            }
        }
        Toon { pic, ax: self.o.0 as i32 - x0 as i32, ay: self.o.1 as i32 - y0 as i32 }
    }
}

/// Un disegno pronto, con il punto che si mette dove si vuole: per i personaggi, fra i piedi.
pub struct Toon {
    pub pic: Picture,
    pub ax: i32,
    pub ay: i32,
}

impl Toon {
    /// Lo dipinge col suo punto in (`x`, `y`), nelle righe della fascia che cominciano dalla riga `y0`.
    pub fn paint(&self, rows: &mut [u16], width: usize, y0: usize, x: i32, y: i32) {
        self.pic.paint(rows, width, y0, x - self.ax, y - self.ay);
    }

    pub fn rows(&self, y: i32) -> (i32, i32) {
        (y - self.ay, y - self.ay + self.pic.h as i32)
    }
}

/// Gli occhi.
#[derive(Clone, Copy, PartialEq)]
enum Eyes {
    /// Aperti, decisi: la palpebra taglia un poco in alto.
    Keen,
    /// Spalancati, pupille piccole: lo spavento.
    Wide,
    /// Chiusi stretti, a parentesi.
    Shut,
    /// Una spirale: stordito.
    Dizzy,
    /// Cattivi: la palpebra scende verso il naso.
    Mean,
}

#[derive(Clone, Copy, PartialEq)]
enum Mouth {
    Grin,
    Open,
    Shout,
    Tongue,
}

/// Una posa del gatto. I piedi sono dove poggiano: anteriore vicino, anteriore lontano, posteriore vicino, posteriore
/// lontano.
#[derive(Clone, Copy)]
struct Cat {
    bob: f32,
    tilt: f32,
    feet: [V; 4],
    /// Controllo e punta della coda, rispetto alla sua radice.
    tail: (V, V),
    head: V,
    nod: f32,
    ears: f32,
    eyes: Eyes,
    look: V,
    mouth: Mouth,
    /// Il pelo dritto, per lo spavento.
    puff: f32,
    shape: Shape,
}

const CAT_SCALE: f32 = 0.88;
const DOG_SCALE: f32 = 0.94;

impl Cat {
    fn base() -> Self {
        Self {
            bob: 0.0,
            tilt: 0.0,
            feet: [(16.0, 0.0), (12.0, 0.0), (-16.0, 0.0), (-20.0, 0.0)],
            tail: ((-14.0, -4.0), (-24.0, -24.0)),
            head: (0.0, 0.0),
            nod: 0.0,
            ears: 0.0,
            eyes: Eyes::Keen,
            look: (1.0, 0.0),
            mouth: Mouth::Grin,
            puff: 0.0,
            shape: Shape::new(1.0, 1.0, 0.0, (0.0, -30.0), CAT_SCALE, false),
        }
    }
}

/// Gli occhi grandi, che si toccano: `c` il centro di quello vicino, `gap` dov'è l'altro, `r` i raggi, `face` l'angolo
/// del viso. `side` è 1 se il viso guarda a destra nel disegno.
#[allow(clippy::too_many_arguments)]
fn eyes(s: &mut Sheet, c: V, gap: V, r: V, face: f32, eyes: Eyes, look: V, side: f32) {
    let far = add(c, turn(gap, face));
    // Prima quello lontano, più stretto, poi quello vicino che lo copre un poco.
    let fr = Rot::new(face);
    for (at, r) in [(far, (r.0 * 0.78, r.1 * 0.93)), (c, r)] {
        let n = turn((side * 0.42, -0.91), face);
        let p = add(at, turn((0.0, -r.1 * 0.28), face));
        if eyes == Eyes::Shut {
            let w = r.0 * 0.9;
            let arc = bez(add(at, turn((-w, -0.5), face)), add(at, turn((side * 0.6, 2.6), face)), add(at, turn((w, -0.5), face)));
            s.line(&arc, (1.0, 1.0), 1.6, INK);
            continue;
        }
        let r = if eyes == Eyes::Wide { (r.0 * 1.12, r.1 * 1.1) } else { r };
        let cut = move |q: V| -> f32 {
            let e = oval(q, at, r, fr);
            match eyes {
                // La palpebra: un piano che taglia l'occhio in alto, dritto o inclinato verso il naso.
                Eyes::Keen => e.max(-(q.1 - (at.1 - r.1 * 0.62))),
                Eyes::Mean => {
                    e.max((q.0 - p.0) * n.0 + (q.1 - p.1) * n.1)
                }
                _ => e,
            }
        };
        let bb = (sub(at, (r.1 + 1.0, r.1 + 1.0)), add(at, (r.1 + 1.0, r.1 + 1.0)));
        s.blob(bb, THIN, cut, |_, _| WHITE);
        match eyes {
            Eyes::Dizzy => {
                let pts: [V; 18] = core::array::from_fn(|i| {
                    let a = i as f32 * 0.62 * side;
                    add(at, mul((cosf(a), sinf(a)), 0.35 + r.0 * 0.82 * i as f32 / 17.0))
                });
                s.line(&pts, (0.9, 1.4), 0.0, INK);
            }
            _ => {
                let small = if eyes == Eyes::Wide { 0.4 } else { 0.58 };
                let p = add(at, turn((look.0 * r.0 * 0.38 * side, look.1 * r.1 * 0.3 + r.1 * 0.12), face));
                let pr = (r.0 * small, r.1 * small * 1.15);
                s.blob(bb, FLAT, |q| oval(q, p, pr, fr).max(cut(q)), |_, _| PUPIL);
                let glint = add(p, turn((-pr.0 * 0.35 * side, -pr.1 * 0.45), face));
                s.blob(bb, FLAT, |q| circle(q, glint, pr.0 * 0.42).max(cut(q)), |_, _| WHITE);
            }
        }
    }
}

/// Una zampa dalla radice `top` al piede `foot`: coscia, stinco e il piede tondo, chiaro se `sock`.
#[allow(clippy::too_many_arguments)]
fn leg(s: &mut Sheet, top: V, foot: V, l: V, r: [f32; 3], paw: V, fur: Rgb, sock: Rgb, look: Look) {
    // Il piede poggia col contorno: il centro sta sopra di un raggio e dello spessore dell'inchiostro.
    let pc = add(foot, (paw.0 * 0.3, -paw.1 - 2.4));
    let k = knee(top, pc, l);
    let bb = ((top.0.min(k.0).min(pc.0) - r[0] - paw.0, top.1.min(k.1).min(pc.1) - r[0] - paw.1), (top.0.max(k.0).max(pc.0) + r[0] + paw.0, top.1.max(k.1).max(pc.1) + r[0] + paw.1));
    s.blob(
        bb,
        look,
        |q| smin(smin(limb(q, top, k, r[0], r[1]), limb(q, k, pc, r[1], r[2]), 2.0), oval(q, pc, paw, Rot::ZERO), 2.5),
        |q, kk| fur.mix(sock, cover(circle(q, pc, paw.0 * 0.95) * kk)),
    );
}

fn cat(c: &Cat, only_head: bool) -> Toon {
    let (w, h, o) = if only_head { (48, 48, (24.0, 26.0)) } else { (150, 124, (75.0, 104.0)) };
    let mut s = Sheet::new(w, h, o, c.shape);
    let at = |v: V| add((-2.0, -31.0 + c.bob), turn(v, c.tilt));
    let (chest, hips) = (at((10.0, -1.0)), at((-13.0, 1.0)));
    let (shoulder, hip) = (at((11.0, 6.0)), at((-15.0, 3.0)));
    let far = (-3.5, -2.0);
    let hc = if only_head { (0.0, 0.0) } else { add(at((25.0, -15.0)), c.head) };
    let h = |v: V| add(hc, turn(v, c.nod));
    let puff = c.puff;
    let spikes = move |q: V, from: V, n: f32| {
        if puff <= 0.0 {
            return 0.0;
        }
        let v = sinf(atan2f(q.1 - from.1, q.0 - from.0) * n).max(0.0);
        puff * v * v * v
    };
    if !only_head {
        // Le zampe dall'altra parte, più scure, sotto a tutto.
        let (ff, fs) = (FUR.tint(FAR), CREAM.tint(FAR));
        leg(&mut s, add(shoulder, far), c.feet[1], (12.0, 13.0), [5.2, 4.2, 3.8], (5.4, 3.9), ff, fs, PART);
        leg(&mut s, add(hip, far), c.feet[3], (13.0, 14.0), [8.0, 4.4, 3.8], (5.6, 3.9), ff, fs, PART);
        // La coda, ad anelli, con la punta chiara.
        let root = at((-24.0, -6.0));
        let pts = bez(root, add(root, c.tail.0), add(root, c.tail.1));
        let tube = move |q: V| -> f32 {
            let mut best = f32::MAX;
            for i in 1..9 {
                let (d, t) = seg(q, pts[i - 1], pts[i]);
                let u = (i as f32 - 1.0 + t) / 8.0;
                best = best.min(d - lerp(5.2, 3.4, u) - u * u * 1.2);
            }
            best
        };
        let lo = pts.iter().fold((f32::MAX, f32::MAX), |a, p| (a.0.min(p.0), a.1.min(p.1)));
        let hi = pts.iter().fold((f32::MIN, f32::MIN), |a, p| (a.0.max(p.0), a.1.max(p.1)));
        let tip = pts[8];
        let (root, span) = (pts[0], sub(tip, pts[0]));
        let along = 1.0 / (span.0 * span.0 + span.1 * span.1).max(1.0);
        s.blob((sub(lo, (9.0, 9.0)), add(hi, (9.0, 9.0))), BODY, |q| tube(q) - spikes(q, tip, 7.0) * 0.6, |q, _| {
            let u = (((q.0 - root.0) * span.0 + (q.1 - root.1) * span.1) * along).clamp(0.0, 1.0);
            let ring = ((sinf(u * 19.0 - 1.0) - 0.35) * 3.0).clamp(0.0, 1.0) * (u > 0.12 && u < 0.78) as u8 as f32;
            FUR.mix(STRIPE, ring).mix(CREAM, ((u - 0.8) * 14.0).clamp(0.0, 1.0))
        });
        // Il corpo: un fagiolo, il petto chiaro e le strisce sulla schiena.
        let middle = at((0.0, 0.0));
        let body = move |q: V| smin(circle(q, chest, 14.5), circle(q, hips, 13.0), 12.0) - spikes(q, middle, 11.0);
        let stripes = [at((-15.0, -14.0)), at((-7.0, -16.0)), at((1.0, -16.0))];
        let ends = [at((-12.0, -5.0)), at((-5.0, -7.0)), at((2.5, -8.0))];
        let (belly, tilt) = (at((13.0, 9.0)), Rot::new(c.tilt));
        s.blob((at((-30.0, -20.0)), at((28.0, 18.0))), BODY, body, |q, k| {
            let mut fur = FUR;
            for (a, b) in stripes.iter().zip(&ends) {
                fur = fur.mix(STRIPE, cover(limb(q, *a, *b, 2.6, 0.6) * k));
            }
            fur.mix(CREAM, cover(oval(q, belly, (10.0, 7.0), tilt) * k))
        });
        // Le zampe di qua.
        leg(&mut s, hip, c.feet[2], (13.0, 14.0), [8.5, 4.6, 4.0], (5.8, 4.1), FUR, CREAM, BODY);
        leg(&mut s, shoulder, c.feet[0], (12.0, 13.0), [5.4, 4.4, 4.0], (5.6, 4.0), FUR, CREAM, BODY);
    }
    // Le orecchie, dietro la testa: quella col morso è la vicina.
    for (i, (a, b, d)) in [((-12.0, -7.0), (-9.0, -26.0), (1.0, -12.0)), ((-1.0, -13.0), (9.0, -29.0), (14.0, -8.0))].into_iter().enumerate() {
        let root = mul(add(a, d), 0.5);
        let ear = |v: V| h(add(root, turn(sub(v, root), c.ears)));
        let (a, b, d) = (ear(a), ear(b), ear(d));
        let mid = mul(add(add(a, b), d), 1.0 / 3.0);
        let inner = |v: V| add(mid, mul(sub(v, mid), 0.55));
        let (ia, ib, id) = (inner(a), add(inner(b), mul(sub(mid, b), -0.08)), inner(d));
        let bite = h((11.4, -18.5));
        let near = i == 1;
        let fur = if near { FUR } else { FUR.tint(FAR) };
        let bb = (sub((a.0.min(b.0).min(d.0), a.1.min(b.1).min(d.1)), (3.0, 3.0)), add((a.0.max(b.0).max(d.0), a.1.max(b.1).max(d.1)), (3.0, 3.0)));
        s.blob(bb, PART, |q| {
            let e = poly(q, &[a, b, d]) - 2.2;
            if near { e.max(-circle(q, bite, 2.4)) } else { e }
        }, |q, k| fur.mix(PINK, cover((poly(q, &[ia, ib, id]) - 1.0) * k) * 0.9));
    }
    // La testa, con le guance a ciuffo dietro e il muso tondo davanti.
    let pads = [(h((8.0, 6.0)), 6.2), (h((13.5, 5.6)), 5.6), (h((9.5, 10.6)), 4.3)];
    let tufts = [[h((-13.0, 2.0)), h((-21.5, 7.5)), h((-12.0, 9.0))], [h((-11.0, 8.0)), h((-17.0, 15.0)), h((-6.0, 12.0))]];
    let nod = Rot::new(c.nod);
    let skull = move |q: V| oval(q, hc, (16.5, 15.0), nod) - spikes(q, hc, 13.0) * 0.5;
    let head = move |q: V| {
        let mut d = skull(q);
        for t in &tufts {
            d = smin(d, poly(q, t) - 0.8, 2.0);
        }
        let m = pads.iter().fold(f32::MAX, |m, &(p, r)| m.min(circle(q, p, r)));
        smin(d, m, 2.5)
    };
    let marks = [((-5.0, -15.5), (-3.0, -9.0)), ((0.5, -15.5), (1.0, -9.5)), ((-10.0, -12.5), (-6.5, -7.5))].map(|(a, b)| (h(a), h(b)));
    s.blob((add(hc, (-24.0, -18.0)), add(hc, (22.0, 18.0))), HEAD, head, |q, k| {
        let m = pads.iter().fold(f32::MAX, |m, &(p, r)| m.min(circle(q, p, r)));
        let mut c = FUR;
        for (a, b) in marks {
            c = c.mix(STRIPE, cover(limb(q, a, b, 1.9, 0.5) * k));
        }
        c.mix(CREAM, cover(m * k))
    });
    // Gli occhi, il naso, la bocca, i baffi.
    eyes(&mut s, h((3.0, -5.5)), (9.4, -0.4), (6.0, 8.2), c.nod, c.eyes, c.look, 1.0);
    match c.mouth {
        Mouth::Grin => {
            let m = [h((10.0, 5.0)), h((14.5, 8.6)), h((20.5, 4.4))];
            s.line(&bez(m[0], m[1], m[2]), (0.8, 0.9), 1.0, INK);
        }
        Mouth::Open | Mouth::Shout | Mouth::Tongue => {
            let (mc, mr) = if c.mouth == Mouth::Shout { (h((15.0, 9.5)), (3.4, 4.4)) } else { (h((15.0, 8.5)), (4.6, 3.2)) };
            let mouth = move |q: V| oval(q, mc, mr, nod);
            let tongue = add(mc, turn((0.6, mr.1 * 0.8), c.nod));
            s.blob((sub(mc, (7.0, 7.0)), add(mc, (7.0, 7.0))), THIN, mouth, |q, k| MOUTH.mix(TONGUE, cover(circle(q, tongue, mr.0 * 0.75) * k)));
        }
    }
    let tip = [h((14.8, -1.8)), h((21.0, -2.0)), h((17.8, 1.6))];
    s.blob((h((12.0, -6.0)), h((24.0, 5.0))), SHINY, |q| poly(q, &tip) - 1.3, |_, _| NOSE);
    s.line(&[h((17.9, 2.4)), h((17.6, 4.6))], (1.0, 0.8), 0.0, INK);
    for (a, b) in [((20.0, 4.6), (31.0, 1.0)), ((20.0, 6.8), (30.0, 8.6))] {
        s.line(&bez(h(a), mul(add(h(a), h(b)), 0.5), h(b)), (1.0, 0.3), 0.2, INK);
    }
    // Le sopracciglia: decise, verso il naso.
    let (b0, b1) = match c.eyes {
        Eyes::Wide => (h((-3.5, -18.0)), h((8.0, -19.5))),
        Eyes::Dizzy => (h((-3.5, -16.5)), h((6.5, -18.0))),
        _ => (h((-3.5, -17.0)), h((8.0, -14.5))),
    };
    s.line(&bez(b0, add(mul(add(b0, b1), 0.5), (0.0, -1.6)), b1), (2.2, 1.0), 0.6, INK);
    s.done()
}

/// Dove poggia un piede che corre: `phase` da 0 a 1, metà a terra (scorre indietro) e metà per aria (torna avanti).
fn stride(base: f32, phase: f32, reach: f32, lift: f32) -> V {
    let t = (phase - floorf(phase)) * TAU;
    let x = base + reach * cosf(t);
    let y = if t < PI { 0.0 } else { lift * sinf(t) };
    (x, y)
}

fn cat_run(p: f32) -> Cat {
    let wave = sinf(p * TAU * 2.0);
    let mut c = Cat::base();
    c.bob = -1.8 * cosf(p * TAU * 2.0);
    c.tilt = 0.07 * sinf(p * TAU + 1.2);
    c.feet = [stride(14.0, p, 13.0, 10.0), stride(11.0, p + 0.1, 13.0, 9.0), stride(-15.0, p + 0.5, 14.0, 11.0), stride(-18.0, p + 0.6, 14.0, 10.0)];
    c.tail = ((-14.0, -2.0 + wave * 3.0), (-27.0, -14.0 + sinf(p * TAU) * 7.0));
    c.head = (0.0, 1.2 * sinf(p * TAU * 2.0 - 0.8));
    c.ears = -0.12 + 0.06 * wave;
    let sy = 1.0 + 0.04 * cosf(p * TAU * 2.0);
    c.shape = Shape::new(1.0 / sy, sy, 0.0, (0.0, 0.0), CAT_SCALE, false);
    c
}

fn cat_rise() -> Cat {
    let mut c = Cat::base();
    c.tilt = -0.32;
    c.bob = -3.0;
    c.feet = [(36.0, -18.0), (32.0, -14.0), (-34.0, 4.0), (-30.0, 7.0)];
    c.tail = ((-12.0, 6.0), (-26.0, 10.0));
    c.head = (2.0, 2.0);
    c.nod = 0.18;
    c.ears = -0.35;
    c.mouth = Mouth::Open;
    c.look = (1.0, -0.6);
    c.shape = Shape::new(0.9, 1.12, 0.0, (0.0, -30.0), CAT_SCALE, false);
    c
}

fn cat_fall() -> Cat {
    let mut c = Cat::base();
    c.tilt = 0.2;
    c.feet = [(26.0, 2.0), (22.0, 3.0), (-6.0, -4.0), (-10.0, -3.0)];
    c.tail = ((-10.0, -14.0), (-14.0, -32.0));
    c.head = (-1.0, -1.0);
    c.nod = -0.12;
    c.ears = 0.12;
    c.eyes = Eyes::Wide;
    c.look = (0.6, 0.8);
    c.shape = Shape::new(0.97, 1.05, 0.0, (0.0, -30.0), CAT_SCALE, false);
    c
}

fn cat_land() -> Cat {
    let mut c = Cat::base();
    c.bob = 3.0;
    c.feet = [(22.0, 0.0), (18.0, 0.0), (-21.0, 0.0), (-25.0, 0.0)];
    c.tail = ((-16.0, 0.0), (-28.0, -10.0));
    c.head = (1.0, 3.0);
    c.ears = 0.1;
    c.shape = Shape::new(1.16, 0.84, 0.0, (0.0, 0.0), CAT_SCALE, false);
    c
}

fn cat_hurt() -> Cat {
    let mut c = Cat::base();
    c.bob = -4.0;
    c.tilt = -0.1;
    c.feet = [(26.0, 0.0), (20.0, -2.0), (-26.0, 0.0), (-20.0, -2.0)];
    c.tail = ((-4.0, -16.0), (-8.0, -34.0));
    c.ears = -0.7;
    c.eyes = Eyes::Wide;
    c.look = (0.0, 0.0);
    c.mouth = Mouth::Shout;
    c.puff = 3.2;
    c.shape = Shape::new(0.95, 1.08, 0.0, (0.0, 0.0), CAT_SCALE, false);
    c
}

/// Il gatto raccolto del doppio salto, a occhi chiusi, girato di `a` attorno alla pancia: la capriola.
fn cat_spin(a: f32) -> Cat {
    let mut c = Cat::base();
    c.bob = -2.0;
    c.tilt = 0.15;
    c.feet = [(20.0, -12.0), (16.0, -10.0), (-4.0, -10.0), (-8.0, -8.0)];
    c.tail = ((-8.0, -16.0), (4.0, -30.0));
    c.head = (-1.0, 3.0);
    c.nod = 0.25;
    c.ears = -0.3;
    c.eyes = Eyes::Shut;
    c.shape = Shape::new(0.96, 0.96, a, (4.0, -32.0), CAT_SCALE, false);
    c
}

/// Una posa del cane. Nel disegno guarda a destra; quello che insegue si mette allo specchio.
#[derive(Clone, Copy)]
struct Dog {
    bob: f32,
    tilt: f32,
    feet: [V; 4],
    head: V,
    nod: f32,
    /// Quanto le orecchie volano indietro.
    ears: f32,
    wag: f32,
    eyes: Eyes,
    look: V,
    mouth: Mouth,
    shape: Shape,
}

impl Dog {
    fn base(flip: bool) -> Self {
        Self {
            bob: 0.0,
            tilt: 0.0,
            feet: [(16.0, 0.0), (12.0, 0.0), (-20.0, 0.0), (-24.0, 0.0)],
            head: (0.0, 0.0),
            nod: 0.0,
            ears: 0.0,
            wag: 0.0,
            eyes: Eyes::Mean,
            look: (1.0, 0.0),
            mouth: Mouth::Grin,
            shape: Shape::new(1.0, 1.0, 0.0, (0.0, 0.0), DOG_SCALE, flip),
        }
    }
}

fn dog(d: &Dog) -> Toon {
    let mut s = Sheet::new(160, 116, (80.0, 100.0), d.shape);
    let at = |v: V| add((-2.0, -29.0 + d.bob), turn(v, d.tilt));
    let (chest, hind) = (at((12.0, -2.0)), at((-18.0, 1.0)));
    let (shoulder, hip) = (at((15.0, 9.0)), at((-19.0, 6.0)));
    let far = (-3.0, -2.0);
    let hc = add(at((31.0, -16.0)), d.head);
    let h = |v: V| add(hc, turn(v, d.nod));
    let (ft, fm) = (TAN.tint(FAR), MUZZLE.tint(FAR));
    leg(&mut s, add(shoulder, far), d.feet[1], (9.5, 10.5), [6.4, 5.4, 5.0], (7.4, 5.0), ft, fm, PART);
    leg(&mut s, add(hip, far), d.feet[3], (9.5, 10.5), [8.4, 5.2, 4.8], (7.4, 5.0), ft, fm, PART);
    // La coda, corta, che scodinzola.
    let (t0, t1) = (at((-29.0, -8.0)), at((-37.0 + d.wag * 0.3, -21.0 + d.wag)));
    s.blob((sub(t0.min_v(t1), (8.0, 8.0)), add(t0.max_v(t1), (8.0, 8.0))), PART, |q| limb(q, t0, t1, 4.2, 2.6), |_, _| TAN);
    // Il corpo: petto largo, sedere piccolo, una macchia sulla schiena e la pancia chiara.
    let body = move |q: V| smin(circle(q, chest, 19.5), circle(q, hind, 14.5), 14.0);
    let (spot, belly, spin) = (at((-12.0, -10.0)), at((15.0, 11.0)), Rot::new(0.3 + d.tilt));
    s.blob((at((-36.0, -24.0)), at((34.0, 24.0))), BODY, body, |q, k| {
        TAN.mix(BROWN, cover(oval(q, spot, (8.0, 6.0), spin) * k)).mix(MUZZLE, cover(oval(q, belly, (12.0, 8.0), Rot::ZERO) * k))
    });
    leg(&mut s, hip, d.feet[2], (9.5, 10.5), [9.4, 5.6, 5.2], (7.8, 5.2), TAN, MUZZLE, BODY);
    leg(&mut s, shoulder, d.feet[0], (9.5, 10.5), [7.0, 5.8, 5.4], (7.8, 5.2), TAN, MUZZLE, BODY);
    // Il collare rosso con le borchie, attorno al collo: la testa ne copre una parte.
    let (c0, c1) = (at((22.0, -21.0)), at((31.0, -3.0)));
    s.blob((sub(c0.min_v(c1), (7.0, 7.0)), add(c0.max_v(c1), (7.0, 7.0))), PART, |q| limb(q, c0, c1, 4.2, 4.2), |_, _| COLLAR);
    for t in [0.35, 0.62, 0.9] {
        let p = add(c0, mul(sub(c1, c0), t));
        s.blob((sub(p, (3.0, 3.0)), add(p, (3.0, 3.0))), SHINY, |q| circle(q, p, 1.5), |_, _| STUD);
    }
    // L'orecchio lontano, dietro la testa.
    let flap = d.ears;
    let (e0, e1) = (h((-7.0, -13.0)), h((-16.0 - flap * 6.0, -20.0 + flap * 3.0)));
    s.blob((sub(e0.min_v(e1), (9.0, 9.0)), add(e0.max_v(e1), (9.0, 9.0))), PART, |q| limb(q, e0, e1, 4.0, 6.2), |_, _| BROWN.tint(FAR));
    // La testa: cranio, guance cadenti e la mascella in fuori.
    let jaw_open = matches!(d.mouth, Mouth::Open | Mouth::Shout);
    let jaw = if jaw_open { h((13.0, 17.0)) } else { h((13.0, 13.5)) };
    let nod = Rot::new(d.nod);
    let (cheek, patch, snout) = (h((15.0, 7.0)), h((4.0, -4.5)), h((17.0, 7.5)));
    let head = move |q: V| {
        let skull = oval(q, hc, (18.0, 16.0), nod);
        let jowls = oval(q, cheek, (15.5, 11.0), nod);
        smin(smin(skull, jowls, 6.0), oval(q, jaw, (12.0, 6.5), nod), 3.0)
    };
    s.blob((add(hc, (-22.0, -20.0)), add(hc, (34.0, 28.0))), HEAD, head, |q, k| {
        let patch = cover(oval(q, patch, (8.5, 9.0), nod) * k);
        let snout = cover(oval(q, snout, (13.5, 10.0), nod).min(oval(q, jaw, (11.0, 5.8), nod)) * k);
        TAN.mix(BROWN, patch).mix(MUZZLE, snout)
    });
    // La bocca: chiusa coi denti in su, o aperta con la lingua.
    if jaw_open {
        let mc = h((16.0, 12.0));
        let mr = if d.mouth == Mouth::Shout { (6.0, 5.0) } else { (6.5, 3.6) };
        let (tongue, lick) = (h((13.0, 15.5)), Rot::new(0.4 + d.nod));
        s.blob((sub(mc, (9.0, 9.0)), add(mc, (9.0, 9.0))), THIN, |q| oval(q, mc, mr, nod), |q, k| MOUTH.mix(TONGUE, cover(oval(q, tongue, (4.0, 2.8), lick) * k)));
    } else {
        for x in [18.5, 25.5] {
            let tooth = [h((x - 1.9, 10.8)), h((x + 1.9, 10.8)), h((x + 0.3, 6.6))];
            s.blob((h((x - 4.0, 5.0)), h((x + 4.0, 13.0))), THIN, |q| poly(q, &tooth) - 0.5, |_, _| WHITE);
        }
        let m = [h((6.0, 11.0)), h((17.0, 13.5)), h((29.0, 10.0))];
        s.line(&bez(m[0], m[1], m[2]), (1.0, 1.2), 0.8, INK);
    }
    if d.mouth == Mouth::Tongue {
        let (a, b) = (h((14.0, 12.0)), h((12.0, 21.0)));
        s.blob((sub(a.min_v(b), (6.0, 6.0)), add(a.max_v(b), (6.0, 6.0))), THIN, |q| limb(q, a, b, 2.6, 3.6), |_, _| TONGUE);
    }
    let nose = h((28.0, 1.0));
    s.blob((sub(nose, (8.0, 8.0)), add(nose, (8.0, 8.0))), SHINY, |q| oval(q, nose, (6.0, 4.3), nod), |_, _| SNOUT);
    eyes(&mut s, h((5.0, -5.5)), (10.0, -0.6), (5.8, 6.8), d.nod, d.eyes, d.look, 1.0);
    // Le sopracciglia: giù verso il naso se è cattivo, su se ha paura.
    let (b0, b1) = match d.eyes {
        Eyes::Mean => (h((-3.0, -15.0)), h((15.0, -8.5))),
        Eyes::Wide => (h((-3.0, -15.0)), h((13.0, -18.0))),
        _ => (h((-3.0, -14.0)), h((13.0, -14.5))),
    };
    s.line(&bez(b0, add(mul(add(b0, b1), 0.5), (0.0, -1.5)), b1), (3.0, 1.6), 0.8, INK);
    // L'orecchio vicino, che pende, e il collare rosso con le borchie.
    let (n0, n1) = (h((-8.0, -12.0)), h((-16.0 - flap * 8.0, 3.0 - flap * 9.0)));
    s.blob((sub(n0.min_v(n1), (10.0, 10.0)), add(n0.max_v(n1), (10.0, 10.0))), PART, |q| limb(q, n0, n1, 4.2, 6.8), |_, _| BROWN);
    s.done()
}

trait Corner {
    fn min_v(self, o: V) -> V;
    fn max_v(self, o: V) -> V;
}

impl Corner for V {
    fn min_v(self, o: V) -> V {
        (self.0.min(o.0), self.1.min(o.1))
    }
    fn max_v(self, o: V) -> V {
        (self.0.max(o.0), self.1.max(o.1))
    }
}

fn dog_run(p: f32, flip: bool) -> Dog {
    let mut d = Dog::base(flip);
    d.bob = -2.2 * cosf(p * TAU * 2.0);
    d.tilt = 0.06 * sinf(p * TAU + 1.0);
    d.feet = [stride(17.0, p, 12.0, 9.0), stride(13.0, p + 0.15, 12.0, 8.0), stride(-19.0, p + 0.5, 13.0, 10.0), stride(-23.0, p + 0.65, 13.0, 9.0)];
    d.head = (0.0, 1.5 * sinf(p * TAU * 2.0 - 0.6));
    d.ears = 0.25 + 0.25 * sinf(p * TAU * 2.0);
    d.wag = 5.0 * sinf(p * TAU * 2.0);
    d
}

/// Scappa: corre a gambe levate, occhi spalancati e bocca aperta, le orecchie al vento.
fn dog_flee(p: f32) -> Dog {
    let mut d = dog_run(p, false);
    d.feet = [stride(19.0, p, 17.0, 12.0), stride(15.0, p + 0.15, 17.0, 11.0), stride(-19.0, p + 0.5, 17.0, 12.0), stride(-23.0, p + 0.65, 17.0, 11.0)];
    d.tilt = 0.08 + 0.05 * sinf(p * TAU);
    d.ears = 1.0 + 0.15 * sinf(p * TAU * 2.0);
    d.eyes = Eyes::Wide;
    d.look = (-0.6, -0.2);
    d.mouth = Mouth::Shout;
    d.wag = 8.0;
    d.shape = Shape::new(1.06, 0.95, 0.0, (0.0, 0.0), DOG_SCALE, false);
    d
}

/// Schiacciato dal salto del gatto.
fn dog_flat() -> Dog {
    let mut d = Dog::base(true);
    d.feet = [(30.0, 0.0), (26.0, 0.0), (-32.0, 0.0), (-36.0, 0.0)];
    d.bob = 6.0;
    d.eyes = Eyes::Shut;
    d.mouth = Mouth::Tongue;
    d.ears = 0.6;
    d.shape = Shape::new(1.32, 0.56, 0.0, (0.0, 0.0), DOG_SCALE, true);
    d
}

/// Spiaccicato contro il muro alla sua destra: l'origine è il punto del naso che tocca.
fn dog_splat() -> Dog {
    let mut d = Dog::base(false);
    d.feet = [(28.0, -12.0), (26.0, -30.0), (-14.0, 0.0), (-6.0, -4.0)];
    d.tilt = -0.25;
    d.head = (-2.0, -4.0);
    d.eyes = Eyes::Shut;
    d.mouth = Mouth::Tongue;
    d.ears = 1.2;
    d.shape = Shape::new(0.68, 1.1, 0.0, (58.0, 0.0), DOG_SCALE, false);
    d
}

/// Seduto e stordito, accanto al muro: oscilla di `lean`.
fn dog_dazed(lean: f32) -> Dog {
    let mut d = Dog::base(false);
    d.tilt = -0.55;
    d.bob = 4.0;
    d.feet = [(18.0, 0.0), (14.0, 0.0), (6.0, 0.0), (2.0, 0.0)];
    d.head = (-6.0, 6.0);
    d.nod = 0.35 + lean;
    d.eyes = Eyes::Dizzy;
    d.mouth = Mouth::Tongue;
    d.ears = -0.3;
    d.wag = -6.0;
    d.shape = Shape::new(1.0, 1.0, lean, (-10.0, 0.0), DOG_SCALE, false);
    d
}

/// Il corvo dei tetti: nero col riflesso blu, la pancia più chiara, tre piume ritte in testa e il becco giallo.
const FEATHER: Rgb = Rgb::hex(0x2A2E48);
const BELLY: Rgb = Rgb::hex(0x4A5274);
const BEAK: Rgb = Rgb::hex(0xF4A830);
const SHIN: Rgb = Rgb::hex(0xE0862C);

/// Una posa del corvo. `lift`: quanto sta in aria, in volo.
#[derive(Clone, Copy)]
struct Crow {
    bob: f32,
    tilt: f32,
    feet: [V; 2],
    head: V,
    nod: f32,
    /// L'ala: 0 chiusa sul fianco; aperta, l'angolo di quanto è alzata.
    wing: Option<f32>,
    eyes: Eyes,
    look: V,
    /// Il becco aperto: gracchia o strilla.
    caw: bool,
    lift: f32,
    shape: Shape,
}

impl Crow {
    fn base(flip: bool) -> Self {
        Self {
            bob: 0.0,
            tilt: 0.0,
            feet: [(6.0, 0.0), (-4.0, 0.0)],
            head: (0.0, 0.0),
            nod: 0.0,
            wing: None,
            eyes: Eyes::Mean,
            look: (1.0, 0.0),
            caw: false,
            lift: 0.0,
            shape: Shape::new(1.0, 1.0, 0.0, (0.0, 0.0), CROW_SCALE, flip),
        }
    }
}

const CROW_SCALE: f32 = 1.0;

/// Un'ala aperta dalla spalla `at`, girata di `a` (0 tesa in avanti): il braccio tondo e quattro penne lunghe a
/// dita, aperte a ventaglio verso il bordo di dietro.
fn wing(s: &mut Sheet, at: V, a: f32, tone: Rgb, look: Look) {
    let w = |v: V| add(at, turn(v, a));
    let box_of = |p: V, q: V, r: f32| (sub(p.min_v(q), (r, r)), add(p.max_v(q), (r, r)));
    // Le penne prima, sotto il braccio: le più lunghe in punta.
    for k in 0..4 {
        let kf = k as f32;
        let (f0, f1) = (w((20.0 + 4.0 * kf, -1.0 - 2.0 * kf)), w((52.0 - 4.0 * kf, -4.0 - 8.0 * kf)));
        s.blob(box_of(f0, f1, 8.0), THIN, move |q| limb(q, f0, f1, 4.6, 2.4), move |_, _| tone.mix(BELLY, 0.12 * kf));
    }
    let (c, r) = (w((14.0, -4.0)), Rot::new(a));
    let (s0, s1) = (w((0.0, 0.0)), w((26.0, -3.0)));
    s.blob(box_of(s0, s1, 14.0), look, move |q| smin(oval(q, c, (16.0, 8.5), r), limb(q, s0, s1, 6.0, 5.0), 4.0), move |q, k| {
        tone.mix(BELLY, 0.3 * cover(circle(q, w((10.0, -6.0)), 6.0) * k))
    });
}

fn crow(c: &Crow) -> Toon {
    let mut s = Sheet::new(180, 190, (90.0, 170.0), c.shape);
    let at = |v: V| add((0.0, -30.0 - c.lift + c.bob), turn(v, c.tilt));
    let hip = at((-2.0, 14.0));
    // Le zampe sottili, a stecco, con tre dita: in volo raccolte sotto.
    for (i, foot) in c.feet.into_iter().enumerate() {
        let foot = if c.lift > 0.0 { add(hip, (-10.0 - 4.0 * i as f32, 10.0)) } else { foot };
        let top = add(hip, (i as f32 * -3.0, 0.0));
        let tone = if i == 0 { SHIN } else { SHIN.tint(FAR) };
        let mid = add(mul(add(top, foot), 0.5), (3.0, 0.0));
        s.line(&[top, mid, foot], (3.2, 2.4), 0.0, INK);
        s.line(&[top, mid, foot], (1.8, 1.2), 0.0, tone);
        for d in [(7.0, 0.5), (4.0, 1.5), (-5.0, 0.5)] {
            s.line(&[foot, add(foot, d)], (1.8, 1.4), 0.0, tone);
        }
    }
    // Con le ali aperte, quella lontana dietro a tutto.
    let shoulder = at((2.0, -6.0));
    if let Some(a) = c.wing {
        wing(&mut s, add(shoulder, (-4.0, -2.0)), a + 0.3, FEATHER.tint(FAR), PART);
    }
    // La coda: tre penne a ventaglio.
    let root = at((-16.0, 2.0));
    let tips = [at((-48.0, -12.0)), at((-53.0, -2.0)), at((-47.0, 8.0))];
    let tail = move |q: V| smin(smin(limb(q, root, tips[0], 6.5, 4.6), limb(q, root, tips[1], 6.5, 4.8), 3.0), limb(q, root, tips[2], 6.5, 4.6), 3.0);
    s.blob((at((-60.0, -22.0)).min_v(at((-60.0, 18.0))), at((-8.0, 18.0)).max_v(at((-8.0, -22.0)))), PART, tail, |_, _| FEATHER.tint(FAR));
    // Il corpo a goccia, con la pancia più chiara.
    let (chest, back, belly, spin) = (at((6.0, 0.0)), at((-14.0, -2.0)), at((8.0, 8.0)), Rot::new(-0.2 + c.tilt));
    let body = move |q: V| smin(oval(q, chest, (19.0, 17.0), spin), circle(q, back, 11.0), 10.0);
    s.blob((at((-32.0, -26.0)).min_v(at((-32.0, 26.0))), at((30.0, 26.0)).max_v(at((30.0, -26.0)))), BODY, body, |q, k| {
        FEATHER.mix(BELLY, cover(oval(q, belly, (12.0, 8.0), spin) * k))
    });
    // La testa tonda, col ciuffo di tre piume.
    let hc = add(at((22.0, -20.0)), c.head);
    let h = |v: V| add(hc, turn(v, c.nod));
    for (x, a, l) in [(-6.0, -0.5, 12.0), (-1.0, -0.15, 14.0), (4.0, 0.25, 10.0)] {
        let (r0, r1) = (h((x, -11.0)), h((x + sinf(a) * l, -11.0 - cosf(a) * l)));
        s.blob((sub(r0.min_v(r1), (5.0, 5.0)), add(r0.max_v(r1), (5.0, 5.0))), THIN, |q| limb(q, r0, r1, 2.6, 1.0), |_, _| FEATHER);
    }
    s.blob((sub(hc, (18.0, 18.0)), add(hc, (18.0, 18.0))), HEAD, |q| circle(q, hc, 14.0), |_, _| FEATHER);
    // Il becco: sopra e sotto, aperto se gracchia.
    let open = if c.caw { 5.0 } else { 0.0 };
    let upper = [h((9.0, -4.0)), h((31.0, 1.0)), h((9.0, 3.0))];
    let lower = [h((9.0, 3.0)), h((26.0, 4.0 + open)), h((9.0, 7.0 + open * 0.4))];
    if c.caw {
        let inside = [h((10.0, 1.0)), h((24.0, 3.0 + open * 0.6)), h((10.0, 5.0 + open * 0.4))];
        s.blob((h((6.0, -6.0)), h((34.0, 14.0))), FLAT, |q| poly(q, &inside), |_, _| MOUTH);
    }
    s.blob((h((5.0, 0.0)), h((32.0, 16.0))), SHINY, |q| poly(q, &lower) - 0.6, |_, _| BEAK.tint(FAR));
    s.blob((h((5.0, -8.0)), h((35.0, 8.0))), SHINY, |q| poly(q, &upper) - 0.6, |_, _| BEAK);
    eyes(&mut s, h((4.0, -4.0)), (8.0, -0.6), (5.0, 6.0), c.nod, c.eyes, c.look, 1.0);
    let (b0, b1) = match c.eyes {
        Eyes::Mean => (h((-4.0, -13.0)), h((12.0, -7.0))),
        Eyes::Wide => (h((-4.0, -13.0)), h((11.0, -15.5))),
        _ => (h((-4.0, -12.0)), h((11.0, -12.0))),
    };
    s.line(&bez(b0, add(mul(add(b0, b1), 0.5), (0.0, -1.5)), b1), (2.8, 1.4), 0.6, INK);
    // L'ala vicina: ripiegata sul fianco, o aperta.
    match c.wing {
        Some(a) => wing(&mut s, shoulder, a, FEATHER, BODY),
        None => {
            let (w0, w1, wr) = (at((4.0, -6.0)), at((-22.0, 4.0)), Rot::new(0.35 + c.tilt));
            s.blob((at((-34.0, -18.0)).min_v(at((-34.0, 14.0))), at((18.0, 14.0)).max_v(at((18.0, -18.0)))), PART, move |q| smin(oval(q, add(mul(add(w0, w1), 0.5), (0.0, 0.0)), (16.0, 9.0), wr), limb(q, w0, w1, 6.0, 3.0), 4.0), |_, _| FEATHER.mix(BELLY, 0.18));
            for k in 0..3 {
                let p = at((-6.0 - k as f32 * 6.0, 2.0 + k as f32 * 1.4));
                s.line(&[p, add(p, turn((-7.0, 2.0), c.tilt))], (1.4, 0.6), 0.0, INK);
            }
        }
    }
    s.done()
}

/// Cammina impettito verso il gatto, a passi corti, la testa che va avanti e indietro.
fn crow_walk(p: f32) -> Crow {
    let mut c = Crow::base(true);
    c.bob = -1.6 * cosf(p * TAU * 2.0).abs();
    c.feet = [stride(6.0, p, 9.0, 7.0), stride(-4.0, p + 0.5, 9.0, 7.0)];
    c.head = (3.0 * sinf(p * TAU * 2.0), 0.0);
    c.tilt = 0.05 * sinf(p * TAU * 2.0);
    c.caw = (p * 6.0) as u32 % 6 == 0;
    c
}

/// Vola via sbattendo le ali, spaventato.
fn crow_fly(p: f32) -> Crow {
    let mut c = Crow::base(false);
    let flap = sinf(p * TAU);
    c.lift = 34.0 + 6.0 * flap;
    // Su quasi dritta, poi giù fino a tesa all'indietro: mai davanti alla testa.
    c.wing = Some(-2.2 + 0.9 * flap);
    c.tilt = 0.18;
    c.eyes = Eyes::Wide;
    c.look = (-0.6, -0.2);
    c.caw = true;
    c
}

/// Schiacciato dal salto del gatto, ali fuori.
fn crow_flat() -> Crow {
    let mut c = Crow::base(true);
    c.wing = Some(-2.9);
    c.eyes = Eyes::Shut;
    c.caw = true;
    c.bob = 8.0;
    c.shape = Shape::new(1.32, 0.56, 0.0, (0.0, 0.0), CROW_SCALE, true);
    c
}

/// Spiaccicato contro il comignolo alla sua destra, in volo: ali e zampe aperte.
fn crow_splat() -> Crow {
    let mut c = Crow::base(false);
    c.lift = 30.0;
    c.wing = Some(-1.7);
    c.eyes = Eyes::Shut;
    c.caw = true;
    c.feet = [(10.0, -4.0), (-2.0, -2.0)];
    c.shape = Shape::new(0.62, 1.12, 0.0, (40.0, -60.0), CROW_SCALE, false);
    c
}

/// Seduto per terra, stordito, che oscilla di `lean`.
fn crow_dazed(lean: f32) -> Crow {
    let mut c = Crow::base(false);
    c.bob = 10.0;
    c.tilt = -0.35;
    c.head = (-4.0, 6.0);
    c.nod = 0.3 + lean;
    c.eyes = Eyes::Dizzy;
    c.caw = true;
    c.feet = [(16.0, 0.0), (10.0, 0.0)];
    c.shape = Shape::new(1.0, 1.0, lean, (-10.0, 0.0), CROW_SCALE, false);
    c
}

/// Chi insegue il gatto in un mondo: il cane, o il corvo sui tetti. Le stesse mosse, disegni diversi.
pub struct Critter {
    pub chase: Vec<Toon>,
    pub flee: Vec<Toon>,
    pub flat: Toon,
    pub splat: Toon,
    pub dazed: [Toon; 2],
    pub shadow: Mask,
    /// Dove girano le stelline, dal punto in terra davanti a lui.
    pub head: (i32, i32),
    /// Quanto sta in aria mentre scappa: l'ombra resta in terra, le righe della corsa salgono con lui.
    pub lift: i32,
}

impl Critter {
    pub fn dog() -> Self {
        Self {
            chase: (0..DOG_FRAMES).map(|i| dog(&dog_run(i as f32 / DOG_FRAMES as f32, true))).collect(),
            flee: (0..DOG_FRAMES).map(|i| dog(&dog_flee(i as f32 / DOG_FRAMES as f32))).collect(),
            flat: dog(&dog_flat()),
            splat: dog(&dog_splat()),
            dazed: [dog(&dog_dazed(-0.06)), dog(&dog_dazed(0.06))],
            shadow: shadow(104, 18),
            head: (14, -84),
            lift: 0,
        }
    }

    pub fn crow() -> Self {
        Self {
            chase: (0..DOG_FRAMES).map(|i| crow(&crow_walk(i as f32 / DOG_FRAMES as f32))).collect(),
            flee: (0..DOG_FRAMES).map(|i| crow(&crow_fly(i as f32 / DOG_FRAMES as f32))).collect(),
            flat: crow(&crow_flat()),
            splat: crow(&crow_splat()),
            dazed: [crow(&crow_dazed(-0.06)), crow(&crow_dazed(0.06))],
            shadow: shadow(84, 16),
            head: (10, -70),
            lift: 34,
        }
    }

    /// Chi insegue nel mondo `world`.
    pub fn of(world: u8) -> Self {
        if world == 1 { Self::crow() } else { Self::dog() }
    }

    /// È il corvo?
    pub fn flies(&self) -> bool {
        self.lift > 0
    }
}

/// Una stellina gialla col contorno, per le teste che girano.
fn star(r: f32) -> Toon {
    let mut s = Sheet::new(40, 40, (20.0, 20.0), Shape::new(1.0, 1.0, 0.0, (0.0, 0.0), 1.0, false));
    let pts: [V; 10] = core::array::from_fn(|i| {
        let a = i as f32 * PI / 5.0 - PI / 2.0;
        let k = if i % 2 == 0 { r } else { r * 0.45 };
        (cosf(a) * k, sinf(a) * k)
    });
    s.blob(((-r, -r), (r, r)), Look { ink: 1.5, shade: r * 0.4, light: r * 0.35, dark: 0.7 }, |q| poly(q, &pts) - 0.8, |_, _| STAR);
    s.done()
}

/// Le righe della corsa, dietro chi scappa: l'origine è dove finiscono, a destra.
fn zoom() -> Toon {
    let mut s = Sheet::new(90, 60, (88.0, 50.0), Shape::new(1.0, 1.0, 0.0, (0.0, 0.0), 1.0, false));
    for (y, l) in [(-38.0, 44.0), (-26.0, 70.0), (-14.0, 54.0), (-4.0, 34.0)] {
        s.line(&[(-l, y), (0.0, y)], (0.4, 2.6), 0.0, Rgb::hex(0xDDE4FF));
    }
    s.done()
}

/// Tutti i personaggi, già disegnati.
pub struct Toons {
    pub run: Vec<Toon>,
    pub rise: Toon,
    pub fall: Toon,
    pub land: Toon,
    pub hurt: Toon,
    pub spin: Vec<Toon>,
    /// Chi insegue: cambia col mondo, insieme allo scenario.
    pub foe: Critter,
    pub star: Toon,
    pub small_star: Toon,
    pub zoom: Toon,
    /// La testa del gatto, per le vite.
    pub head: Toon,
    /// L'ombra morbida sotto i piedi, grande e più piccola per quando si sta in aria.
    pub shadow: [Mask; 4],
}

pub const RUN_FRAMES: usize = 8;
pub const DOG_FRAMES: usize = 6;
pub const SPIN_FRAMES: usize = 6;

fn shadow(w: usize, h: usize) -> Mask {
    Mask::shape(w, h, |x, y| {
        let (u, v) = ((x / w as f32) * 2.0 - 1.0, (y / h as f32) * 2.0 - 1.0);
        let d = (1.0 - (u * u + v * v)).max(0.0);
        d * (0.6 + 0.4 * d)
    })
}

impl Toons {
    pub fn new() -> Self {
        let mut head = Cat::base();
        head.shape = Shape::new(1.0, 1.0, 0.0, (0.0, 0.0), 0.72, false);
        head.look = (0.6, 0.2);
        Self {
            run: (0..RUN_FRAMES).map(|i| cat(&cat_run(i as f32 / RUN_FRAMES as f32), false)).collect(),
            rise: cat(&cat_rise(), false),
            fall: cat(&cat_fall(), false),
            land: cat(&cat_land(), false),
            hurt: cat(&cat_hurt(), false),
            spin: (0..SPIN_FRAMES).map(|i| cat(&cat_spin(i as f32 * TAU / SPIN_FRAMES as f32), false)).collect(),
            foe: Critter::dog(),
            star: star(9.0),
            small_star: star(6.0),
            zoom: zoom(),
            head: cat(&head, true),
            shadow: [shadow(84, 16), shadow(68, 13), shadow(52, 10), shadow(38, 8)],
        }
    }
}

impl Default for Toons {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ogni_disegno_ha_qualcosa_e_il_suo_punto() {
        let t = Toons::new();
        let crow = Critter::crow();
        for f in [&t.foe, &crow] {
            for toon in f.chase.iter().chain(&f.flee).chain([&f.flat, &f.splat, &f.dazed[0], &f.dazed[1]]) {
                assert!(toon.pic.w > 20 && toon.pic.h > 20, "{} x {}", toon.pic.w, toon.pic.h);
                assert!(toon.pic.alpha.contains(&32) && toon.pic.alpha.contains(&0));
            }
        }
        for toon in t.run.iter().chain(&t.spin).chain([&t.rise, &t.fall, &t.land, &t.hurt, &t.head]) {
            assert!(toon.pic.w > 20 && toon.pic.h > 20, "{} x {}", toon.pic.w, toon.pic.h);
            assert!(toon.pic.alpha.contains(&32) && toon.pic.alpha.contains(&0));
        }
        // I piedi del gatto che corre stanno sul fondo del disegno, a un paio di punti.
        for toon in &t.run {
            assert!((toon.pic.h as i32 - toon.ay).abs() <= 3, "{} {}", toon.pic.h, toon.ay);
        }
    }
}

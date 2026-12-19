//! Il lampo dell'apertura: toccata un'icona, la corrente dei circuiti della home salta dall'icona al centro dello schermo,
//! scoppia in un lampo e, se l'app non è ancora pronta, resta lì un nucleo che pulsa con un anello di corrente che gira.
//!
//! Lo si disegna sopra l'ultimo quadro della home, quello a schermo, mentre l'app si carica: ogni quadro rimette i pixel
//! puliti (da una copia) dove il lampo era prima, e accende la luce dove è adesso. La luce si somma al colore sotto, e fra
//! due forme che si coprono vince la più forte: così niente bordi duri e niente punti bruciati.
//!
//! È fatto di poche forme: dischi e anelli si fanno a righe, senza radici per punto; le linee con una tabella della distanza.
//! Colori: il verde e il giallo-bianco della corrente nei circuiti della home (`tear.rs`).

use rusty_math::{cosf, sinf, sqrtf};

/// Un rettangolo di schermo, `x0..x1` e `y0..y1`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Area {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Area {
    pub const EMPTY: Area = Area { x0: 0, y0: 0, x1: 0, y1: 0 };

    pub fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    pub fn union(self, o: Area) -> Area {
        if self.is_empty() {
            return o;
        }
        if o.is_empty() {
            return self;
        }
        Area { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }

    fn around(x: f32, y: f32, r: f32) -> Area {
        let r = r + 2.0;
        Area { x0: (x - r) as i32, y0: (y - r) as i32, x1: (x + r) as i32 + 1, y1: (y + r) as i32 + 1 }
    }

    /// La parte che sta in uno schermo `w` x `h`.
    pub fn clip(self, w: usize, h: usize) -> Area {
        let a = Area { x0: self.x0.max(0), y0: self.y0.max(0), x1: self.x1.min(w as i32), y1: self.y1.min(h as i32) };
        if a.is_empty() { Area::EMPTY } else { a }
    }
}

/// Le tappe, in microsecondi dal tocco.
const MS: u64 = 1000;
const ICON_END: u64 = 170 * MS;
const BOLT_START: u64 = 15 * MS;
/// Quando la punta arriva al centro.
const BOLT_FULL: u64 = 85 * MS;
const BOLT_FADE: u64 = 190 * MS;
const BOLT_END: u64 = 270 * MS;
const BURST_START: u64 = 75 * MS;
const BURST_END: u64 = 400 * MS;
const SHOCK: u64 = 280 * MS;
const PULSE_START: u64 = 380 * MS;
/// Ogni quanto il fulmine cambia forma, mentre trema.
const FLICKER: u64 = 34 * MS;

/// Punti del fulmine: 2^5 + 1, per dividerlo a metà cinque volte.
const POINTS: usize = 33;
const TWIG: usize = 9;
/// Tre forme del fulmine, che si alternano.
const SHAPES: usize = 3;
/// Fin dove arriva l'alone di una linea, in pixel.
const HALO: f32 = 14.0;
/// La tabella della luce di una linea, per distanza al quadrato in quarti di pixel.
const GLOW: usize = (HALO * HALO * 4.0) as usize;
const RING_R: f32 = 54.0;

type P = (f32, f32);

pub struct Bolt {
    from: P,
    r: f32,
    to: P,
    paths: [[P; POINTS]; SHAPES],
    twigs: [[P; TWIG]; SHAPES],
    /// Dove nasce il ramo, lungo il fulmine.
    twig_at: [usize; SHAPES],
    seed: u32,
    /// Quanto si somma a rosso, verde e blu (in unità RGB565) per ogni livello di luce.
    ramp: [[u8; 3]; 256],
    glow: [u8; GLOW],
    /// La luce di un disco per (d/R)² · 256.
    soft: [u8; 257],
}

fn rgb(hex: u32) -> [f32; 3] {
    [(hex >> 16 & 255) as f32 / 255.0, (hex >> 8 & 255) as f32 / 255.0, (hex & 255) as f32 / 255.0]
}

/// Un numero a caso da -1 a 1, sempre lo stesso per gli stessi `a` e `b`.
fn noise(a: u32, b: u32) -> f32 {
    let mut x = a.wrapping_mul(0x9E37_79B9) ^ b.wrapping_mul(0x85EB_CA6B).rotate_left(13);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
}

/// Da 0 a 1 fra `a` e `b`.
fn part(t: u64, a: u64, b: u64) -> f32 {
    if t <= a {
        0.0
    } else if t >= b {
        1.0
    } else {
        (t - a) as f32 / (b - a) as f32
    }
}

/// La linea spezzata da `a` a `b`, divisa a metà e spostata di lato ogni volta un po' meno: il profilo di un fulmine.
fn crack<const N: usize>(a: P, b: P, amp: f32, seed: u32) -> [P; N] {
    let mut p = [a; N];
    p[N - 1] = b;
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = sqrtf(dx * dx + dy * dy).max(1.0);
    let side = (-dy / len, dx / len);
    let (mut step, mut amp, mut k) = (N - 1, amp, 0u32);
    while step > 1 {
        let half = step / 2;
        let mut i = 0;
        while i + step < N {
            let m = ((p[i].0 + p[i + step].0) / 2.0, (p[i].1 + p[i + step].1) / 2.0);
            let off = noise(seed, k) * amp;
            p[i + half] = (m.0 + side.0 * off, m.1 + side.1 * off);
            (i, k) = (i + step, k + 1);
        }
        (step, amp) = (half, amp * 0.5);
    }
    p
}

impl Bolt {
    /// Il lampo da un'icona di centro `from` e raggio `r` al punto `to`. `seed` cambia la forma del fulmine.
    pub fn new(from: (i32, i32), r: i32, to: (i32, i32), seed: u32) -> Self {
        let (from, to, r) = ((from.0 as f32, from.1 as f32), (to.0 as f32, to.1 as f32), r as f32);
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let len = sqrtf(dx * dx + dy * dy).max(1.0);
        let dir = (dx / len, dy / len);
        // Parte dal bordo dell'icona.
        let start = (from.0 + dir.0 * r, from.1 + dir.1 * r);
        let mut paths = [[start; POINTS]; SHAPES];
        let mut twigs = [[start; TWIG]; SHAPES];
        let mut twig_at = [0; SHAPES];
        for s in 0..SHAPES {
            let seed = seed.wrapping_add(s as u32 * 7919);
            paths[s] = crack(start, to, len * 0.2, seed);
            // Un ramo che si stacca a un terzo, verso uno dei due lati, e muore presto.
            let at = 8 + (noise(seed, 99).abs() * 10.0) as usize;
            let turn = (0.45 + 0.35 * noise(seed, 98).abs()) * if noise(seed, 97) > 0.0 { 1.0 } else { -1.0 };
            let (c, sn) = (cosf(turn), sinf(turn));
            let d = (dir.0 * c - dir.1 * sn, dir.0 * sn + dir.1 * c);
            let l = len * (0.18 + 0.1 * noise(seed, 96).abs());
            let o = paths[s][at];
            twigs[s] = crack(o, (o.0 + d.0 * l, o.1 + d.1 * l), l * 0.25, seed ^ 0x5A5A);
            twig_at[s] = at;
        }
        let (green, hot) = (rgb(0x6CCB12), rgb(0xE6FFA0));
        let ramp = core::array::from_fn(|e| {
            let k = e as f32 / 255.0;
            // Prima il verde dei circuiti, poi il giallo caldo, in cima il bianco: ogni canale cresce sempre.
            let c: [f32; 3] = core::array::from_fn(|i| {
                if k < 0.55 {
                    green[i] * k / 0.55
                } else if k < 0.85 {
                    green[i] + (hot[i] - green[i]) * (k - 0.55) / 0.3
                } else {
                    hot[i] + (1.0 - hot[i]) * (k - 0.85) / 0.15
                }
            });
            [(c[0] * 31.0 + 0.5) as u8, (c[1] * 63.0 + 0.5) as u8, (c[2] * 31.0 + 0.5) as u8]
        });
        // Una linea: un filo bianco di quasi due pixel, che scende presto al verde, poi un alone largo che si spegne a HALO.
        const CORE: f32 = 1.7;
        let halo = |d: f32| { let q = (d - CORE) / 3.2; 0.72 / (1.0 + q * q) };
        let edge = halo(HALO);
        let glow = core::array::from_fn(|i| {
            let d = sqrtf(i as f32 / 4.0);
            let v = if d <= CORE { 1.0 } else if d <= CORE + 1.0 { 1.0 + (halo(d) - 1.0) * (d - CORE) } else { halo(d) };
            (((v - edge) / (1.0 - edge)).max(0.0) * 255.0) as u8
        });
        // Un disco: pieno al centro, poi sfuma dolce fino al bordo.
        let soft = core::array::from_fn(|q| {
            let k = 1.0 - q as f32 / 256.0;
            (k * k * 255.0) as u8
        });
        Self { from, r, to, paths, twigs, twig_at, seed, ramp, glow, soft }
    }

    /// Dove arriva il lampo in tutta la sua vita: è la parte dello schermo da copiare prima di cominciare.
    pub fn area(&self) -> Area {
        let mut a = Area::around(self.from.0, self.from.1, self.r + 40.0)
            .union(Area::around(self.to.0, self.to.1, 26.0 + 220.0 + 12.0));
        for s in 0..SHAPES {
            for p in self.paths[s].iter().chain(&self.twigs[s]) {
                a = a.union(Area::around(p.0, p.1, HALO + 12.0));
            }
        }
        a
    }

    /// Dove il quadro del momento `t` (microsecondi dal tocco) accende la luce.
    pub fn reach(&self, t: u64) -> Area {
        let mut a = Area::EMPTY;
        if t < ICON_END {
            a = Area::around(self.from.0, self.from.1, self.r + 40.0);
        }
        if (BOLT_START..BOLT_END).contains(&t) {
            let s = self.shape(t);
            for p in self.paths[s].iter().chain(&self.twigs[s]) {
                a = a.union(Area::around(p.0, p.1, HALO + 12.0));
            }
        }
        if (BURST_START..BURST_END).contains(&t) {
            let (r, _) = self.burst(t);
            a = a.union(Area::around(self.to.0, self.to.1, r.max(self.shock(t).0 + 12.0)));
        }
        if t >= PULSE_START {
            a = a.union(Area::around(self.to.0, self.to.1, 72.0).union(Area::around(self.to.0, self.to.1, RING_R + HALO + 4.0)));
        }
        a
    }

    fn shape(&self, t: u64) -> usize {
        if t < BOLT_FULL { 0 } else { ((t - BOLT_FULL) / FLICKER) as usize % SHAPES }
    }

    /// Il raggio dello scoppio e la sua forza (0..1).
    fn burst(&self, t: u64) -> (f32, f32) {
        let k = part(t, BURST_START, BURST_START + 170 * MS);
        let r = 26.0 + 120.0 * (1.0 - (1.0 - k) * (1.0 - k));
        let f = if t < BURST_START + 25 * MS {
            part(t, BURST_START, BURST_START + 25 * MS)
        } else {
            let d = 1.0 - part(t, BURST_START + 25 * MS, BURST_END);
            d * d
        };
        (r, f)
    }

    /// L'onda che si allarga dallo scoppio: raggio e forza.
    fn shock(&self, t: u64) -> (f32, f32) {
        let k = part(t, BURST_START, BURST_START + SHOCK);
        (26.0 + 220.0 * k, if k >= 1.0 { 0.0 } else { 1.0 - k })
    }

    /// Il quadro del momento `t` (microsecondi dal tocco) in `out`, uno schermo intero largo `width`, solo nelle righe `rows`.
    ///
    /// La luce si accumula prima in `glow`, un byte per pixel delle righe `rows` (largo `width`, tutto a zero, e così lo
    /// lascia): ogni figura vi tiene la luce più forte. Poi una passata sola per riga: rimette i pixel di `clean` nei tratti
    /// `before` (dove la luce era nel quadro prima) e scrive pulito più luce nei tratti accesi, che ricorda in `now`. È lo
    /// stesso che sommare ogni figura al pixel pulito e tenere la più chiara, perché la rampa cresce in ogni canale; ma
    /// `out` e `clean`, che stanno nella PSRAM lenta, si toccano una volta per pixel, e `glow` può stare nella RAM veloce.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(&self, t: u64, out: &mut [u16], clean: &[u16], width: usize, rows: core::ops::Range<i32>, before: &[Row], now: &mut [Row], glow: &mut [u8]) {
        let height = out.len() / width;
        let (top, bottom) = (rows.start.max(0), rows.end.min(height as i32));
        if top >= bottom {
            return;
        }
        for row in &mut now[top as usize..bottom as usize] {
            *row = [[0; 2]; SPANS];
        }
        self.shine(t, width, top..bottom, now, glow);
        self.settle(out, clean, width, top..bottom, before, now, glow);
    }

    /// La prima metà di [`paint`](Self::paint): la luce del quadro in `glow`, e i tratti accesi in `now`.
    pub fn shine(&self, t: u64, width: usize, rows: core::ops::Range<i32>, now: &mut [Row], glow: &mut [u8]) {
        let (top, bottom) = (rows.start, rows.end);
        let mut c = Canvas { glow: &mut glow[..(bottom - top) as usize * width], width, top, bottom, lit: now };
        self.shapes(t, &mut c);
    }

    /// La seconda metà di [`paint`](Self::paint): pulito più luce in `out`, e `glow` di nuovo a zero.
    #[allow(clippy::too_many_arguments)]
    pub fn settle(&self, out: &mut [u16], clean: &[u16], width: usize, rows: core::ops::Range<i32>, before: &[Row], now: &[Row], glow: &mut [u8]) {
        let (top, bottom) = (rows.start, rows.end);
        let c = Canvas2 { glow, lit: now };
        for y in top..bottom {
            let (row, band) = (y as usize * width, (y - top) as usize * width);
            // Dove la luce c'era e ora non c'è più, il pixel pulito; dove c'è, pulito più luce. Una scrittura per pixel.
            for &[a, b] in &before[y as usize] {
                let mut x = a;
                while x < b {
                    match c.lit[y as usize].iter().filter(|s| s[0] < s[1] && s[1] > x && s[0] < b).min_by_key(|s| s[0]) {
                        Some(s) if s[0] <= x => x = s[1],
                        next => {
                            let to = next.map_or(b, |s| s[0]);
                            out[row + x as usize..row + to as usize].copy_from_slice(&clean[row + x as usize..row + to as usize]);
                            x = to;
                        }
                    }
                }
            }
            for &[a, b] in &c.lit[y as usize] {
                for x in a as usize..b as usize {
                    let g = core::mem::take(&mut c.glow[band + x]);
                    let i = row + x;
                    out[i] = if g == 0 { clean[i] } else { brighten(clean[i], self.ramp[g as usize]) };
                }
            }
        }
    }

    /// Le figure del momento `t`, come luce in `c`.
    fn shapes(&self, t: u64, c: &mut Canvas) {
        let c = &mut *c;

        // L'icona si accende, e un anello parte dal suo bordo.
        if t < ICON_END {
            let k = part(t, 0, ICON_END);
            let wash = 1.0 - part(t, 0, 120 * MS);
            self.disc(c, self.from, self.r, wash * 0.75);
            c.ring(self.from, self.r + 4.0 + 30.0 * k, 7.0, (1.0 - k) * (1.0 - k));
        }

        // Il fulmine: la punta corre fino al centro, poi trema cambiando forma, e si spegne.
        if (BOLT_START..BOLT_END).contains(&t) {
            let s = self.shape(t);
            let f = part(t, BOLT_START, BOLT_FULL);
            let fade = 1.0 - part(t, BOLT_FADE, BOLT_END);
            let shiver = if t < BOLT_FULL { 1.0 } else { 0.8 + 0.2 * noise(self.seed, (t / FLICKER) as u32).abs() };
            let strength = fade * shiver;
            let reach = (f * (POINTS - 1) as f32) as usize;
            let path = &self.paths[s];
            for i in 0..reach.min(POINTS - 1) {
                self.line(c, path[i], path[i + 1], strength);
            }
            if reach < POINTS - 1 {
                // La punta, ancora per strada, brilla di più.
                let tip = path[reach];
                self.disc(c, tip, 11.0, 0.9);
            }
            if reach > self.twig_at[s] {
                let twig = &self.twigs[s];
                let grown = ((reach - self.twig_at[s]) * 2).min(TWIG - 1);
                for i in 0..grown {
                    self.line(c, twig[i], twig[i + 1], strength * 0.6);
                }
            }
        }

        // Lo scoppio al centro, con l'onda che si allarga.
        if (BURST_START..BURST_END).contains(&t) {
            let (r, f) = self.burst(t);
            self.disc(c, self.to, r, f * 0.8);
            // Il cuore dello scoppio, bianco.
            self.disc(c, self.to, 18.0 + r * 0.25, f);
            let (sr, sf) = self.shock(t);
            if sf > 0.0 {
                c.ring(self.to, sr, 10.0, sf * 0.8);
            }
        }

        // Finché l'app non arriva: il nucleo che respira e l'anello di corrente che gira.
        if t >= PULSE_START {
            let a = part(t, PULSE_START, PULSE_START + 220 * MS);
            let secs = (t - PULSE_START) as f32 / 1e6;
            let breath = 0.5 + 0.5 * sinf(secs * core::f32::consts::TAU * 1.1);
            self.disc(c, self.to, 70.0, a * (0.34 + 0.12 * breath));
            self.disc(c, self.to, 26.0 + 5.0 * breath, a);
            // La pista dove corre la corrente, appena accesa.
            c.ring(self.to, RING_R, 2.5, a * 0.22);
            let spin = secs * core::f32::consts::TAU * 0.9;
            // La forma della scossa cambia ogni due quadri.
            let jolt = (t / (33 * MS)) as u32;
            for arc in 0..3u32 {
                let base = spin + arc as f32 * core::f32::consts::TAU / 3.0;
                let at = |j: u32| {
                    let ang = base - j as f32 * 0.11;
                    let rr = RING_R + 1.6 * noise(self.seed ^ jolt, arc * 16 + j);
                    (self.to.0 + cosf(ang) * rr, self.to.1 + sinf(ang) * rr)
                };
                // Dalla testa, la più chiara, alla coda che si spegne: quattro corde, che dal cerchio si scostano meno di
                // un pixel, con la luce che sfuma lungo ognuna.
                let f = |j: u32| {
                    let k = 1.0 - j as f32 / 12.0;
                    a * k * (0.55 + 0.45 * k)
                };
                for j in (0..12u32).step_by(3) {
                    self.fade(c, at(j), at(j + 3), f(j), f(j + 3));
                }
            }
        }
    }

    /// Un disco di luce che sfuma verso il bordo, forte `f` (0..1). La distanza al quadrato si porta alla tabella con un
    /// prodotto intero: niente virgola mobile per pixel.
    fn disc(&self, c: &mut Canvas, at: P, r: f32, f: f32) {
        let f = (f.clamp(0.0, 1.0) * 256.0) as u32;
        if f == 0 || r < 1.0 {
            return;
        }
        let (cx, cy) = (at.0 as i32, at.1 as i32);
        let ri = r as i32;
        // d² · scale >> 16 va da 0 a 256; d² ≤ r², quindi il prodotto sta sotto 2^24.
        let scale = (256.0 * 65536.0 / (r * r)) as u32;
        for dy in (-ri).max(c.top - cy)..=ri.min(c.bottom - 1 - cy) {
            let span = sqrtf((r * r - (dy * dy) as f32).max(0.0)) as i32;
            let Some((x0, row)) = c.span(cy + dy, cx - span, cx + span + 1) else { continue };
            let dy2 = (dy * dy) as u32;
            let mut dx = x0 - cx;
            for g in row {
                let q = ((dx * dx) as u32 + dy2) * scale >> 16;
                *g = (*g).max((self.soft[q.min(256) as usize] as u32 * f >> 8).min(255) as u8);
                dx += 1;
            }
        }
    }

    /// Una linea di corrente da `a` a `b`: un filo pieno con l'alone, forte `f`.
    fn line(&self, c: &mut Canvas, a: P, b: P, f: f32) {
        self.fade(c, a, b, f, f);
    }

    /// Una linea di corrente da `a` a `b` che passa dalla forza `fa` a `fb`.
    ///
    /// In ogni riga si visitano solo i pixel dentro l'alone: la capsula (un rettangolo con due mezzi dischi) taglia la riga
    /// in un tratto solo, perché è convessa, e lo si trova con due radici e qualche divisione invece di scorrere tutto il
    /// rettangolo che la contiene.
    fn fade(&self, c: &mut Canvas, a: P, b: P, fa: f32, fb: f32) {
        let (fa, fb) = (fa.clamp(0.0, 1.0) * 256.0, fb.clamp(0.0, 1.0) * 256.0);
        if fa < 1.0 && fb < 1.0 {
            return;
        }
        let (y0, y1) = (((a.1.min(b.1) - HALO) as i32).max(c.top), ((a.1.max(b.1) + HALO) as i32 + 1).min(c.bottom));
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let len2 = (ex * ex + ey * ey).max(1e-3);
        let (inv, reach) = (1.0 / len2, HALO * sqrtf(len2));
        let df = fb - fa;
        for y in y0..y1 {
            let py = y as f32 - a.1;
            let (lo, hi) = capsule_row(py, b.1 - a.1, ex, ey, len2, reach);
            if lo > hi {
                continue;
            }
            let Some((x0, row)) = c.span(y, (a.0 + lo) as i32, (a.0 + hi) as i32 + 2) else { continue };
            let mut px = x0 as f32 - a.0;
            for g in row {
                let k = ((px * ex + py * ey) * inv).clamp(0.0, 1.0);
                let (dx, dy) = (px - ex * k, py - ey * k);
                let i = ((dx * dx + dy * dy) * 4.0) as usize;
                if i < GLOW {
                    *g = (*g).max((self.glow[i] as u32 * (fa + df * k) as u32 >> 8).min(255) as u8);
                }
                px += 1.0;
            }
        }
    }
}

/// Dove la riga `py` (misurata da `a`) taglia la capsula di raggio `HALO` intorno al tratto da `a` ad `a + (ex, ey)`, in x
/// da `a`; `by` è `ey`. `reach` è `HALO` per la lunghezza del tratto. Vuoto se `lo > hi`.
fn capsule_row(py: f32, by: f32, ex: f32, ey: f32, len2: f32, reach: f32) -> (f32, f32) {
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    let r2 = HALO * HALO;
    // I due dischi alle punte.
    for (cx, cy) in [(0.0, 0.0), (ex, by)] {
        let d = py - cy;
        if d * d < r2 {
            let w = sqrtf(r2 - d * d);
            (lo, hi) = (lo.min(cx - w), hi.max(cx + w));
        }
    }
    // Il rettangolo: la proiezione sul tratto fra 0 e la lunghezza, e la distanza dalla retta entro l'alone.
    let (mut a, mut b) = (f32::MIN, f32::MAX);
    let mut keep = |m: f32, q: f32, from: f32, to: f32| {
        // Vale from <= m x + q <= to.
        if m.abs() < 1e-6 {
            if q < from || q > to {
                (a, b) = (1.0, 0.0);
            }
        } else {
            let (u, v) = ((from - q) / m, (to - q) / m);
            (a, b) = (a.max(u.min(v)), b.min(u.max(v)));
        }
    };
    keep(ex, py * ey, 0.0, len2);
    keep(-ey, py * ex, -reach, reach);
    if a <= b {
        (lo, hi) = (lo.min(a), hi.max(b));
    }
    (lo, hi)
}

/// Quanti tratti per riga ricorda il lampo: un anello ne vuole due, e il fulmine che lo attraversa un terzo. Se ne servono di
/// più, i due più vicini diventano uno.
pub const SPANS: usize = 4;
/// I tratti accesi di una riga, `[inizio, fine)` in pixel; uno vuoto ha inizio uguale alla fine.
pub type Row = [[u16; 2]; SPANS];

/// Rimette i pixel di `clean` nei tratti `lit`, solo nelle righe `rows`.
pub fn erase(out: &mut [u16], clean: &[u16], width: usize, rows: core::ops::Range<i32>, lit: &[Row]) {
    let rows = rows.start.max(0) as usize..(rows.end.max(0) as usize).min(lit.len());
    for y in rows {
        for &[a, b] in &lit[y] {
            if a < b {
                let (a, b) = (y * width + a as usize, y * width + b as usize);
                out[a..b].copy_from_slice(&clean[a..b]);
            }
        }
    }
}

/// Aggiunge il tratto `[a, b)` a una riga: si unisce a quelli che tocca, e se i posti sono finiti al più vicino.
fn add(row: &mut Row, a: u16, b: u16) {
    let (mut a, mut b) = (a, b);
    if a >= b {
        return;
    }
    loop {
        let mut merged = false;
        for s in row.iter_mut() {
            if s[0] < s[1] && s[0] <= b && a <= s[1] {
                (a, b) = (a.min(s[0]), b.max(s[1]));
                *s = [0; 2];
                merged = true;
            }
        }
        if !merged {
            break;
        }
    }
    if let Some(s) = row.iter_mut().find(|s| s[0] >= s[1]) {
        *s = [a, b];
        return;
    }
    let gap = |s: &[u16; 2]| if s[1] < a { a - s[1] } else { s[0].saturating_sub(b) };
    let near = row.iter_mut().min_by_key(|s| gap(s)).expect("SPANS > 0");
    *near = [near[0].min(a), near[1].max(b)];
}

/// Il pixel `c` con in più la luce `add` (rosso, verde, blu nei bit del 565), senza traboccare.
#[inline(always)]
fn brighten(c: u16, add: [u8; 3]) -> u16 {
    let c = c as u32;
    let r = ((c >> 11) + add[0] as u32).min(31);
    let g = ((c >> 5 & 63) + add[1] as u32).min(63);
    let b = ((c & 31) + add[2] as u32).min(31);
    (r << 11 | g << 5 | b) as u16
}

/// La luce di un quadro, da posare sullo schermo.
struct Canvas2<'a> {
    glow: &'a mut [u8],
    lit: &'a [Row],
}

/// Dove si accumula la luce di un quadro, con i tratti accesi.
struct Canvas<'a> {
    /// Un byte per pixel delle righe `top..bottom`.
    glow: &'a mut [u8],
    width: usize,
    /// Le righe da disegnare: le altre non si toccano.
    top: i32,
    bottom: i32,
    lit: &'a mut [Row],
}

impl Canvas<'_> {
    /// La luce dei pixel da `from` a `to` (escluso) della riga `y`, tagliati allo schermo, col primo x; e il tratto si
    /// ricorda come acceso. Niente se la riga non è da disegnare o il tratto è fuori.
    #[inline(always)]
    fn span(&mut self, y: i32, from: i32, to: i32) -> Option<(i32, &mut [u8])> {
        let (from, to) = (from.max(0), to.min(self.width as i32));
        if from >= to || y < self.top || y >= self.bottom {
            return None;
        }
        add(&mut self.lit[y as usize], from as u16, to as u16);
        let row = (y - self.top) as usize * self.width;
        Some((from, &mut self.glow[row + from as usize..row + to as usize]))
    }

    /// Un anello di raggio `r`, spesso `thick` per lato, forte `f`. La distanza dal cerchio è (d² - r²) / 2r: senza radici.
    fn ring(&mut self, at: P, r: f32, thick: f32, f: f32) {
        let f = f.clamp(0.0, 1.0) * 255.0;
        if f < 1.0 {
            return;
        }
        let (cx, cy) = (at.0 as i32, at.1 as i32);
        let outer = (r + thick) as i32 + 1;
        let inner = (r - thick).max(0.0);
        let (half, unit) = (1.0 / (2.0 * r.max(1.0)), 1.0 / thick);
        for dy in (-outer).max(self.top - cy)..=outer.min(self.bottom - 1 - cy) {
            let y = cy + dy;
            let dy2 = (dy * dy) as f32;
            let far = sqrtf(((outer * outer) as f32 - dy2).max(0.0)) as i32;
            // Dentro il cerchio interno non c'è niente da accendere: a sinistra e a destra, due tratti.
            let near = if dy2 < inner * inner { sqrtf(inner * inner - dy2) as i32 } else { 0 };
            let halves = if near > 0 { [(-far, 1 - near), (near, far + 1)] } else { [(-far, far + 1), (0, 0)] };
            for (a, b) in halves {
                let Some((x0, row)) = self.span(y, cx + a, cx + b) else { continue };
                let mut dx = (x0 - cx) as f32;
                for g in row {
                    let k = 1.0 - ((dx * dx + dy2 - r * r) * half).abs() * unit;
                    if k > 0.0 {
                        *g = (*g).max((f * k * k) as u8);
                    }
                    dx += 1.0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec;

    #[test]
    fn rimette_tutto_com_era() {
        let (w, h) = (1024usize, 600usize);
        let clean: std::vec::Vec<u16> = (0..w * h).map(|i| (i * 7919 % 65536) as u16).collect();
        let mut out = clean.clone();
        let bolt = Bolt::new((880, 300), 70, (512, 300), 7);
        let whole = bolt.area();
        let (mut before, mut now) = (vec![[[0u16; 2]; SPANS]; h], vec![[[0u16; 2]; SPANS]; h]);
        let mut glow = vec![0u8; w * h];
        for t in (0..1_200_000u64).step_by(16_667) {
            let reach = bolt.reach(t);
            bolt.paint(t, &mut out, &clean, w, 0..h as i32, &before, &mut now, &mut glow);
            assert!(glow.iter().all(|&g| g == 0), "la luce resta nel buffer");
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    let lit = now[y].iter().any(|s| (s[0] as usize..s[1] as usize).contains(&x));
                    // Ogni pixel cambiato è in un tratto ricordato, e dentro a ciò che il quadro dice di toccare.
                    assert!(lit || out[i] == clean[i], "t {t}: ({x}, {y}) cambiato e non ricordato");
                    let (x, y) = (x as i32, y as i32);
                    assert!(!lit || (x >= reach.x0 && x < reach.x1 && y >= reach.y0 && y < reach.y1));
                    assert!(!lit || (x >= whole.x0 && x < whole.x1 && y >= whole.y0 && y < whole.y1));
                }
            }
            core::mem::swap(&mut before, &mut now);
        }
        // A fasce di 40 righe viene lo stesso quadro che tutto insieme.
        let (mut bands, mut lit_bands) = (out.clone(), now.clone());
        for y in (0..h as i32).step_by(40) {
            bolt.paint(900_000, &mut bands, &clean, w, y..y + 40, &before, &mut lit_bands, &mut glow);
        }
        bolt.paint(900_000, &mut out, &clean, w, 0..h as i32, &before, &mut now, &mut glow);
        assert!(bands == out && lit_bands == now);
        // Tolti i tratti dell'ultimo quadro, lo schermo è quello di prima, pixel per pixel.
        erase(&mut out, &clean, w, 0..h as i32, &now);
        assert!(out == clean);
    }

    #[test]
    fn la_capsula_non_perde_pixel() {
        let (w, h) = (200usize, 120usize);
        let bolt = Bolt::new((150, 60), 20, (60, 60), 3);
        let mut seed = 12345u32;
        let mut rnd = |n: f32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 8) as f32 / (1u32 << 24) as f32 * n
        };
        for _ in 0..1000 {
            let (a, b) = ((rnd(220.0) - 10.0, rnd(140.0) - 10.0), (rnd(220.0) - 10.0, rnd(140.0) - 10.0));
            let b = if rnd(1.0) < 0.2 { (a.0 + rnd(3.0), a.1) } else { b };
            let (mut fast, mut lit) = (vec![0u8; w * h], vec![[[0u16; 2]; SPANS]; h]);
            let mut c = Canvas { glow: &mut fast, width: w, top: 0, bottom: h as i32, lit: &mut lit };
            bolt.fade(&mut c, a, b, 1.0, 0.3);
            // Lo stesso, pixel per pixel su tutto lo schermo.
            let mut slow = vec![0u8; w * h];
            let (ex, ey) = (b.0 - a.0, b.1 - a.1);
            let inv = 1.0 / (ex * ex + ey * ey).max(1e-3);
            for y in 0..h {
                for x in 0..w {
                    let (px, py) = (x as f32 - a.0, y as f32 - a.1);
                    let k = ((px * ex + py * ey) * inv).clamp(0.0, 1.0);
                    let (dx, dy) = (px - ex * k, py - ey * k);
                    let i = ((dx * dx + dy * dy) * 4.0) as usize;
                    if i < GLOW {
                        slow[y * w + x] = (bolt.glow[i] as u32 * (256.0 + (76.8 - 256.0) * k) as u32 >> 8).min(255) as u8;
                    }
                }
            }
            assert!(fast == slow, "tratto {a:?} {b:?}");
        }
    }

    #[test]
    fn i_tratti_si_uniscono() {
        let mut row = [[0u16; 2]; SPANS];
        add(&mut row, 10, 20);
        add(&mut row, 15, 30);
        add(&mut row, 100, 110);
        assert_eq!(row.iter().filter(|s| s[0] < s[1]).count(), 2);
        for k in 0..6u16 {
            add(&mut row, 200 + k * 50, 210 + k * 50);
        }
        // Mai più di SPANS, e ogni pixel aggiunto resta coperto.
        for x in [10u16, 29, 100, 109, 200, 459] {
            assert!(row.iter().any(|s| s[0] <= x && x < s[1]), "{x} perso");
        }
    }

    #[test]
    fn la_luce_cresce_in_ogni_canale() {
        let b = Bolt::new((100, 100), 40, (500, 300), 1);
        for e in 1..256 {
            for c in 0..3 {
                assert!(b.ramp[e][c] >= b.ramp[e - 1][c]);
            }
        }
        assert_eq!(b.ramp[255], [31, 63, 31]);
    }
}

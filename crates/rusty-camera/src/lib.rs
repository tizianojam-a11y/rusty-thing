//! La camera, la parte che decide. L'hardware misura ogni quadro (luce in 25 riquadri, somma dei punti
//! quasi grigi); qui si scelgono esposizione, guadagni, bianco e correzione dei colori del prossimo.
//!
//! Numeri interi e nessun registro: si prova tutto sul PC.

#![no_std]

mod tuning;
pub use tuning::{LIGHTS, Light};

/// Estremo dei cursori, nei due versi.
pub const LOOK_MAX: i8 = 10;

/// Come l'utente vuole l'immagine: zero è la regolazione di partenza.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Look {
    /// Più chiara o più scura: cinque passi raddoppiano la luce.
    pub light: i8,
    pub contrast: i8,
    pub color: i8,
    /// Più calda o più fredda.
    pub warmth: i8,
    /// Immagine così com'è, invece che allo specchio.
    pub straight: bool,
}

impl Look {
    pub fn to_bytes(self) -> [u8; 5] {
        [self.light as u8, self.contrast as u8, self.color as u8, self.warmth as u8, self.straight as u8]
    }

    /// Byte qualunque danno sempre valori nei limiti.
    pub fn from_bytes(b: [u8; 5]) -> Self {
        let v = |i: usize| (b[i] as i8).clamp(-LOOK_MAX, LOOK_MAX);
        Self { light: v(0), contrast: v(1), color: v(2), warmth: v(3), straight: b[4] == 1 }
    }

    /// Contrasto e colore per il blocco finale: 128 è com'era.
    pub fn strength(&self) -> (u8, u8) {
        let f = |v: i8, step: i32| (128 + v as i32 * step) as u8;
        (f(self.contrast, 6), f(self.color, 10))
    }
}

/// Ciò che l'hardware ha misurato su un quadro.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reading {
    /// Luce media di 5 × 5 riquadri, prima della curva finale.
    pub light: [u8; 25],
    /// Punti quasi grigi, e la somma dei loro colori prima di ogni correzione.
    pub white: u32,
    pub sums: [u32; 3],
}

/// I limiti del sensore.
#[derive(Clone, Copy, Debug)]
pub struct Sensor {
    /// Nanosecondi di una riga.
    pub line_ns: u32,
    pub lines_min: u16,
    /// Il massimo a quadri pieni, e quello che si può chiedere rallentandoli.
    pub lines_max: u16,
    pub lines_slow: u16,
    /// Guadagno analogico massimo in sedicesimi, digitale in millesimi e ventiquattro.
    pub analog_max: u16,
    pub digital_max: u16,
}

/// Le regolazioni per il prossimo quadro.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Plan {
    /// Oltre `lines_max` il quadro si allunga.
    pub lines: u16,
    /// Sedicesimi: 16 è 1x.
    pub analog: u8,
    /// Millesimi e ventiquattro: 1024 è 1x.
    pub digital: u16,
    /// Guadagni di rosso, verde e blu in duecentocinquantaseiesimi.
    pub gains: [u16; 3],
    pub matrix: [[i16; 3]; 3],
    /// La temperatura stimata della luce, in kelvin.
    pub temperature: u16,
}

/// La luce media che si cerca: un grigio al 18%, su 255.
const TARGET: i32 = 46;
/// Quanto pesa ogni riquadro: al centro c'è di solito ciò che si guarda.
const WEIGHT: [i32; 25] = [1, 1, 2, 1, 1, 1, 3, 4, 3, 1, 2, 4, 6, 4, 2, 1, 3, 4, 3, 1, 1, 1, 2, 1, 1];
/// Le lampade lampeggiano 100 volte al secondo: esporre per un multiplo evita le righe che scorrono.
const FLICKER_NS: u32 = 10_000_000;
/// Oltre questo guadagno, in sedicesimi, conviene rallentare i quadri: 15 puliti al secondo si
/// guardano meglio di 30 pieni di rumore.
const NOISY: i64 = 8 * 16;
/// Meno punti grigi di così non dicono niente sul bianco.
const WHITE_MIN: u32 = 1_000;

/// Esposizione e bianco automatici.
pub struct Auto {
    sensor: Sensor,
    /// Righe per guadagno, in sedicesimi: tutta la luce raccolta.
    amount: i64,
    /// Come si vede ora il bianco: rosso e blu per 1024 di verde.
    white: (i32, i32),
}

impl Auto {
    pub fn new(sensor: Sensor) -> Self {
        // Una via di mezzo fra sole e stanza: da qui si arriva ovunque in pochi passi.
        Self { sensor, amount: sensor.lines_max as i64 * 16, white: LIGHTS[4].white }
    }

    /// Guarda un quadro e decide il prossimo. Va chiamata quando il quadro ha già dentro le ultime
    /// regolazioni, altrimenti corregge due volte la stessa cosa.
    pub fn step(&mut self, r: &Reading, look: &Look) -> Plan {
        self.expose(r, look);
        self.balance(r);
        self.plan(look)
    }

    fn expose(&mut self, r: &Reading, look: &Look) {
        let total: i32 = WEIGHT.iter().sum();
        let mean = (r.light.iter().zip(WEIGHT).map(|(&l, w)| l as i32 * w).sum::<i32>() * 16 / total).max(4);
        let goal = TARGET * 16 * power(look.light) / 256;
        // Ciò che è bruciato non dice quanto: oltre un quarto o quattro volte si va a tentoni.
        let ratio = (goal * 256 / mean).clamp(64, 1024);
        // Entro il 6% va bene così: inseguirlo farebbe pulsare l'immagine.
        if (ratio - 256).abs() > 15 {
            self.amount = self.amount * (256 + ratio) as i64 / 512;
        }
        let s = &self.sensor;
        self.amount = self.amount.clamp(s.lines_min as i64 * 16, s.lines_slow as i64 * s.analog_max as i64 * s.digital_max as i64 / 1024);
    }

    fn balance(&mut self, r: &Reading) {
        let [red, green, blue] = r.sums.map(|s| s as i64);
        if r.white < WHITE_MIN || green == 0 {
            return;
        }
        let part = |c: i64| (c * 1024 / green).min(4095) as i32;
        let (rg, bg) = (part(red), part(blue));
        // Un quarto della strada per volta, arrotondato lontano da zero così ci arriva.
        let ease = |from: i32, to: i32| from + (to - from + 3 * (to - from).signum()) / 4;
        self.white = (ease(self.white.0, rg), ease(self.white.1, bg));
    }

    fn plan(&self, look: &Look) -> Plan {
        let s = &self.sensor;
        let beats = |n: i64| n * FLICKER_NS as i64 / s.line_ns as i64;
        let most = |lines: u16| lines as i64 * s.line_ns as i64 / FLICKER_NS as i64;
        let wanted = (self.amount / 16).max(s.lines_min as i64);
        // Prima il tempo, finché il quadro è pieno; poi il guadagno, finché è pulito; poi altro tempo.
        let full = (wanted * s.line_ns as i64 / FLICKER_NS as i64).min(most(s.lines_max));
        let lines = match full {
            0 => wanted.min(beats(1)),
            n if self.amount <= beats(n) * NOISY => beats(n),
            n => (n..=most(s.lines_slow)).find(|&n| self.amount <= beats(n) * NOISY).map_or(beats(most(s.lines_slow)), beats),
        };
        let gain = (self.amount * 1024 / (lines * 16)).max(1024);
        let analog = (gain / 64).clamp(16, s.analog_max as i64);
        let digital = (gain * 16 / analog).clamp(1024, s.digital_max as i64);

        let (i, t) = nearest(self.white);
        let (a, b) = (&LIGHTS[i], &LIGHTS[i + 1]);
        let mix = |a: i32, b: i32| a + (b - a) * t / 256;
        let line = (mix(a.white.0, b.white.0), mix(a.white.1, b.white.1));
        // A metà fra ciò che si vede e una luce vera: una parete verde non deve diventare grigia.
        let white = ((self.white.0 + line.0) / 2, (self.white.1 + line.1) / 2);
        let warm = look.warmth as i32 * 6;
        let gains = [256 * 1024 / white.0.max(128) * (256 + warm) / 256, 256, 256 * 1024 / white.1.max(128) * (256 - warm) / 256];
        // Più si amplifica, più la correzione moltiplica il rumore: oltre 4x si ammorbidisce, fino a
        // metà. Quella di fabbrica non lo fa, e con luce calda porta il blu a 4,7 volte.
        let soft = 256 - ((gain as i32 - 4096) / 96).clamp(0, 128);
        let matrix = core::array::from_fn(|y| {
            core::array::from_fn(|x| {
                let one = if x == y { 256 } else { 0 };
                (one + (mix(a.matrix[y][x], b.matrix[y][x]) - one) * soft / 256) as i16
            })
        });
        Plan {
            lines: lines as u16,
            analog: analog as u8,
            digital: digital as u16,
            gains: gains.map(|g| g.clamp(256, 4095) as u16),
            matrix,
            temperature: mix(a.temperature as i32, b.temperature as i32) as u16,
        }
    }
}

/// Due alla `v / 5`, in duecentocinquantaseiesimi.
fn power(v: i8) -> i32 {
    const FIFTH: [i32; 5] = [256, 294, 338, 388, 446];
    let v = v.clamp(-LOOK_MAX, LOOK_MAX) as i32;
    let f = FIFTH[v.rem_euclid(5) as usize];
    match v.div_euclid(5) {
        n @ 0.. => f << n,
        n => f >> -n,
    }
}

/// Il tratto della linea delle luci più vicino a questo bianco, e a che punto (256 è la sua fine).
fn nearest(white: (i32, i32)) -> (usize, i32) {
    let mut best = (i32::MAX, 0, 0);
    for (i, pair) in LIGHTS.windows(2).enumerate() {
        let (a, b) = (pair[0].white, pair[1].white);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let (px, py) = (white.0 - a.0, white.1 - a.1);
        let t = ((px * dx + py * dy) * 256 / (dx * dx + dy * dy).max(1)).clamp(0, 256);
        let (ex, ey) = (px - dx * t / 256, py - dy * t / 256);
        let far = ex * ex + ey * ey;
        if far < best.0 {
            best = (far, i, t);
        }
    }
    (best.1, best.2)
}

/// La curva finale: 16 punti, ognuno con la distanza dal precedente (come potenza di due) e il valore.
/// È quella della televisione (BT.709): rispetto a sRGB alza meno le ombre, dove sta il rumore.
pub const CURVE: [(u8, u8); 16] = [
    (1, 9), (1, 18), (2, 34), (3, 55), (3, 71), (3, 85), (4, 107), (4, 125),
    (4, 141), (4, 155), (4, 168), (4, 180), (5, 202), (5, 221), (5, 239), (5, 255),
];

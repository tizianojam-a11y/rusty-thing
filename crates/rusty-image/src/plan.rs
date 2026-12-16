//! Ciò che il decodificatore JPEG del chip vuole sapere prima di cominciare.
//!
//! Legge da solo i dati compressi, ma dimensioni e tabelle gliele deve dare il programma. Qui si leggono dall'inizio del
//! file, senza fidarsi di niente, e si preparano come le vogliono i registri (`jpeg_hal.c` e `jpeg_ll.h` di ESP-IDF 5.5).
//! Lo fa l'app: il sistema riceve solo le misure e le tabelle ([`call::JPEG`](rusty_abi::call::JPEG)).

use crate::jpeg::{ZIGZAG, turn};
use rusty_abi::{
    Span,
    jpeg::{Codes, FULL, GRAY, HALF, MOST, Part, Plan, QUARTER},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    /// Le intestazioni continuano oltre i byte dati.
    Short,
    /// Il chip non lo sa leggere, o è rovinato.
    Never,
}

/// Un JPEG che il chip sa sciogliere.
pub struct Ready {
    /// Mancano `data` e `bands`, che sa solo chi ha la memoria.
    pub plan: Plan,
    /// Dove comincia ciò che il chip legge da solo: il segno SOS.
    pub scan: usize,
    /// Com'era girata la macchina fotografica, da 1 a 8.
    pub turn: u8,
}

const NO_CODES: Codes = Codes { total: [0; 16], least: [0xFFFF; 16], values: [0; 256] };

/// `None` se i codici non stanno nelle loro lunghezze.
fn codes_of(counts: &[u8; 16], values: &[u8]) -> Option<Codes> {
    let mut c = NO_CODES;
    c.values.get_mut(..values.len())?.copy_from_slice(values);
    let (mut code, mut total) = (0u32, 0u16);
    for (i, n) in counts.iter().enumerate() {
        code <<= 1;
        if *n > 0 {
            c.least[i] = u16::try_from(code << (15 - i)).ok()?;
            code += u32::from(*n);
            if code > 2 << i {
                return None;
            }
        }
        total += u16::from(*n);
        c.total[i] = total;
    }
    Some(c)
}

impl Ready {
    /// Solo JPEG normali a 8 bit, in grigio o con i colori di sempre, in una passata. `data` è il file dall'inizio: basta
    /// che ci siano le intestazioni.
    pub fn new(data: &[u8]) -> Result<Self, Refusal> {
        use Refusal::{Never, Short};
        if data.get(..2).ok_or(Short)? != [0xFF, 0xD8] {
            return Err(Never);
        }
        let mut plan = Plan {
            data: Span::default(),
            bands: Span::default(),
            width: 0,
            height: 0,
            restart: 0,
            sampling: GRAY,
            zero: 0,
            parts: [Part::default(); 3],
            quant: [[0; 64]; 4],
            codes: [NO_CODES; 4],
        };
        // Dove si è, la posa, e quali tabelle ci sono già.
        let (mut at, mut pose, mut quants, mut codes) = (2, 1, 0u8, 0u8);
        loop {
            // Prima di un segno ci possono essere byte di riempimento.
            while data.get(at..at + 2).ok_or(Short)? == [0xFF, 0xFF] {
                at += 1;
            }
            let [0xFF, kind, high, low] = *data.get(at..at + 4).ok_or(Short)? else { return Err(Never) };
            let len = usize::from(u16::from_be_bytes([high, low]));
            if len < 2 {
                return Err(Never);
            }
            let mut body = data.get(at + 4..at + 2 + len).ok_or(Short)?;
            match kind {
                0xDB => {
                    while let [head @ 0..=3, rest @ ..] = body {
                        let (table, rest) = rest.split_at_checked(64).ok_or(Never)?;
                        for (v, to) in table.iter().zip(ZIGZAG) {
                            plan.quant[usize::from(*head)][usize::from(to)] = *v;
                        }
                        (body, quants) = (rest, quants | 1 << head);
                    }
                    if !body.is_empty() {
                        return Err(Never);
                    }
                }
                0xC4 => {
                    while let [head @ (0 | 1 | 0x10 | 0x11), rest @ ..] = body {
                        let (counts, rest) = rest.split_first_chunk::<16>().ok_or(Never)?;
                        let n = counts.iter().map(|n| usize::from(*n)).sum();
                        let (values, rest) = rest.split_at_checked(n).ok_or(Never)?;
                        // Per le continue il chip ha posto per 16 valori, e nei file a 8 bit non ce ne sono mai di più.
                        if *head < 2 && (n > 16 || values.iter().any(|v| *v > 11)) {
                            return Err(Never);
                        }
                        let which = usize::from(head >> 4) * 2 + usize::from(head & 1);
                        plan.codes[which] = codes_of(counts, values).ok_or(Never)?;
                        (body, codes) = (rest, codes | 1 << which);
                    }
                    if !body.is_empty() {
                        return Err(Never);
                    }
                }
                0xDD => plan.restart = u16::from_be_bytes(*body.first_chunk().ok_or(Never)?),
                0xC0 => {
                    let [8, h1, h0, w1, w0, n @ (1 | 3), parts @ ..] = body else { return Err(Never) };
                    if plan.width != 0 || parts.len() != usize::from(*n) * 3 {
                        return Err(Never);
                    }
                    for (to, p) in plan.parts.iter_mut().zip(parts.chunks_exact(3)) {
                        *to = Part { id: p[0], h: p[1] >> 4, v: p[1] & 15, quant: p[2] };
                    }
                    let shape = plan.parts.map(|p| (p.h, p.v));
                    plan.sampling = match (n, shape) {
                        // Con un colore solo l'unità è sempre un quadretto, qualunque cosa dica il file.
                        (1, _) => {
                            (plan.parts[0].h, plan.parts[0].v) = (1, 1);
                            GRAY
                        }
                        (_, [(1, 1), (1, 1), (1, 1)]) => FULL,
                        (_, [(2, 1), (1, 1), (1, 1)]) => HALF,
                        (_, [(2, 2), (1, 1), (1, 1)]) => QUARTER,
                        _ => return Err(Never),
                    };
                    (plan.width, plan.height) = (u16::from_be_bytes([*w1, *w0]), u16::from_be_bytes([*h1, *h0]));
                    let (w, h) = plan.whole();
                    if w == 0 || h == 0 || w > MOST || h > MOST {
                        return Err(Never);
                    }
                }
                // I colori scritti come rosso, verde e blu: il chip li convertirebbe lo stesso.
                0xEE if body.starts_with(b"Adobe") && body.get(11) == Some(&0) && len >= 14 => return Err(Never),
                0xDA => {
                    let n = if plan.sampling == GRAY { 1 } else { 3 };
                    let [count, rest @ ..] = body else { return Err(Never) };
                    if plan.width == 0 || usize::from(*count) != n || rest.len() != 2 * n + 3 {
                        return Err(Never);
                    }
                    for (p, s) in plan.parts.iter().zip(rest[..2 * n].chunks_exact(2)) {
                        let (dc, ac) = (s[1] >> 4, s[1] & 15);
                        let there = dc < 2 && ac < 2 && codes >> dc & codes >> (2 + ac) & 1 == 1 && p.quant < 4 && quants >> p.quant & 1 == 1;
                        if s[0] != p.id || !there {
                            return Err(Never);
                        }
                    }
                    return Ok(Self { plan, scan: at, turn: pose });
                }
                0xE1 => pose = turn(body).unwrap_or(pose),
                // Le informazioni della macchina fotografica, i commenti.
                0xE0..=0xEF | 0xFE => {}
                _ => return Err(Never),
            }
            at += 2 + len;
        }
    }
}

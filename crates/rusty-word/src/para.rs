//! Un paragrafo: il suo testo, e chi è fatto in un modo e chi in un altro.

use crate::look::{Align, FormPatch};
use alloc::{string::String, vec::Vec};
use core::ops::Range;

/// Un tratto di testo uguale. `kind` e `link` sono numeri nelle tabelle del documento; `link` zero: nessun collegamento.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Run {
    /// Byte.
    pub len: u32,
    pub kind: u16,
    pub link: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sign {
    /// Niente da vedere: un segnalibro, l'inizio di un campo.
    Quiet,
    /// Un'immagine del documento, per numero.
    Picture(u16),
    /// Da qui si va a pagina nuova.
    Page,
    /// Qualcosa che si vede ma che non sappiamo disegnare.
    Strange,
}

/// Ciò che sta fra due lettere e non è una lettera, com'era scritto.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Pin {
    /// Prima di questo byte del testo.
    pub at: u32,
    pub sign: Sign,
    /// Il collegamento in cui sta.
    pub link: u16,
    pub raw: String,
}

/// In quale cella di una tabella sta un paragrafo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cell {
    pub table: u16,
    pub row: u16,
    /// Colonna della griglia, e quante ne prende.
    pub column: u16,
    pub span: u16,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Para {
    pub text: String,
    pub runs: Vec<Run>,
    pub pins: Vec<Pin>,
    /// Numero nella tabella delle forme del documento.
    pub form: u16,
    pub cell: Option<Cell>,
    /// «3.» o «•», se è in un elenco.
    pub label: String,
    /// Dov'era nel documento di partenza, se è ancora uguale.
    pub(crate) source: Option<Range<u32>>,
    /// Ciò che nel documento c'è prima di lui, e che non è un paragrafo: l'inizio di una tabella, la fine di una cella.
    pub(crate) before: Range<u32>,
}

impl Para {
    /// Vuoto, fatto come questo.
    pub fn blank(&self) -> Self {
        Self { form: self.form, cell: self.cell, ..Self::default() }
    }

    /// Prima di lui c'è qualcosa che lo separa dal precedente: non si possono unire.
    pub fn walled(&self) -> bool {
        !self.before.is_empty()
    }

    pub fn changed(&mut self) {
        self.source = None;
    }

    /// Il tratto del carattere prima di `at`: chi scrive lì continua come lui.
    pub fn run_at(&self, at: usize) -> Run {
        let mut end = 0;
        for r in &self.runs {
            end += r.len as usize;
            if end >= at.max(1) {
                return *r;
            }
        }
        self.runs.last().copied().unwrap_or_default()
    }

    /// I tratti, ognuno con i suoi byte.
    pub fn stretches(&self) -> impl Iterator<Item = (Range<usize>, Run)> {
        let mut at = 0;
        self.runs.iter().map(move |r| {
            at += r.len as usize;
            (at - r.len as usize..at, *r)
        })
    }

    pub fn insert(&mut self, at: usize, text: &str, kind: u16, link: u16) {
        if text.is_empty() {
            return;
        }
        let len = text.len() as u32;
        self.text.insert_str(at, text);
        let i = self.cut_run(at);
        self.runs.insert(i, Run { len, kind, link });
        for p in self.pins.iter_mut().filter(|p| p.at as usize > at) {
            p.at += len;
        }
        self.tidy();
    }

    /// Toglie un pezzo di testo. Con lui se ne vanno le immagini e i salti che ci stanno dentro; ciò che non si vede resta.
    pub fn remove(&mut self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let (from, to) = (self.cut_run(range.start), self.cut_run(range.end));
        self.runs.drain(from..to);
        self.text.replace_range(range.clone(), "");
        let (a, b) = (range.start as u32, range.end as u32);
        self.pins.retain(|p| p.sign == Sign::Quiet || p.at <= a || p.at >= b);
        for p in &mut self.pins {
            p.at = if p.at >= b { p.at - (b - a) } else { p.at.min(a) };
        }
        self.tidy();
    }

    /// Taglia in due il tratto che passa da `at`, e dice il numero di quello che comincia lì.
    fn cut_run(&mut self, at: usize) -> usize {
        let mut end = 0;
        for i in 0..self.runs.len() {
            let len = self.runs[i].len as usize;
            if at <= end {
                return i;
            }
            if at < end + len {
                let first = (at - end) as u32;
                self.runs.insert(i + 1, Run { len: len as u32 - first, ..self.runs[i] });
                self.runs[i].len = first;
                return i + 1;
            }
            end += len;
        }
        self.runs.len()
    }

    /// Unisce i tratti vicini uguali.
    fn tidy(&mut self) {
        self.runs.retain(|r| r.len > 0);
        self.runs.dedup_by(|b, a| {
            let same = (a.kind, a.link) == (b.kind, b.link);
            if same {
                a.len += b.len;
            }
            same
        });
        self.changed();
    }

    /// Cambia i tratti di un pezzo.
    pub fn repaint(&mut self, range: Range<usize>, mut f: impl FnMut(u16) -> u16) {
        if !range.is_empty() {
            let (from, to) = (self.cut_run(range.start), self.cut_run(range.end));
            self.runs[from..to].iter_mut().for_each(|r| r.kind = f(r.kind));
            self.tidy();
        }
    }

    /// Divide in due: qui resta ciò che viene prima di `at`.
    pub fn split(&mut self, at: usize) -> Self {
        let i = self.cut_run(at);
        let mut next = Self { text: self.text.split_off(at), runs: self.runs.split_off(i), ..self.blank() };
        let at = at as u32;
        // Ciò che sta proprio sul taglio resta alla prima metà, se c'è del testo prima; altrimenti va con il testo.
        let (stay, go) = self.pins.drain(..).partition(|p| p.at < at || p.at == at && at > 0);
        (self.pins, next.pins) = (stay, go);
        next.pins.iter_mut().for_each(|p| p.at -= at);
        self.tidy();
        next.tidy();
        next
    }

    /// Attacca in fondo un altro paragrafo. La forma resta la sua.
    pub fn join(&mut self, next: Self) {
        let at = self.text.len() as u32;
        self.text.push_str(&next.text);
        self.runs.extend(next.runs);
        self.pins.extend(next.pins.into_iter().map(|p| Pin { at: p.at + at, ..p }));
        self.tidy();
    }

    /// Solo una parte, per copiarla.
    pub fn piece(&self, range: Range<usize>) -> Self {
        let mut p = self.clone();
        p.before = 0..0;
        p.remove(range.end..p.text.len());
        p.remove(0..range.start);
        // Un segnalibro copiato farebbe due segnalibri uguali.
        p.pins.retain(|p| p.sign != Sign::Quiet);
        p.changed();
        p
    }

    /// C'è qualcosa oltre al testo, e si vede.
    pub fn has_signs(&self) -> bool {
        self.pins.iter().any(|p| p.sign != Sign::Quiet)
    }
}

/// Un aspetto di paragrafo: l'XML com'è, e ciò che ne sappiamo leggere.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Shape {
    pub raw: String,
    pub patch: FormPatch,
    /// Numero dello stile, o il normale.
    pub style: u16,
}

impl Shape {
    pub fn align(&self) -> Option<Align> {
        self.patch.align
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Para {
        let mut p = Para::default();
        p.insert(0, "uno tre", 1, 0);
        p.insert(4, "due ", 2, 0);
        p.pins.push(Pin { at: 4, sign: Sign::Quiet, link: 0, raw: "q".into() });
        p.pins.push(Pin { at: 8, sign: Sign::Picture(0), link: 0, raw: "p".into() });
        p
    }

    fn runs(p: &Para) -> Vec<(u32, u16)> {
        assert_eq!(p.runs.iter().map(|r| r.len as usize).sum::<usize>(), p.text.len());
        assert!(p.pins.iter().all(|x| x.at as usize <= p.text.len()));
        p.runs.iter().map(|r| (r.len, r.kind)).collect()
    }

    #[test]
    fn writing_and_cutting_keep_the_runs() {
        let mut p = sample();
        assert_eq!((p.text.as_str(), runs(&p)), ("uno due tre", [(4, 1), (4, 2), (3, 1)].into()));
        assert_eq!((p.run_at(0).kind, p.run_at(4).kind, p.run_at(5).kind, p.run_at(99).kind), (1, 1, 2, 1));
        p.repaint(2..6, |k| k + 5);
        assert_eq!(runs(&p), [(2, 1), (2, 6), (2, 7), (2, 2), (3, 1)]);
        p.repaint(0..11, |_| 3);
        assert_eq!(runs(&p), [(11, 3)]);
        let mut p = sample();
        p.remove(3..9);
        // L'immagine è sparita col testo che la circondava, il segnalibro no.
        assert_eq!((p.text.as_str(), runs(&p), p.pins.len(), p.pins[0].at), ("unore", [(5, 1)].into(), 1, 3));
    }

    #[test]
    fn splitting_and_joining_come_back() {
        for at in 0..=11 {
            let mut a = sample();
            let b = a.split(at);
            assert_eq!((runs(&a).len() + runs(&b).len() > 2, a.text.len()), (true, at));
            a.join(b);
            let mut whole = sample();
            whole.pins.sort_by_key(|p| p.at);
            a.pins.sort_by_key(|p| p.at);
            assert_eq!(a, whole, "{at}");
        }
        assert_eq!(sample().piece(4..7).text, "due");
        assert_eq!(sample().piece(4..9).pins.len(), 1);
    }
}

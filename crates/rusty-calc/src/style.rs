//! L'aspetto delle celle: carattere, colori, bordi, allineamento e formato dei numeri.

use alloc::{rc::Rc, vec::Vec};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Across {
    /// I numeri a destra, i testi a sinistra.
    #[default]
    Auto,
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Down {
    Top,
    Middle,
    #[default]
    Bottom,
}

/// Un lato del bordo: 0 niente, 1 sottile, 2 medio, 3 spesso. E il colore.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Side {
    pub weight: u8,
    pub color: Option<u32>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Look {
    /// Decimi di punto.
    pub size: u16,
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub strike: bool,
    pub color: Option<u32>,
    pub fill: Option<u32>,
    /// Sinistra, destra, sopra, sotto.
    pub sides: [Side; 4],
    pub across: Across,
    pub down: Down,
    pub wrap: bool,
    pub indent: u8,
    /// Il formato dei numeri.
    pub code: Rc<str>,
}

impl Default for Look {
    fn default() -> Self {
        Self { size: 110, bold: false, italic: false, under: false, strike: false, color: None, fill: None, sides: [Side::default(); 4], across: Across::Auto, down: Down::Bottom, wrap: false, indent: 0, code: "General".into() }
    }
}

/// Tutti gli aspetti di un libro. Una cella dice solo il numero del suo.
#[derive(Clone, Debug)]
pub struct Styles {
    pub looks: Vec<Look>,
    /// Da quale è nato: di lì viene ciò che qui non si sa, come il nome del carattere.
    pub base: Vec<u16>,
    /// Quanti ce n'erano nel file.
    pub known: usize,
}

impl Default for Styles {
    fn default() -> Self {
        Self { looks: Vec::from([Look::default()]), base: Vec::from([0]), known: 1 }
    }
}

impl Styles {
    pub fn get(&self, n: u16) -> &Look {
        self.looks.get(n as usize).unwrap_or(&self.looks[0])
    }

    /// L'aspetto `n` con qualcosa di diverso.
    pub fn with(&mut self, n: u16, change: &dyn Fn(&mut Look)) -> u16 {
        let mut new = self.get(n).clone();
        change(&mut new);
        if new == *self.get(n) {
            return n;
        }
        let root = if (n as usize) < self.known { n } else { self.base[n as usize] };
        // Uno uguale nato dallo stesso va bene lo stesso.
        if let Some(i) = (0..self.looks.len()).find(|i| self.looks[*i] == new && (*i == root as usize || *i >= self.known && self.base[*i] == root)) {
            return i as u16;
        }
        if self.looks.len() >= 64_000 {
            return n;
        }
        self.looks.push(new);
        self.base.push(root);
        (self.looks.len() - 1) as u16
    }
}

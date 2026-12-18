/// Le fasce da rifare in ognuno dei tre framebuffer.
///
/// Ogni framebuffer ricorda ciò che ci si era disegnato tre quadri fa: ciò che cambia va segnato in tutti e tre, e ognuno
/// si pulisce quando tocca a lui.
pub struct Dirty {
    marks: [u128; 3],
    bands: usize,
    band: usize,
}

impl Dirty {
    /// `bands` fasce di `band` righe. All'inizio è tutto da fare.
    pub fn new(bands: usize, band: usize) -> Self {
        assert!(bands <= 128);
        let all = if bands == 128 { u128::MAX } else { (1u128 << bands) - 1 };
        Self { marks: [all; 3], bands, band }
    }

    /// Le righe da `top` a `bottom` escluso cambiano.
    pub fn rows(&mut self, top: i32, bottom: i32) {
        let last = (self.bands * self.band) as i32;
        let (top, bottom) = (top.clamp(0, last), bottom.clamp(0, last));
        if top >= bottom {
            return;
        }
        let (a, b) = (top as usize / self.band, (bottom as usize - 1) / self.band);
        let span = if b - a + 1 >= 128 { u128::MAX } else { ((1u128 << (b - a + 1)) - 1) << a };
        for m in &mut self.marks {
            *m |= span;
        }
    }

    /// Cambia tutto.
    pub fn all(&mut self) {
        self.rows(0, (self.bands * self.band) as i32);
    }

    /// Le fasce da disegnare nel framebuffer `back`, in ordine; da qui in poi è pulito.
    pub fn take(&mut self, back: usize) -> impl Iterator<Item = usize> + use<> {
        let mut m = core::mem::take(&mut self.marks[back % 3]);
        core::iter::from_fn(move || {
            let i = (m != 0).then(|| m.trailing_zeros() as usize);
            m &= m.wrapping_sub(1);
            i
        })
    }

    /// Nessuna fascia da rifare in `back`.
    pub fn clean(&self, back: usize) -> bool {
        self.marks[back % 3] == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    #[test]
    fn ogni_framebuffer_rifa_le_sue_fasce_una_volta() {
        let mut d = Dirty::new(75, 8);
        assert_eq!(d.take(0).count(), 75);
        d.rows(17, 25);
        assert_eq!(d.take(0).collect::<Vec<_>>(), [2, 3]);
        assert!(d.clean(0));
        assert_eq!(d.take(1).count(), 75, "il secondo non era mai stato disegnato");
        d.rows(-40, 3);
        d.rows(590, 900);
        assert_eq!(d.take(2).count(), 75);
        assert_eq!(d.take(0).collect::<Vec<_>>(), [0, 73, 74]);
    }
}

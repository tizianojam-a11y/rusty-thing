//! Da un'app all'altra: chi sta aprendo un file per conto di chi, e come si torna indietro.

use rusty_abi::{STATE, file::PATH};
use rusty_bundle::Launch;

/// Un percorso e uno stato.
pub struct Note {
    path: [u8; PATH],
    state: [u8; STATE],
    long: (usize, usize),
}

impl Note {
    pub fn path(&self) -> &str {
        core::str::from_utf8(&self.path[..self.long.0]).unwrap_or_default()
    }

    pub fn state(&self) -> &[u8] {
        &self.state[..self.long.1]
    }

    fn set_path(&mut self, path: &[u8]) {
        self.path[..path.len()].copy_from_slice(path);
        self.long.0 = path.len();
    }

    fn set_state(&mut self, state: &[u8]) {
        self.state[..state.len()].copy_from_slice(state);
        self.long.1 = state.len();
    }
}

/// Quante app si possono aspettare una dietro l'altra, la prima compresa.
const MOST: usize = 4;

/// Sta in PSRAM: sono 10 KB che si usano di rado.
pub struct Trip {
    /// Le app aperte, dalla prima a quella che si vede. Di ognuna il file che guarda, e lo stato da ritrovare.
    steps: [(Option<Launch<'static>>, Note); MOST],
    depth: usize,
    /// Che cosa ha chiesto l'app che si vede, se passa la mano.
    asked: Note,
    asks: bool,
}

impl Trip {
    /// Su memoria a zero, che è un viaggio vuoto.
    pub fn new(room: &'static mut [u8]) -> &'static mut Self {
        let (_, room, _) = {
            // SAFETY: `MaybeUninit` accetta qualunque contenuto, e `align_to_mut` pensa all'allineamento.
            unsafe { room.align_to_mut::<core::mem::MaybeUninit<Self>>() }
        };
        let it = room.first_mut().expect("memoria per i passaggi tra app");
        let at = it.as_mut_ptr();
        // SAFETY: si scrive ogni campo prima di guardarlo. Costruirlo in pila e copiarlo la farebbe crescere di 10 KB.
        unsafe {
            at.cast::<u8>().write_bytes(0, size_of::<Self>());
            for i in 0..MOST {
                (&raw mut (*at).steps[i].0).write(None);
            }
            it.assume_init_mut()
        }
    }

    pub fn start(&mut self, launch: Launch<'static>) {
        self.depth = 0;
        self.asks = false;
        let (it, note) = &mut self.steps[0];
        (*it, note.long) = (Some(launch), (0, 0));
    }

    /// L'app da aprire adesso, con ciò che deve trovare; e dove può scrivere se passa la mano.
    pub fn now(&mut self) -> (Launch<'static>, &Note, Baton<'_>) {
        self.asks = false;
        let (launch, note) = &self.steps[self.depth];
        (launch.expect("un viaggio cominciato"), note, Baton { note: &mut self.asked, asks: &mut self.asks })
    }

    /// L'app è finita bene. Dice se ce n'è un'altra da aprire: quella a cui ha passato la mano, che trova `opener`, o quella
    /// che la aspettava.
    pub fn next(&mut self, opener: impl FnOnce(&str) -> Option<Launch<'static>>) -> bool {
        if !core::mem::take(&mut self.asks) {
            let back = self.depth > 0;
            self.depth = self.depth.saturating_sub(1);
            return back;
        }
        self.steps[self.depth].1.set_state(self.asked.state());
        // Se non si può, riparte chi l'ha chiesto.
        if let Some(launch) = opener(self.asked.path()).filter(|_| self.depth + 1 < MOST) {
            self.depth += 1;
            let (it, note) = &mut self.steps[self.depth];
            (*it, note.long.1) = (Some(launch), 0);
            note.set_path(self.asked.path().as_bytes());
        }
        true
    }
}

/// Il testimone: un'app ci scrive a chi passa la mano.
pub struct Baton<'a> {
    note: &'a mut Note,
    asks: &'a mut bool,
}

impl Baton<'_> {
    /// Al massimo `PATH` e `STATE` byte. `false` se il percorso non è un testo.
    pub fn pass(&mut self, path: &[u8], state: &[u8]) -> bool {
        if core::str::from_utf8(path).is_err() {
            return false;
        }
        self.note.set_path(path);
        self.note.set_state(state);
        *self.asks = true;
        true
    }
}

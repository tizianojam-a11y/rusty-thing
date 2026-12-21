//! Da un'app all'altra: chi sta aprendo un file per conto di chi, e come si torna indietro.

use rusty_abi::{STATE, TALE, file::PATH};
use rusty_bundle::Launch;

/// Un percorso, uno stato, e com'è andata l'app provata.
pub struct Note {
    path: [u8; PATH],
    state: [u8; STATE],
    tale: [u8; TALE],
    long: (usize, usize, usize),
}

impl Note {
    pub fn path(&self) -> &str {
        core::str::from_utf8(&self.path[..self.long.0]).unwrap_or_default()
    }

    pub fn state(&self) -> &[u8] {
        &self.state[..self.long.1]
    }

    pub fn tale(&self) -> &[u8] {
        &self.tale[..self.long.2]
    }

    /// Com'è finita, e ciò che l'app ha detto.
    fn set_tale(&mut self, how: &str, said: &str) {
        self.long.2 = 0;
        for b in how.bytes().chain([b'\n']).chain(said.bytes()).take(TALE) {
            self.tale[self.long.2] = b;
            self.long.2 += 1;
        }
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

/// Dove sta, in PSRAM: si usa di rado.
pub const ROOM: usize = 16 * 1024;
const _: () = assert!(size_of::<Trip>() + 64 <= ROOM);

pub struct Trip {
    /// Le app aperte, dalla prima a quella che si vede. Di ognuna il file che guarda, e lo stato da ritrovare.
    steps: [(Option<Launch<'static>>, Note); MOST],
    depth: usize,
    /// Che cosa ha chiesto l'app che si vede, se passa la mano.
    asked: Note,
    asks: bool,
    /// Quella che si vede è un'app in prova: comunque finisca si torna a chi la prova.
    trial: bool,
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
        // SAFETY: si scrive ogni campo prima di guardarlo. Costruirlo in pila e copiarlo la farebbe crescere di 15 KB.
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
        (self.asks, self.trial) = (false, false);
        let (it, note) = &mut self.steps[0];
        (*it, note.long) = (Some(launch), (0, 0, 0));
    }

    /// L'app da aprire adesso, con ciò che deve trovare; e dove può scrivere se passa la mano.
    pub fn now(&mut self) -> (Launch<'static>, &Note, Baton<'_>) {
        self.asks = false;
        let (launch, note) = &self.steps[self.depth];
        (launch.expect("un viaggio cominciato"), note, Baton { note: &mut self.asked, asks: &mut self.asks })
    }

    /// L'app da provare, se quella che è appena finita l'ha chiesto: la cartella di un'app installata.
    pub fn wants_trial(&self) -> Option<&str> {
        Some(self.asked.path()).filter(|p| self.asks && self.may_try() && crate::catalog::is_app(p))
    }

    /// Solo le app del sistema ne provano altre. L'elenco di quelle installate si rilegge prima di ogni prova, e un'app della microSD aperta
    /// resterebbe con in mano pezzi di quello vecchio.
    pub fn may_try(&self) -> bool {
        self.depth + 1 < MOST && self.steps[..=self.depth].iter().all(|s| s.0.is_some_and(|l| l.place.is_empty()))
    }

    /// Comincia la prova chiesta. Se l'app non c'è riparte chi l'ha chiesta, e lo sa.
    pub fn try_out(&mut self, found: Option<Launch<'static>>) {
        self.asks = false;
        let note = &mut self.steps[self.depth].1;
        note.set_state(self.asked.state());
        note.set_tale(rusty_abi::tale::ABSENT, "");
        if found.is_some() {
            self.depth += 1;
            let (it, note) = &mut self.steps[self.depth];
            (*it, note.long, self.trial) = (found, (0, 0, 0), true);
        }
    }

    /// L'app in prova è finita, comunque sia andata: si torna a chi la provava. `false`: non era una prova.
    pub fn tried(&mut self, how: &str, said: &str) -> bool {
        let trial = core::mem::take(&mut self.trial);
        if trial {
            self.asks = false;
            self.depth -= 1;
            self.steps[self.depth].1.set_tale(how, said);
        }
        trial
    }

    /// L'app è finita bene. Dice se ce n'è un'altra da aprire: quella a cui ha passato la mano, che trova `opener`, o quella
    /// che la aspettava.
    pub fn next(&mut self, opener: impl FnOnce(&str) -> Option<Launch<'static>>) -> bool {
        if !core::mem::take(&mut self.asks) {
            let back = self.depth > 0;
            self.depth = self.depth.saturating_sub(1);
            return back;
        }
        let note = &mut self.steps[self.depth].1;
        note.set_state(self.asked.state());
        note.long.2 = 0;
        // Se non si può, riparte chi l'ha chiesto.
        if let Some(launch) = opener(self.asked.path()).filter(|_| self.depth + 1 < MOST) {
            self.depth += 1;
            let (it, note) = &mut self.steps[self.depth];
            (*it, note.long) = (Some(launch), (0, 0, 0));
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
    /// Dove scrivere il percorso e lo stato, lunghi così: al massimo `PATH` e `STATE` byte.
    pub fn room(&mut self, path: usize, state: usize) -> (&mut [u8], &mut [u8]) {
        *self.asks = false;
        (self.note.long.0, self.note.long.1) = (path, state);
        (&mut self.note.path[..path], &mut self.note.state[..state])
    }

    /// Il percorso scritto in [`Baton::room`], se è un testo.
    pub fn path(&self) -> Option<&str> {
        core::str::from_utf8(&self.note.path[..self.note.long.0]).ok()
    }

    /// Passa la mano, con ciò che si è scritto in [`Baton::room`].
    pub fn pass(&mut self) {
        *self.asks = true;
    }
}

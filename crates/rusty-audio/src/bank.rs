//! La banca dei suoni di un'app: i suoi effetti e i suoi brani, scritti con gli stessi tipi dei suoni del sistema
//! ([`Sfx`], [`Song`]) e consegnati al sistema una volta sola, all'inizio, come byte. Il sistema li copia in una memoria
//! sua e li suona col suo sintetizzatore; poi l'app chiede solo "l'effetto 3", "il brano 1". Così il suono di un gioco
//! esce pochi millisecondi dopo la richiesta, non si ferma se il gioco rallenta, e va alla cassa e alla trasmissione
//! insieme a quelli del sistema. Lo stesso fanno le console col loro programma del suono: il gioco gli passa i dati e
//! poi solo i comandi.
//!
//! Il formato, tutto little-endian: `RSB2`, il numero degli effetti e quello dei brani (un byte l'uno), poi gli effetti
//! e i brani.
//! - effetto: strumento, testo, `step_ms`, `volume`, `pan` (f32), un byte 0 o 1 e, con 1, strumento e testo dello strato
//!   sotto;
//! - brano: `bpm` (f32), `rows` (u16), `echo` (f32), il numero delle tracce (u8) e le tracce;
//! - traccia: strumento, testo, `volume`, `pan` (f32), `layer` (u8), `transpose` (i8);
//! - strumento: l'onda (u8: 0 quadra e poi `duty` in f32, 1 triangolo, 2 dente di sega, 3 rumore e poi `metal` in u8,
//!   4 disegnata e poi 32 byte), l'inviluppo (4 f32), `volume`, il vibrato (3 f32), l'arpeggio (u8 lunghezza e i suoi
//!   byte), `arp_ms`, `slide`, `sweep`, `echo` (f32), la larghezza a passi (u8 lunghezza e i suoi byte) e `duty_ms` (f32);
//! - testo: la lunghezza (u16) e i byte, UTF-8.
//!
//! Chi legge non si fida: ogni numero deve essere finito e viene stretto nel suo campo, ogni testo deve essere UTF-8, e
//! niente esce dalla memoria della banca. Un testo strano suona come pause, mai come un errore.

use crate::seq::{Sfx, Song, Track};
use crate::synth::{Envelope, Instrument, Wave};
use core::mem::MaybeUninit;
use core::ops::Range;

/// 2: la larghezza della quadra a passi ([`Instrument::duty`]).
const MAGIC: &[u8; 4] = b"RSB2";
/// Effetti in una banca.
pub const EFFECTS: usize = 64;
/// Brani in una banca.
pub const SONGS: usize = 16;
/// Tracce di tutti i brani insieme.
pub const TRACKS: usize = 128;
/// Onde disegnate diverse.
pub const TABLES: usize = 32;
/// Byte di tutti gli arpeggi insieme.
pub const ARPS: usize = 1024;
/// Byte di tutti i testi insieme.
pub const TEXT: usize = 48 * 1024;
/// Note di un arpeggio.
const ARP: usize = 32;

/// Perché una banca non si legge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// Non comincia con `RSB1`.
    Magic,
    /// Finisce prima del tempo.
    Short,
    /// Un numero infinito o non numero.
    Number,
    /// Un testo che non è UTF-8.
    Text,
    /// Un'onda che non esiste.
    Wave,
    /// Troppi effetti, brani, tracce, onde o testi.
    Full,
}

/// La memoria di una banca. Tutta a zero è una banca vuota valida: si può mettere in memoria qualunque, anche in PSRAM.
pub struct Store {
    text: [u8; TEXT],
    tables: [[i8; 32]; TABLES],
    arps: [i8; ARPS],
    tracks: [MaybeUninit<Track>; TRACKS],
    effects: [MaybeUninit<Sfx>; EFFECTS],
    songs: [MaybeUninit<Song>; SONGS],
    /// Effetti e brani pronti: i primi `counts` di ogni elenco.
    counts: [u8; 2],
}

/// Una banca in una memoria che dura per sempre. Gli effetti e i brani che dà sono `'static`, perché la memoria non va
/// via; ma si riscrive a ogni [`Bank::load`], e lì chi li usa deve averli già dimenticati.
pub struct Bank {
    store: *mut Store,
}

// SAFETY: `Bank` è un puntatore a memoria `'static`; chi la condivide fra due fili rispetta i patti di `load`.
unsafe impl Send for Bank {}
// SAFETY: come sopra: leggere da due fili va bene, caricare solo come dice `load`.
unsafe impl Sync for Bank {}

impl Bank {
    /// Byte che servono a una banca.
    pub const BYTES: usize = size_of::<Store>();

    /// Una banca vuota in `memory`, che deve essere lunga almeno [`Bank::BYTES`] e allineata per uno [`Store`].
    pub fn new(memory: &'static mut [u8]) -> Option<Self> {
        if memory.len() < Self::BYTES || memory.as_ptr().align_offset(align_of::<Store>()) != 0 {
            return None;
        }
        memory[..Self::BYTES].fill(0);
        // Tutti i campi di `Store` sono byte, interi o `MaybeUninit`: lo zero è valido.
        Some(Self { store: memory.as_mut_ptr().cast() })
    }

    /// Dove sta la banca: chi suona ciò che ne esce la riconosce da qui ([`crate::Audio::forget`]).
    pub fn span(&self) -> Range<usize> {
        self.store as usize..self.store as usize + Self::BYTES
    }

    /// Effetti e brani pronti.
    pub fn counts(&self) -> (usize, usize) {
        // SAFETY: memoria della banca; i contatori sono byte qualunque.
        let [e, s] = unsafe { (*self.store).counts };
        (e as usize, s as usize)
    }

    /// L'effetto `i`, se c'è.
    pub fn effect(&self, i: usize) -> Option<&'static Sfx> {
        // SAFETY: i primi `counts[0]` effetti sono stati scritti da `load`; la memoria è `'static`.
        (i < self.counts().0).then(|| unsafe { (*self.store).effects[i].assume_init_ref() })
    }

    /// Il brano `i`, se c'è.
    pub fn song(&self, i: usize) -> Option<&'static Song> {
        // SAFETY: come in `effect`.
        (i < self.counts().1).then(|| unsafe { (*self.store).songs[i].assume_init_ref() })
    }

    /// Legge `bytes` al posto della banca di prima. Torna quanti effetti e brani ha; se i byte sono sbagliati la banca
    /// resta vuota.
    ///
    /// # Safety
    ///
    /// Nessun effetto o brano dato prima da questa banca è ancora in uso, nemmeno da una voce che sta finendo
    /// ([`crate::Audio::forget`] sulla sua [`Bank::span`]), e nessun altro filo usa la banca finché `load` non torna.
    pub unsafe fn load(&self, bytes: &[u8]) -> Result<(usize, usize), Bad> {
        // SAFETY: per i patti qui sopra nessuno guarda la banca: la si può prendere tutta.
        let store = unsafe { &mut *self.store };
        store.counts = [0, 0];
        let mut l = Loader { r: Reader { b: bytes, at: 0 }, s: store, text: 0, tables: 0, arps: 0, tracks: 0 };
        let counts = l.all()?;
        l.s.counts = counts;
        Ok((counts[0] as usize, counts[1] as usize))
    }
}

/// Scrive in `out` la banca con questi effetti e brani, e torna quanti byte servono: se `out` è più corto non è scritta
/// tutta, e si riprova con quella misura. Più di 255 effetti o brani, o testi oltre 65535 byte, non entrano.
pub fn write(effects: &[&Sfx], songs: &[&Song], out: &mut [u8]) -> usize {
    let mut w = Writer { out, len: 0 };
    w.bytes(MAGIC);
    w.u8(effects.len().min(255) as u8);
    w.u8(songs.len().min(255) as u8);
    for sfx in effects.iter().take(255) {
        w.instrument(&sfx.instrument);
        w.text(sfx.notes);
        w.f32(sfx.step_ms);
        w.f32(sfx.volume);
        w.f32(sfx.pan);
        match &sfx.under {
            Some((i, notes)) => {
                w.u8(1);
                w.instrument(i);
                w.text(notes);
            }
            None => w.u8(0),
        }
    }
    for song in songs.iter().take(255) {
        w.f32(song.bpm);
        w.u16(song.rows.min(u16::MAX as u32) as u16);
        w.f32(song.echo);
        w.u8(song.tracks.len().min(255) as u8);
        for t in song.tracks.iter().take(255) {
            w.instrument(&t.instrument);
            w.text(t.notes);
            w.f32(t.volume);
            w.f32(t.pan);
            w.u8(t.layer);
            w.u8(t.transpose as u8);
        }
    }
    w.len
}

struct Writer<'a> {
    out: &'a mut [u8],
    len: usize,
}

impl Writer<'_> {
    fn bytes(&mut self, b: &[u8]) {
        if let Some(to) = self.out.get_mut(self.len..self.len + b.len()) {
            to.copy_from_slice(b);
        }
        self.len += b.len();
    }

    fn u8(&mut self, v: u8) {
        self.bytes(&[v]);
    }

    fn u16(&mut self, v: u16) {
        self.bytes(&v.to_le_bytes());
    }

    fn f32(&mut self, v: f32) {
        self.bytes(&v.to_le_bytes());
    }

    fn text(&mut self, t: &str) {
        let b = &t.as_bytes()[..t.len().min(u16::MAX as usize)];
        self.u16(b.len() as u16);
        self.bytes(b);
    }

    fn instrument(&mut self, i: &Instrument) {
        match i.wave {
            Wave::Pulse(d) => {
                self.u8(0);
                self.f32(d);
            }
            Wave::Triangle => self.u8(1),
            Wave::Saw => self.u8(2),
            Wave::Noise { metal } => {
                self.u8(3);
                self.u8(metal as u8);
            }
            Wave::Table(t) => {
                self.u8(4);
                self.bytes(&t.map(|v| v as u8));
            }
        }
        let e = i.envelope;
        for v in [e.attack, e.decay, e.sustain, e.release, i.volume, i.vibrato.0, i.vibrato.1, i.vibrato.2] {
            self.f32(v);
        }
        let arp = &i.arp[..i.arp.len().min(ARP)];
        self.u8(arp.len() as u8);
        for v in arp {
            self.u8(*v as u8);
        }
        for v in [i.arp_ms, i.slide, i.sweep, i.echo] {
            self.f32(v);
        }
        let duty = &i.duty[..i.duty.len().min(ARP)];
        self.u8(duty.len() as u8);
        self.bytes(duty);
        self.f32(i.duty_ms);
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Bad> {
        let got = self.b.get(self.at..self.at + n).ok_or(Bad::Short)?;
        self.at += n;
        Ok(got)
    }

    fn u8(&mut self) -> Result<u8, Bad> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, Bad> {
        Ok(u16::from_le_bytes([self.u8()?, self.u8()?]))
    }

    /// Un numero finito, stretto fra `lo` e `hi`.
    fn f32(&mut self, lo: f32, hi: f32) -> Result<f32, Bad> {
        let v = f32::from_le_bytes(self.take(4)?.try_into().map_err(|_| Bad::Short)?);
        if v.is_finite() { Ok(v.clamp(lo, hi)) } else { Err(Bad::Number) }
    }
}

struct Loader<'a, 'b> {
    r: Reader<'a>,
    s: &'b mut Store,
    text: usize,
    tables: usize,
    arps: usize,
    tracks: usize,
}

impl Loader<'_, '_> {
    fn all(&mut self) -> Result<[u8; 2], Bad> {
        if self.r.take(4)? != MAGIC {
            return Err(Bad::Magic);
        }
        let (effects, songs) = (self.r.u8()? as usize, self.r.u8()? as usize);
        if effects > EFFECTS || songs > SONGS {
            return Err(Bad::Full);
        }
        for i in 0..effects {
            let instrument = self.instrument()?;
            let notes = self.text()?;
            let (step_ms, volume, pan) = (self.r.f32(1.0, 2000.0)?, self.r.f32(0.0, 2.0)?, self.r.f32(-1.0, 1.0)?);
            let under = match self.r.u8()? {
                0 => None,
                _ => Some((self.instrument()?, self.text()?)),
            };
            self.s.effects[i].write(Sfx { instrument, notes, step_ms, volume, pan, under });
        }
        for i in 0..songs {
            let (bpm, rows, echo) = (self.r.f32(20.0, 400.0)?, self.r.u16()?.clamp(1, 64) as u32, self.r.f32(0.0, 0.8)?);
            let n = self.r.u8()? as usize;
            if self.tracks + n > TRACKS {
                return Err(Bad::Full);
            }
            let first = self.tracks;
            for _ in 0..n {
                let instrument = self.instrument()?;
                let notes = self.text()?;
                let (volume, pan) = (self.r.f32(0.0, 2.0)?, self.r.f32(-1.0, 1.0)?);
                let (layer, transpose) = (self.r.u8()?.min(2), self.r.u8()? as i8);
                self.s.tracks[self.tracks].write(Track { instrument, notes, volume, pan, layer, transpose });
                self.tracks += 1;
            }
            // SAFETY: le tracce da `first` a `first + n` sono appena state scritte; la memoria della banca è `'static`.
            let tracks: &'static [Track] = unsafe { core::slice::from_raw_parts(self.s.tracks.as_ptr().add(first).cast::<Track>(), n) };
            self.s.songs[i].write(Song { bpm, rows, tracks, echo });
        }
        Ok([effects as u8, songs as u8])
    }

    /// Copia un testo nella banca, e lo dà `'static`.
    fn text(&mut self) -> Result<&'static str, Bad> {
        let n = self.r.u16()? as usize;
        let from = self.r.take(n)?;
        let to = self.s.text.get_mut(self.text..self.text + n).ok_or(Bad::Full)?;
        to.copy_from_slice(from);
        core::str::from_utf8(to).map_err(|_| Bad::Text)?;
        self.text += n;
        // SAFETY: UTF-8 appena controllato, in memoria della banca, `'static`.
        Ok(unsafe { core::str::from_utf8_unchecked(core::slice::from_raw_parts(to.as_ptr(), n)) })
    }

    fn instrument(&mut self) -> Result<Instrument, Bad> {
        let wave = match self.r.u8()? {
            0 => Wave::Pulse(self.r.f32(0.01, 0.99)?),
            1 => Wave::Triangle,
            2 => Wave::Saw,
            3 => Wave::Noise { metal: self.r.u8()? != 0 },
            4 => {
                let mut t = [0i8; 32];
                for (v, b) in t.iter_mut().zip(self.r.take(32)?) {
                    *v = *b as i8;
                }
                // Le onde uguali si tengono una volta sola.
                let at = match self.s.tables[..self.tables].iter().position(|x| *x == t) {
                    Some(at) => at,
                    None if self.tables < TABLES => {
                        self.s.tables[self.tables] = t;
                        self.tables += 1;
                        self.tables - 1
                    }
                    None => return Err(Bad::Full),
                };
                // SAFETY: un'onda della banca, `'static`.
                Wave::Table(unsafe { &*self.s.tables.as_ptr().add(at) })
            }
            _ => return Err(Bad::Wave),
        };
        let r = &mut self.r;
        let envelope = Envelope { attack: r.f32(0.0, 10_000.0)?, decay: r.f32(0.0, 10_000.0)?, sustain: r.f32(0.0, 1.0)?, release: r.f32(0.0, 10_000.0)? };
        let volume = r.f32(0.0, 2.0)?;
        let vibrato = (r.f32(0.0, 12.0)?, r.f32(0.0, 50.0)?, r.f32(0.0, 10_000.0)?);
        let arp = self.steps()?;
        let r = &mut self.r;
        let (arp_ms, slide, sweep, echo) = (r.f32(0.0, 10_000.0)?, r.f32(-2000.0, 2000.0)?, r.f32(-50.0, 50.0)?, r.f32(0.0, 1.0)?);
        let duty = self.steps()?;
        // SAFETY: stessi byte, letti come senza segno; le larghezze si stringono quando si suonano.
        let duty: &'static [u8] = unsafe { core::slice::from_raw_parts(duty.as_ptr().cast(), duty.len()) };
        let duty_ms = self.r.f32(0.0, 10_000.0)?;
        Ok(Instrument { wave, envelope, volume, vibrato, arp, arp_ms, slide, sweep, duty, duty_ms, echo })
    }

    /// Una lista di passi (arpeggio o larghezze): lunghezza in un byte e i byte, copiati nella banca.
    fn steps(&mut self) -> Result<&'static [i8], Bad> {
        let n = (self.r.u8()? as usize).min(ARP);
        let from = self.r.take(n)?;
        let to = self.s.arps.get_mut(self.arps..self.arps + n).ok_or(Bad::Full)?;
        for (v, b) in to.iter_mut().zip(from) {
            *v = *b as i8;
        }
        self.arps += n;
        // SAFETY: passi appena scritti nella banca, `'static`.
        Ok(if n == 0 { &[] } else { unsafe { core::slice::from_raw_parts(to.as_ptr(), n) } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sounds;

    fn bank() -> Bank {
        let words = alloc::vec![0u64; Bank::BYTES / 8 + 1].leak();
        // SAFETY: memoria appena presa, che nessuno usa più: diventa byte.
        let bytes = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), words.len() * 8) };
        Bank::new(bytes).unwrap()
    }

    fn written(effects: &[&Sfx], songs: &[&Song]) -> alloc::vec::Vec<u8> {
        let n = write(effects, songs, &mut []);
        let mut out = alloc::vec![0; n];
        assert_eq!(write(effects, songs, &mut out), n);
        out
    }

    #[test]
    fn andata_e_ritorno() {
        let effects: alloc::vec::Vec<&Sfx> = sounds::ALL.iter().map(|(_, s)| *s).collect();
        let bytes = written(&effects, &[&sounds::THEME]);
        let b = bank();
        // SAFETY: banca nuova, nessuno la usa.
        assert_eq!(unsafe { b.load(&bytes) }, Ok((effects.len(), 1)));
        for (i, want) in effects.iter().enumerate() {
            let got = b.effect(i).unwrap();
            assert_eq!((got.instrument, got.notes, got.step_ms, got.under.map(|u| u.1)), (want.instrument, want.notes, want.step_ms, want.under.map(|u| u.1)));
            assert!(b.span().contains(&(got.notes.as_ptr() as usize)));
        }
        let song = b.song(0).unwrap();
        assert_eq!((song.bpm, song.rows, song.echo, song.tracks.len()), (112.0, 16, sounds::THEME.echo, sounds::THEME.tracks.len()));
        for (got, want) in song.tracks.iter().zip(sounds::THEME.tracks) {
            assert_eq!((got.instrument, got.notes, got.layer), (want.instrument, want.notes, want.layer));
        }
        assert!(b.effect(effects.len()).is_none() && b.song(1).is_none());
        // Il suono della banca e quello del programma sono gli stessi, campione per campione.
        let render = |sfx: &'static Sfx| {
            let mut a = crate::Audio::new();
            a.effect(sfx);
            let mut out = alloc::vec![0i16; 2 * crate::BLOCK * 40];
            a.render(&mut out);
            out
        };
        assert_eq!(render(b.effect(3).unwrap()), render(&sounds::NOTIFY));
    }

    #[test]
    fn i_byte_sbagliati_non_passano() {
        let good = written(&[&sounds::TAP, &sounds::NOTIFY], &[&sounds::THEME]);
        let b = bank();
        // Ogni taglio finisce prima del tempo, e la banca resta vuota.
        for n in 0..good.len() {
            // SAFETY: nessuno usa la banca.
            assert!(unsafe { b.load(&good[..n]) }.is_err(), "{n}");
            assert_eq!(b.counts(), (0, 0));
        }
        let mut wrong = good.clone();
        wrong[0] = b'X';
        // SAFETY: come sopra.
        assert_eq!(unsafe { b.load(&wrong) }, Err(Bad::Magic));
        // Un numero non numero: il primo f32 dopo l'onda quadra del primo effetto.
        let mut nan = good.clone();
        nan[7..11].copy_from_slice(&f32::NAN.to_le_bytes());
        // SAFETY: come sopra.
        assert_eq!(unsafe { b.load(&nan) }, Err(Bad::Number));
        // Byte a caso: mai un panico, mai fuori dalla banca.
        let mut seed = 0x1234_5678u32;
        for _ in 0..2000 {
            let mut junk = good.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = seed as usize % junk.len();
                junk[at] = (seed >> 24) as u8;
            }
            // SAFETY: come sopra.
            if unsafe { b.load(&junk) }.is_ok() {
                let mut a = crate::Audio::new();
                if let (Some(e), Some(s)) = (b.effect(0), b.song(0)) {
                    a.effect(e);
                    a.play(s);
                }
                let mut out = alloc::vec![0i16; 2 * crate::BLOCK * 4];
                a.render(&mut out);
                a.forget(&b.span());
            }
        }
    }

    /// Un'app si chiude mentre il suo brano suona: dopo `forget` niente della banca resta nel mixer.
    #[test]
    fn dimenticare_la_banca() {
        let bytes = written(&[&sounds::NOTIFY], &[&sounds::THEME]);
        let b = bank();
        // SAFETY: banca nuova.
        unsafe { b.load(&bytes) }.unwrap();
        let mut a = crate::Audio::new();
        a.play(b.song(0).unwrap());
        a.effect(b.effect(0).unwrap());
        a.effect(&sounds::TAP);
        let mut out = alloc::vec![0i16; 2 * crate::BLOCK * 2];
        a.render(&mut out);
        a.quiet(&b.span());
        assert!(a.song().is_none());
        a.forget(&b.span());
        assert!(!a.voices.iter().any(|v| v.inside(&b.span())));
        assert!(a.effects.iter().flatten().all(|e| !b.span().contains(&(e.sfx as *const Sfx as usize))));
        // L'effetto del sistema invece suona ancora.
        assert!(a.effects.iter().flatten().count() == 1);
    }
}

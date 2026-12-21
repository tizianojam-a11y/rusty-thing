//! Il suono dell'app. Effetti e brani si scrivono con gli stessi tipi dei suoni del sistema ([`Sfx`], [`Song`], uno
//! [`Instrument`] per voce, le note come righe di tracker), si consegnano una volta con [`bank`], e poi si chiamano per
//! numero, il loro posto negli elenchi dati a [`bank`]. Li suona il sistema, col suo sintetizzatore e insieme ai suoi: dalla
//! richiesta alla cassa passano pochi millisecondi, la musica non si ferma se il gioco rallenta, e tutto va anche nella
//! trasmissione. Quando l'app si chiude i suoi suoni si spengono da soli.
//!
//! ```ignore
//! const SALTO: Sfx = Sfx { instrument: Instrument::new(Wave::Pulse(0.25), Envelope::pluck(80.0), 0.4), notes: "C5 G5", step_ms: 25.0, volume: 1.0, pan: 0.0, under: None };
//! sound::bank(&[&SALTO], &[&TEMA]).ok();
//! sound::music(0);
//! sound::effect_with(0, Play { pan: -0.5, ..Play::NORMAL });
//! ```

use crate::sys;
use rusty_abi::{Error, sound as op};
pub use rusty_audio::{
    Play,
    seq::{Sfx, Song, Track},
    sounds::Cue,
    synth::{Envelope, Instrument, Wave},
};

/// Consegna al sistema la banca dei suoni, al posto di quella di prima: questi effetti e questi brani, che poi si
/// chiamano col loro posto negli elenchi. [`Error::Format`] se qualcosa non sta nel formato, [`Error::Full`] se è troppo
/// grande ([`op::MOST`] byte, 64 effetti, 16 brani, 128 tracce in tutto).
#[cfg(feature = "alloc")]
pub fn bank(effects: &[&Sfx], songs: &[&Song]) -> Result<(), Error> {
    let n = rusty_audio::bank::write(effects, songs, &mut []);
    if n > op::MOST as usize {
        return Err(Error::Full);
    }
    let mut bytes = alloc::vec![0u8; n];
    rusty_audio::bank::write(effects, songs, &mut bytes);
    sys::sound_bank(&bytes).map(|_| ())
}

/// Controlla una banca prima di consegnarla, nei test delle app, e se c'è la variabile `RUSTY_BANCHE` la scrive lì come
/// `<nome>.rsb`, perché l'esempio `ascolta` di rusty-audio la faccia sentire: entra nei limiti, ogni parola è una nota, una pausa o un
/// segno, e le tracce dei primi `looped` brani (quelli in giro) durano battute intere, così gli strati restano a tempo. Dice
/// che cosa non va.
#[cfg(all(feature = "alloc", not(target_os = "none")))]
pub fn check(name: &str, effects: &[&Sfx], songs: &[&Song], looped: usize) -> Result<(), alloc::string::String> {
    use alloc::format;
    let n = rusty_audio::bank::write(effects, songs, &mut []);
    if n > op::MOST as usize {
        return Err(format!("{n} byte, più di {}", op::MOST));
    }
    let mut bytes = alloc::vec![0u8; n];
    rusty_audio::bank::write(effects, songs, &mut bytes);
    let words = |text: &str| text.split_whitespace().find(|w| !matches!(*w, "." | "-" | "x") && rusty_audio::seq::step(w).is_none()).map(alloc::string::ToString::to_string);
    for (i, s) in effects.iter().enumerate() {
        if let Some(w) = words(s.notes).or_else(|| s.under.and_then(|u| words(u.1))) {
            return Err(format!("effetto {i}: {w:?} non è una nota"));
        }
    }
    for (i, song) in songs.iter().enumerate() {
        if song.tracks.len() > rusty_audio::MUSIC {
            return Err(format!("brano {i}: {} tracce, al più {}", song.tracks.len(), rusty_audio::MUSIC));
        }
        for (k, t) in song.tracks.iter().enumerate() {
            if let Some(w) = words(t.notes) {
                return Err(format!("brano {i}, traccia {k}: {w:?} non è una nota"));
            }
            let steps = t.notes.split_whitespace().count();
            if i < looped && steps % song.rows as usize != 0 {
                return Err(format!("brano {i}, traccia {k}: {steps} passi, non battute intere da {}", song.rows));
            }
        }
    }
    // E il sistema la legge davvero.
    let words = alloc::vec![0u64; rusty_audio::bank::Bank::BYTES / 8 + 1].leak();
    // SAFETY: memoria appena presa e lasciata andare, che nessuno usa più: diventa byte.
    let memory = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), words.len() * 8) };
    let bank = rusty_audio::bank::Bank::new(memory).ok_or("memoria")?;
    // SAFETY: banca nuova, che nessuno usa.
    unsafe { bank.load(&bytes) }.map_err(|e| format!("{e:?}"))?;
    if let Some(dir) = std::env::var_os("RUSTY_BANCHE") {
        let path = std::path::Path::new(&dir).join(format!("{name}.rsb"));
        std::fs::write(&path, &bytes).map_err(|e| format!("{e}"))?;
    }
    Ok(())
}

/// Suona l'effetto `i` della banca.
pub fn effect(i: usize) {
    effect_with(i, Play::NORMAL);
}

/// Suona l'effetto `i` della banca come dice `play`: più piano o più forte, a destra o a sinistra, più alto o più basso.
/// Un passo o una moneta che cambiano un poco ogni volta non stancano.
pub fn effect_with(i: usize, play: Play) {
    let (volume, pan, quarters) = words(play);
    sys::sound(op::EFFECT, i as u32, op::play(volume, pan, quarters)).ok();
}

/// Un suono del sistema: il tocco, il tasto, il cestino, lo scatto. Non serve la banca.
pub fn cue(c: Cue) {
    cue_with(c, Play::NORMAL);
}

/// Un suono del sistema, come dice `play`.
pub fn cue_with(c: Cue, play: Play) {
    let (volume, pan, quarters) = words(play);
    sys::sound(op::SYSTEM, c as u32, op::play(volume, pan, quarters)).ok();
}

fn words(play: Play) -> (u8, i8, i8) {
    ((play.volume * 128.0).clamp(0.0, 255.0) as u8, (play.pan * 127.0).clamp(-127.0, 127.0) as i8, (play.transpose * 4.0).clamp(-127.0, 127.0) as i8)
}

/// Suona il brano `i` della banca, in giro, da capo.
pub fn music(i: usize) {
    sys::sound(op::MUSIC, i as u32, 0).ok();
}

/// Ferma il brano: le note si spengono col loro rilascio.
pub fn stop() {
    sys::sound(op::MUSIC, op::NONE, 0).ok();
}

/// Suona il brano `i` una volta sola, una sigla, al posto di quello che suonava; poi silenzio.
pub fn jingle(i: usize) {
    sys::sound(op::JINGLE, i as u32, 0).ok();
}

/// Quanti strati del brano si sentono: 0 calmo, 1 pieno, 2 intenso. Cambia all'inizio della battuta dopo.
pub fn intensity(level: u8) {
    sys::sound(op::INTENSITY, level.min(2) as u32, 0).ok();
}

/// Accende o spegne il microfono. Serve il permesso `mic = yes` nella scheda dell'app, se no [`Error::Denied`].
/// Accendendo, ciò che si era sentito prima si butta; quando l'app si chiude si spegne da sé.
pub fn listen(on: bool) -> Result<(), Error> {
    sys::sound(op::LISTEN, on as u32, 0).map(|_| ())
}

/// Copia in `out` i campioni sentiti dall'ultima volta (mono, 48 kHz) e dice quanti. Il sistema ne tiene due secondi.
pub fn heard(out: &mut [i16]) -> usize {
    sys::sound_samples(op::HEARD, out.as_ptr(), out.len()).unwrap_or(0) as usize
}

/// Il picco del microfono negli ultimi 5 ms, da 0 a 32767.
pub fn level() -> u16 {
    sys::sound(op::LEVEL, 0, 0).unwrap_or(0).min(32767) as u16
}

/// Mette in coda campioni da suonare così come sono (mono, 48 kHz): ne prende quanti ci stanno, fino a un secondo in
/// tutto, e dice quanti.
pub fn tape(samples: &[i16]) -> usize {
    sys::sound_samples(op::TAPE, samples.as_ptr(), samples.len()).unwrap_or(0) as usize
}

/// Come [`tape`], ma stereo: sinistro e destro alternati (`values` pari). Ne prende quante coppie ci stanno, e dice
/// quanti valori.
pub fn tape_stereo(values: &[i16]) -> usize {
    sys::sound_samples(op::TAPE_STEREO, values.as_ptr(), values.len() & !1).unwrap_or(0) as usize
}

/// Quanti campioni (o coppie) del nastro sono ancora da suonare: dice anche dove si è arrivati davvero.
pub fn tape_left() -> u32 {
    sys::sound(op::TAPE_LEFT, 0, 0).unwrap_or(0)
}

/// Ferma il nastro: ciò che resta in coda si butta.
pub fn tape_stop() {
    sys::sound(op::TAPE_STOP, 0, 0).ok();
}

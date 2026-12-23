//! Le regolazioni del suono, fra la pagina delle impostazioni, il task del suono e quello delle cuffie.
//!
//! I valori salvati stanno in `rusty_settings::Sound` ([`crate::memory`]); qui c'è la copia che leggono i task, e ciò
//! che le cuffie dicono di sé. La cassa la regola il task del suono (registri 0x32 e 0x16 del codec), le cuffie il loro
//! task (le unità del volume UAC): ognuno guarda qui a ogni giro e applica ciò che è cambiato.

use core::{
    cell::Cell,
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
};
use critical_section::Mutex;
use log::{info, warn};
use rusty_bsp::{es8311, i2c::Bus};
use rusty_rt as rt;
use rusty_settings::Sound;

static SPEAKER: AtomicU8 = AtomicU8::new(Sound::DEFAULT.speaker);
static MUTED: AtomicBool = AtomicBool::new(false);
static CLICKS: AtomicBool = AtomicBool::new(true);
static MIC: AtomicU8 = AtomicU8::new(Sound::DEFAULT.mic);

/// Le regolazioni salvate, all'avvio.
pub fn load(s: &Sound) {
    SPEAKER.store(s.speaker.min(100), Ordering::Release);
    MUTED.store(s.muted, Ordering::Release);
    CLICKS.store(s.clicks, Ordering::Release);
    MIC.store(s.mic.min(Sound::MIC_MAX), Ordering::Release);
}

/// Il volume della cassa in percentuale.
pub fn speaker() -> u8 {
    SPEAKER.load(Ordering::Acquire)
}

pub fn set_speaker(percent: u8) {
    let percent = percent.min(100);
    SPEAKER.store(percent, Ordering::Release);
    crate::memory::change(|s| s.sound.speaker = percent);
}

/// Il muto, per la cassa e per le cuffie.
pub fn muted() -> bool {
    MUTED.load(Ordering::Acquire)
}

pub fn set_muted(on: bool) {
    MUTED.store(on, Ordering::Release);
    crate::memory::change(|s| s.sound.muted = on);
}

/// I suoni dei tocchi, dei tasti e degli avvisi del sistema.
pub fn clicks() -> bool {
    CLICKS.load(Ordering::Acquire)
}

pub fn set_clicks(on: bool) {
    CLICKS.store(on, Ordering::Release);
    crate::memory::change(|s| s.sound.clicks = on);
}

/// Il guadagno del microfono del tablet, in gradini da 6 dB: da 0 a [`Sound::MIC_MAX`].
pub fn mic() -> u8 {
    MIC.load(Ordering::Acquire)
}

pub fn set_mic(step: u8) {
    let step = step.min(Sound::MIC_MAX);
    MIC.store(step, Ordering::Release);
    crate::memory::change(|s| s.sound.mic = step);
}

/// Il registro del volume del DAC per una percentuale: 100 è 0 dB (0xBF), ogni punto mezzo dB, 0 è muto.
/// L'80 per cento è il −10 dB di sempre (0xAB).
pub const fn dac(percent: u8, muted: bool) -> u8 {
    let p = if percent > 100 { 100 } else { percent };
    if muted || p == 0 { 0 } else { 0xBF - (100 - p) }
}

/// Il registro del guadagno del microfono: il gradino nei bit 2:0 (0 dB, 6, …, 42; `es8311_set_mic_gain` di
/// Espressif), col bit 5 acceso come lo lascia `es8311_open` (0x24 = 24 dB), che è il valore provato.
pub const fn pga(step: u8) -> u8 {
    0x20 | if step > Sound::MIC_MAX { Sound::MIC_MAX } else { step }
}

// Le prove, mentre si compila: il volume di sempre, i due estremi, il muto, il guadagno di partenza.
const _: () = assert!(dac(80, false) == 0xAB && dac(100, false) == 0xBF && dac(1, false) == 0xBF - 99);
const _: () = assert!(dac(0, false) == 0 && dac(80, true) == 0 && dac(200, false) == 0xBF);
const _: () = assert!(pga(4) == 0x24 && pga(0) == 0x20 && pga(9) == 0x27);

/// Ciò che è già scritto nel codec: volume del DAC e guadagno del microfono. `0xFFFF` = niente ancora.
static WRITTEN: Mutex<Cell<(u16, u16)>> = Mutex::new(Cell::new((0xFFFF, 0xFFFF)));

/// Scrive nel codec ciò che è cambiato. La chiama il task principale a ogni quadro (sul core 0 col bus I2C, e con la
/// pila larga: quella del suono non ha posto); non fa niente finché il task del suono non ha configurato il codec.
pub fn apply(bus: &'static Bus) {
    if !crate::sound::codec_ready() {
        return;
    }
    let (dac_was, pga_was) = critical_section::with(|cs| WRITTEN.borrow(cs).get());
    let dac = dac(speaker(), muted());
    if dac_was != dac as u16 {
        match rt::block_on(es8311::volume(bus, dac)) {
            Ok(()) => info!("cassa: volume del DAC {dac:#04x} ({} per cento{})", speaker(), if muted() { ", muto" } else { "" }),
            Err(e) => warn!("cassa: il volume non si scrive ({e:?})"),
        }
    }
    let pga = pga(mic());
    if pga_was != pga as u16 {
        match rt::block_on(es8311::mic_gain(bus, pga)) {
            Ok(()) => info!("microfono: guadagno {} dB (registro {pga:#04x})", 6 * (pga & 7) as u32),
            Err(e) => warn!("microfono: il guadagno non si scrive ({e:?})"),
        }
    }
    critical_section::with(|cs| WRITTEN.borrow(cs).set((dac as u16, pga as u16)));
}

/// Le cuffie collegate, come le dice il loro task.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Phones {
    pub vendor: u16,
    pub product: u16,
    /// Il nome del prodotto, in ASCII.
    pub name: [u8; 24],
    pub name_len: u8,
    /// Hanno l'uscita, e il volume in percentuale se si regola.
    pub output: bool,
    pub volume: Option<u8>,
    /// Hanno il microfono, e il suo guadagno in percentuale se si regola, coi decimi di dB di adesso.
    pub mic: bool,
    pub gain: Option<(u8, i16)>,
}

impl Phones {
    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.name_len as usize]).unwrap_or("")
    }
}

static PHONES: Mutex<Cell<Option<Phones>>> = Mutex::new(Cell::new(None));
/// Ciò che la pagina chiede alle cuffie: volume e guadagno in percentuale, [`NONE`] se niente.
static WANT_VOLUME: AtomicU8 = AtomicU8::new(NONE);
static WANT_GAIN: AtomicU8 = AtomicU8::new(NONE);
const NONE: u8 = u8::MAX;

/// Le cuffie collegate, se ce ne sono.
pub fn phones() -> Option<Phones> {
    critical_section::with(|cs| PHONES.borrow(cs).get())
}

/// Il task delle cuffie dice com'è fatto ciò che è collegato (`None`: staccato).
pub fn set_phones(p: Option<Phones>) {
    critical_section::with(|cs| PHONES.borrow(cs).set(p));
    if p.is_none() {
        WANT_VOLUME.store(NONE, Ordering::Release);
        WANT_GAIN.store(NONE, Ordering::Release);
    }
}

/// Cambia ciò che le cuffie dicono di sé, se ci sono.
pub fn update_phones(f: impl FnOnce(&mut Phones)) {
    critical_section::with(|cs| {
        let cell = PHONES.borrow(cs);
        if let Some(mut p) = cell.get() {
            f(&mut p);
            cell.set(Some(p));
        }
    });
}

/// La pagina chiede questo volume alle cuffie.
pub fn ask_phones_volume(percent: u8) {
    WANT_VOLUME.store(percent.min(100), Ordering::Release);
}

/// La pagina chiede questo guadagno al microfono delle cuffie.
pub fn ask_phones_gain(percent: u8) {
    WANT_GAIN.store(percent.min(100), Ordering::Release);
}

/// Per il task delle cuffie: il volume chiesto dalla pagina, una volta sola.
pub fn take_phones_volume() -> Option<u8> {
    Some(WANT_VOLUME.swap(NONE, Ordering::AcqRel)).filter(|&v| v != NONE)
}

pub fn take_phones_gain() -> Option<u8> {
    Some(WANT_GAIN.swap(NONE, Ordering::AcqRel)).filter(|&v| v != NONE)
}

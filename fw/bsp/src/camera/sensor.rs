//! Il sensore OV02C10, sull'I2C della scheda.
//!
//! Fonti: la tabella e i tempi dal firmware di fabbrica (`super::table`, struttura del formato al file
//! 0x86030); esposizione e guadagni dal driver di Linux (`drivers/media/i2c/ov02c10.c`).

use super::table::INIT;
use crate::i2c::Bus;
use esp_hal::i2c::master::Error;

const ADDRESS: u8 = 0x36;
const CHIP: u16 = 0x300A;
const CHIP_IS: [u8; 2] = [0x56, 0x02];
const RESET: u16 = 0x0103;
const STREAM: u16 = 0x0100;
const LENGTH: u16 = 0x380E;
const EXPOSURE: u16 = 0x3501;
const ANALOG: u16 = 0x3508;
const DIGITAL: u16 = 0x350A;

/// Righe di un quadro, comprese quelle vuote (VTS, registri 380E/380F della tabella).
pub const LINES: u16 = 0x048C;
/// L'esposizione non può occupare le ultime righe del quadro.
pub const EXPOSURE_MAX: u16 = LINES - MARGIN;
const MARGIN: u16 = 8;
/// Al buio il quadro si può allungare fino al doppio: 15 al secondo.
pub const EXPOSURE_SLOW: u16 = 2 * LINES - MARGIN;
pub const EXPOSURE_MIN: u16 = 4;
/// Guadagno analogico in sedicesimi: 16 è 1x.
pub const ANALOG_MIN: u8 = 0x10;
pub const ANALOG_MAX: u8 = 0xF8;

#[derive(Debug)]
pub enum Fault {
    Bus(Error),
    /// Risponde un altro sensore.
    Other([u8; 2]),
}

impl From<Error> for Fault {
    fn from(e: Error) -> Self {
        Self::Bus(e)
    }
}

async fn write<const N: usize>(bus: &Bus, at: u16, data: [u8; N]) -> Result<(), Error> {
    let mut out = [0; 6];
    out[..2].copy_from_slice(&at.to_be_bytes());
    out[2..2 + N].copy_from_slice(&data);
    bus.lock().await.write_async(ADDRESS, &out[..2 + N]).await
}

/// Controlla che sia lui, e lo riavvia.
pub async fn init(bus: &Bus) -> Result<(), Fault> {
    let mut id = [0; 2];
    bus.lock().await.write_read_async(ADDRESS, &CHIP.to_be_bytes(), &mut id).await?;
    if id != CHIP_IS {
        return Err(Fault::Other(id));
    }
    write(bus, RESET, [1]).await?;
    Ok(())
}

/// Il formato dell'immagine, dieci millesimi dopo [`init`]: la tabella di fabbrica non dice quanto
/// aspettare, e Linux ne dà 5 dopo il riavvio dal piedino. Poi manca solo [`stream`].
pub async fn load(bus: &Bus) -> Result<(), Fault> {
    for (at, value) in INIT {
        write(bus, at, [value]).await?;
    }
    Ok(())
}

pub async fn stream(bus: &Bus, on: bool) -> Result<(), Error> {
    write(bus, STREAM, [on as u8]).await
}

/// Per quante righe la luce entra, e per quante entrava. Vale dal quadro dopo. Oltre [`EXPOSURE_MAX`]
/// si allunga il quadro.
pub async fn set_exposure(bus: &Bus, lines: u16, before: u16) -> Result<(), Error> {
    let lines = lines.clamp(EXPOSURE_MIN, EXPOSURE_SLOW);
    let (long, was) = (LINES.max(lines + MARGIN), LINES.max(before + MARGIN));
    // L'esposizione deve sempre stare nel quadro: lui si allunga prima, e si accorcia dopo.
    if long > was {
        write(bus, LENGTH, long.to_be_bytes()).await?;
    }
    write(bus, EXPOSURE, lines.to_be_bytes()).await?;
    if long < was {
        write(bus, LENGTH, long.to_be_bytes()).await?;
    }
    Ok(())
}

/// Guadagno analogico, in sedicesimi.
pub async fn set_analog(bus: &Bus, gain: u8) -> Result<(), Error> {
    write(bus, ANALOG, ((gain.clamp(ANALOG_MIN, ANALOG_MAX) as u16) << 4).to_be_bytes()).await
}

/// Guadagno digitale, in millesimi e ventiquattro: 1024 è 1x.
pub async fn set_digital(bus: &Bus, gain: u16) -> Result<(), Error> {
    let [_, a, b, c] = ((gain.clamp(0x400, 0x3FFF) as u32) << 6).to_be_bytes();
    write(bus, DIGITAL, [a, b, c]).await
}

//! Codec audio ES8311 su I2C 0x18: DAC per la cassa e ADC per il microfono, I2S slave, 16 bit,
//! 16 kHz con MCLK a 4,096 MHz (256 volte la frequenza di campionamento).
//!
//! Registri e ordine presi dal driver di Espressif, non inventati:
//! esp-adf `components/esp_codec_dev/device/es8311/es8311.c` (`es8311_open`, `es8311_start`,
//! `es8311_config_fmt`, `es8311_config_sample`, riga 4096000/16000 della tabella dei clock).

use esp_hal::{Blocking, delay::Delay, i2c::master::{Error, I2c}};

const ADDR: u8 = 0x18;
/// Registro del volume del DAC: 0x00 = -95,5 dB, 0xFF = +32 dB, passi da 0,5 dB; 0xBF = 0 dB.
const REG_DAC_VOLUME: u8 = 0x32;

#[rustfmt::skip]
const INIT: [(u8, u8); 46] = [
    // es8311_open: reset degli stati interni e riferimenti analogici
    (0x0D, 0xFA), (0x44, 0x08), (0x44, 0x08), (0x01, 0x30), (0x02, 0x00), (0x03, 0x10),
    (0x16, 0x24), (0x04, 0x10), (0x05, 0x00), (0x0B, 0x00), (0x0C, 0x00), (0x10, 0x1F),
    (0x11, 0x7F), (0x00, 0x80),
    // clock dal pin MCLK, non invertito
    (0x01, 0x3F), (0x13, 0x10), (0x1B, 0x0A), (0x1C, 0x6A),
    // 0x44 = 0x08: il microfono NON riceve una copia interna del DAC, altrimenti la prova mentirebbe
    (0x44, 0x08),
    // clock 4096000/16000: pre_div 1, x1, adc_div 1, dac_div 1, osr 0x10/0x20, lrck 0x00FF, bclk_div 4
    (0x02, 0x00), (0x05, 0x00), (0x03, 0x10), (0x04, 0x20), (0x07, 0x00), (0x08, 0xFF), (0x06, 0x03),
    // formato I2S standard, 16 bit, in entrambi i versi
    (0x09, 0x0C), (0x0A, 0x0C),
    // es8311_start
    (0x00, 0x80), (0x01, 0x3F), (0x09, 0x0C), (0x0A, 0x0C), (0x17, 0xBF), (0x0E, 0x02),
    (0x12, 0x00), (0x14, 0x1A), (0x0D, 0x01), (0x15, 0x40), (0x37, 0x08), (0x45, 0x00),
    // volume a -10 dB; microfono analogico con 24 dB di guadagno (valore di es8311_open)
    (REG_DAC_VOLUME, 0xAB), (0x16, 0x24),
    // niente silenziamento del DAC (bit 6:5 di 0x31 a zero)
    (0x31, 0x00),
    // i registri dei formati vanno confermati dopo l'accensione
    (0x09, 0x0C), (0x0A, 0x0C), (0x00, 0x80),
];

/// Va chiamata con MCLK già attivo.
pub fn init(i2c: &mut I2c<'_, Blocking>, delay: &Delay) -> Result<(), Error> {
    for (reg, val) in INIT {
        i2c.write(ADDR, &[reg, val])?;
        delay.delay_millis(1);
    }
    Ok(())
}

pub fn read(i2c: &mut I2c<'_, Blocking>, reg: u8) -> Result<u8, Error> {
    let mut b = [0u8];
    i2c.write_read(ADDR, &[reg], &mut b)?;
    Ok(b[0])
}

/// Con `true` il canale destro in ingresso diventa una copia interna di ciò che riceve il DAC
/// (`es8311_open`: 0x44 = 0x58, "ADCL + DACR"); con `false` torna il solo microfono (0x08).
pub fn dac_reference(i2c: &mut I2c<'_, Blocking>, on: bool) -> Result<(), Error> {
    i2c.write(ADDR, &[0x44, if on { 0x58 } else { 0x08 }])
}

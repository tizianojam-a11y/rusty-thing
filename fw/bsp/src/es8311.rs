//! Codec audio ES8311 su I2C 0x18 (il bus del touch e della camera): il DAC della cassa, I2S slave, 16 bit,
//! 48 kHz con MCLK a 12,288 MHz (256 volte la frequenza di campionamento).
//!
//! Registri e ordine presi dal driver di Espressif, non inventati: esp-adf
//! `components/esp_codec_dev/device/es8311/es8311.c` (`es8311_open`, `es8311_start`, `es8311_config_fmt`,
//! `es8311_config_sample`). La sequenza è quella provata sulla scheda a 16 kHz in `fw/audio`; per 48 kHz la riga della
//! tabella dei clock `{12288000, 48000, 0x01, 0x01, 0x01, 0x01, 0x00, 0x00, 0xff, 0x04, 0x10, 0x10}` cambia solo
//! `dac_osr` (registro 0x04: 0x10 invece di 0x20).

use esp_hal::i2c::master::Error;

use crate::i2c::Bus;

const ADDR: u8 = 0x18;
/// Registro del volume del DAC: 0x00 = -95,5 dB, 0xFF = +32 dB, passi da 0,5 dB; 0xBF = 0 dB.
const REG_DAC_VOLUME: u8 = 0x32;
/// L'identità del chip: 0x83 0x11.
const REG_ID: [u8; 2] = [0xFD, 0xFE];

#[rustfmt::skip]
const INIT: [(u8, u8); 46] = [
    // es8311_open: reset degli stati interni e riferimenti analogici
    (0x0D, 0xFA), (0x44, 0x08), (0x44, 0x08), (0x01, 0x30), (0x02, 0x00), (0x03, 0x10),
    (0x16, 0x24), (0x04, 0x10), (0x05, 0x00), (0x0B, 0x00), (0x0C, 0x00), (0x10, 0x1F),
    (0x11, 0x7F), (0x00, 0x80),
    // clock dal pin MCLK, non invertito
    (0x01, 0x3F), (0x13, 0x10), (0x1B, 0x0A), (0x1C, 0x6A),
    // il microfono non riceve una copia interna del DAC
    (0x44, 0x08),
    // clock 12288000/48000: pre_div 1, x1, adc_div 1, dac_div 1, adc_osr 0x10, dac_osr 0x10, lrck 0x00FF, bclk_div 4
    (0x02, 0x00), (0x05, 0x00), (0x03, 0x10), (0x04, 0x10), (0x07, 0x00), (0x08, 0xFF), (0x06, 0x03),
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

/// Configura il codec e ne restituisce l'identità. Va chiamata con MCLK già attivo. Il bus si prende per un registro
/// alla volta, e tra uno e l'altro `pause` aspetta 1 ms come Espressif: il touch non aspetta mai più di una scrittura.
pub async fn init(bus: &Bus, pause: impl Fn()) -> Result<[u8; 2], Error> {
    let id = [read(bus, REG_ID[0]).await?, read(bus, REG_ID[1]).await?];
    for (reg, val) in INIT {
        bus.lock().await.write_async(ADDR, &[reg, val]).await?;
        pause();
    }
    Ok(id)
}

pub async fn read(bus: &Bus, reg: u8) -> Result<u8, Error> {
    let mut b = [0u8];
    bus.lock().await.write_read_async(ADDR, &[reg], &mut b).await?;
    Ok(b[0])
}

/// Volume del DAC, da 0 (muto) a 255 (+32 dB); 0xBF è 0 dB.
pub async fn volume(bus: &Bus, value: u8) -> Result<(), Error> {
    bus.lock().await.write_async(ADDR, &[REG_DAC_VOLUME, value]).await
}

//! Codec audio ES8311 su I2C 0x18 (il bus del touch e della camera): il DAC della cassa, I2S slave, 16 bit,
//! 48 kHz con MCLK a 12,288 MHz (256 volte la frequenza di campionamento).
//!
//! Registri e ordine presi dal driver di Espressif, non inventati: esp-adf
//! `components/esp_codec_dev/device/es8311/es8311.c` (`es8311_open`, `es8311_start`, `es8311_config_fmt`,
//! `es8311_config_sample`). La sequenza è quella provata sulla scheda a 16 kHz in `fw/audio`; per 48 kHz la riga della
//! tabella dei clock `{12288000, 48000, 0x01, 0x01, 0x01, 0x01, 0x00, 0x00, 0xff, 0x04, 0x10, 0x10}` cambia solo
//! `dac_osr` (registro 0x04: 0x10 invece di 0x20).
//!
//! Il significato dei registri è dal foglio dati Everest (ES8311 DS, tabelle dei registri) e dalla ES8311 User Guide
//! Rev 1.11 (cap. 10–11). Il DAC è uno solo, mono: prende il canale sinistro della porta seriale (registro 0x09, bit 7 a
//! 0, User Guide 11.1). Per questo `fw/system/src/sound.rs` manda in tutti e due i canali la media dei due.

use esp_hal::i2c::master::Error;

use crate::i2c::Bus;

const ADDR: u8 = 0x18;
/// Registro del volume del DAC: 0x00 = -95,5 dB, 0xFF = +32 dB, passi da 0,5 dB; 0xBF = 0 dB.
const REG_DAC_VOLUME: u8 = 0x32;
/// L'identità del chip: 0x83 0x11.
const REG_ID: [u8; 2] = [0xFD, 0xFE];

#[rustfmt::skip]
const INIT: [(u8, u8); 47] = [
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
    // rampa morbida del volume: 0,25 dB ogni 32 campioni (10 dB in 27 ms), EQ del DAC escluso come prima (bit 3).
    // Dopo il volume iniziale, che così arriva subito: la rampa avanza col clock dell'I2S e sfumerebbe il primo suono.
    (REG_RAMP, RAMP),
];

/// Rampa del volume e del DRC (bit 7:4) ed esclusione dell'EQ del DAC (bit 3, 1 = escluso).
const REG_RAMP: u8 = 0x37;
/// 4 = 0,25 dB ogni 32 LRCK; 0x08 = EQ escluso. Il formato dei coefficienti dell'EQ non è pubblicato.
const RAMP: u8 = 0x48;

/// I registri da rileggere dopo l'avvio, col valore atteso: formato in ingresso e in uscita, silenziamento, volume,
/// rampa, ritorno dei dati su ASDOUT.
pub const CHECK: [(u8, u8); 6] = [(0x09, 0x0C), (0x0A, 0x0C), (0x31, 0x00), (REG_DAC_VOLUME, 0xAB), (REG_RAMP, RAMP), (0x44, 0x08)];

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

/// Rilegge [`CHECK`]: quanti registri hanno il valore atteso, e il primo diverso (registro, letto).
pub async fn check(bus: &Bus) -> Result<(usize, Option<(u8, u8)>), Error> {
    let (mut good, mut first) = (0, None);
    for (reg, want) in CHECK {
        let got = read(bus, reg).await?;
        if got == want {
            good += 1;
        } else if first.is_none() {
            first = Some((reg, got));
        }
    }
    Ok((good, first))
}

/// Manda su ASDOUT i dati che entrano da DSDIN, sinistro e destro ("digital feedback", User Guide 10.4, registro 0x44
/// bit 6:4 = 6): l'ingresso del DAC prima di volume e DRC. Serve alla prova della cassa senza cassa.
/// `on` a falso torna al valore dell'avvio.
pub async fn feedback(bus: &Bus, on: bool) -> Result<(), Error> {
    bus.lock().await.write_async(ADDR, &[0x44, if on { 0x68 } else { 0x08 }]).await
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

/// Guadagno del microfono analogico (registro 0x16): il gradino nei bit 2:0, da 0 dB a 42 dB a passi di 6
/// (`es8311_set_mic_gain` di esp-adf); `es8311_open` ci scrive 0x24, cioè 24 dB.
pub async fn mic_gain(bus: &Bus, value: u8) -> Result<(), Error> {
    bus.lock().await.write_async(ADDR, &[0x16, value]).await
}

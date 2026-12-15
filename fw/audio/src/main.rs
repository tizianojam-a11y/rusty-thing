//! rusty-audio: c'è una cassa? Suona due note a volume basso e ascolta dal microfono.
//!
//! Per ogni nota misura il microfono in tre fasi: silenzio, nota con amplificatore SPENTO
//! (controllo: quanto passa per via elettrica), nota con amplificatore ACCESO. Se la nota compare
//! solo nell'ultima, è arrivata attraverso l'aria: cassa e microfono ci sono entrambi.
//! Prima, come controllo, il codec rimanda indietro internamente la nota che riceve: prova che
//! I2S e DAC funzionano. Si ferma da solo dopo `ROUNDS` giri e resta un misuratore del microfono.
//!
//! Pin dal firmware di fabbrica (vedi docs/hardware.md): I2S MCLK 13, BCLK 12, WS 10, DOUT 9,
//! DIN 48; amplificatore GPIO11 attivo alto.

#![no_std]
#![no_main]

mod es8311;

use core::f32::consts::PI;
use esp_backtrace as _;
use esp_hal::{
    Blocking,
    delay::Delay,
    dma_rx_stream_buffer, dma_tx_stream_buffer,
    gpio::{Level, Output, OutputConfig},
    i2c::master::{Config as I2cConfig, I2c},
    i2s::master::{Channels, DataFormat, I2s, TdmConfig, TdmUnitConfig},
    main,
    time::{Duration, Instant, Rate},
    usb::usb_serial_jtag::{Config as UsbConfig, TxConfig, UsbSerialJtag, UsbSerialJtagTx},
};
use log::info;
use static_cell::StaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

const RATE: u32 = 16_000;
const ROUNDS: u32 = 24;
/// Ampiezza digitale della nota: metà del massimo, poi il DAC toglie altri 10 dB.
const AMPLITUDE: f32 = 0.5;

/// Seno per |x| <= pi: serie di Taylor, errore sotto 1e-3. Basta per una nota di prova.
fn sin(x: f32) -> f32 {
    let x2 = x * x;
    x * (1.0 - x2 / 6.0 * (1.0 - x2 / 20.0 * (1.0 - x2 / 42.0 * (1.0 - x2 / 72.0 * (1.0 - x2 / 110.0)))))
}

/// Una nota con un numero intero di campioni per periodo.
struct Tone {
    period: usize,
    table: [f32; 32],
}

impl Tone {
    fn new(period: usize) -> Self {
        let mut table = [0.0; 32];
        for (i, v) in table.iter_mut().take(period).enumerate() {
            let a = 2.0 * PI * i as f32 / period as f32;
            *v = sin(if a > PI { a - 2.0 * PI } else { a });
        }
        Self { period, table }
    }
    fn hz(&self) -> u32 {
        RATE / self.period as u32
    }
    fn at(&self, n: usize) -> f32 {
        self.table[n % self.period]
    }
}

/// Livelli misurati dal microfono, in unità del campione a 16 bit (massimo 32767).
#[derive(Default)]
struct Level16 {
    /// Ampiezza della componente alla frequenza della nota.
    tone: f32,
    /// Valore efficace di tutto il segnale, tolta la componente continua.
    rms: f32,
    samples: u32,
}

fn sqrt(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut r = if x > 1.0 { x } else { 1.0 };
    for _ in 0..40 {
        r = 0.5 * (r + x / r);
    }
    r
}

#[main]
fn main() -> ! {
    let p = esp_hal::init(esp_hal::Config::default());
    // Attesa breve sulla seriale: un log lento farebbe svuotare il buffer audio.
    static LOG_TX: StaticCell<UsbSerialJtagTx<'static, Blocking>> = StaticCell::new();
    let (_, mut log_tx) =
        UsbSerialJtag::new(p.USB_DEVICE, p.GPIO25, p.GPIO24, UsbConfig::default())
            .expect("USB")
            .split();
    log_tx
        .apply_config(&TxConfig::default().with_timeout(Duration::from_millis(2)))
        .expect("timeout USB");
    esp_log::init(LOG_TX.init(log_tx));
    let delay = Delay::new();

    let mut amp = Output::new(p.GPIO11, Level::Low, OutputConfig::default());
    let _backlight = Output::new(p.GPIO23, Level::Low, OutputConfig::default());

    let unit = TdmUnitConfig::new_tdm_philips()
        .with_sample_rate(Rate::from_hz(RATE))
        .with_channels(Channels::STEREO)
        .with_data_format(DataFormat::Data16Channel16);
    let i2s = I2s::new(
        p.I2S0,
        p.DMA_CH0,
        TdmConfig::new_tdm_philips()
            .with_tx_config(unit)
            .with_rx_config(unit)
            // Il ricevitore usa gli stessi BCLK e WS del trasmettitore.
            .with_signal_loopback(true),
    )
    .expect("I2S")
    .with_mclk(p.GPIO13);
    let tx = i2s.i2s_tx.with_bclk(p.GPIO12).with_ws(p.GPIO10).with_dout(p.GPIO9).build();
    let rx = i2s.i2s_rx.with_din(p.GPIO48).build();

    let Ok(mut rx) = rx.read(dma_rx_stream_buffer!(16 * 1024, 1024)) else { panic!("DMA rx") };
    let Ok(mut tx) = tx.write(dma_tx_stream_buffer!(16 * 1024, 1024)) else { panic!("DMA tx") };

    let mut i2c = I2c::new(p.I2C0, I2cConfig::default())
        .expect("I2C")
        .with_sda(p.GPIO7)
        .with_scl(p.GPIO8);

    let mut inbuf = [0u8; 1024];

    // Manda `ms` di nota (o silenzio) e analizza ciò che arriva, saltando i primi 300 ms:
    // coprono i buffer DMA e l'accensione dell'amplificatore.
    let mut play = |tone: &Tone, on: bool, ms: u32, right: bool| -> Level16 {
        let total = (RATE * ms / 1000) as usize;
        let skip = (RATE * 300 / 1000) as usize;
        let fade = (RATE / 100) as usize;
        let quarter = tone.period / 4;
        let (mut sent, mut got) = (0usize, 0usize);
        let (mut s, mut c, mut sum, mut sq) = (0f32, 0f32, 0f32, 0f32);
        let mut n = 0usize;
        let t = Instant::now();
        while got < total && t.elapsed().as_millis() < ms as u64 * 3 {
            if tx.available_bytes() >= 256 {
                tx.push_with(|b| {
                    let len = b.len().min(1024) & !3;
                    for f in b[..len].chunks_exact_mut(4) {
                        let env = (sent.min(total.saturating_sub(sent)).min(fade)) as f32 / fade as f32;
                        let gain = if on { env * AMPLITUDE * 32767.0 } else { 0.0 };
                        let v = ((tone.at(sent) * gain) as i16).to_le_bytes();
                        f.copy_from_slice(&[v[0], v[1], v[0], v[1]]);
                        sent += 1;
                    }
                    len
                });
            }
            let k = rx.pop(&mut inbuf) & !3;
            for f in inbuf[..k].chunks_exact(4) {
                let i = if right { 2 } else { 0 };
                let v = i16::from_le_bytes([f[i], f[i + 1]]) as f32;
                // Si analizza un numero intero di periodi comuni (80 campioni) fino a 200 ms dalla fine.
                if got >= skip && got < total - fade * 20 {
                    s += v * tone.at(n);
                    c += v * tone.at(n + quarter);
                    sum += v;
                    sq += v * v;
                    n += 1;
                }
                got += 1;
            }
        }
        if n == 0 {
            return Level16::default();
        }
        let m = n as f32;
        Level16 {
            tone: 2.0 * sqrt(s * s + c * c) / m,
            rms: sqrt(sq / m - (sum / m) * (sum / m)),
            samples: n as u32,
        }
    };

    // Qualche centinaio di ms di silenzio: l'ES8311 va configurato con i clock attivi.
    let (la, si) = (Tone::new(20), Tone::new(16));
    play(&la, false, 500, false);
    match es8311::init(&mut i2c, &delay) {
        Ok(()) => info!("codec configurato"),
        Err(e) => info!("codec: errore I2C {e:?}"),
    }
    play(&la, false, 1000, false);

    // Controllo positivo: la nota arriva davvero al DAC?
    let _ = es8311::dac_reference(&mut i2c, true);
    for tone in [&la, &si] {
        let q = play(tone, false, 1100, true);
        let t = play(tone, true, 1100, true);
        info!("CONTROLLO {} Hz, copia interna del DAC: silenzio {:.1}, nota {:.1}", tone.hz(), q.tone, t.tone);
    }
    let _ = es8311::dac_reference(&mut i2c, false);

    for round in 1..=ROUNDS {
        info!("===== giro {round} di {ROUNDS} =====");
        if round == 1 {
            for r in [0x00u8, 0x01, 0x06, 0x09, 0x0A, 0x0D, 0x0E, 0x12, 0x14, 0x16, 0x32, 0x44] {
                info!("ES8311 reg {r:#04x} = {:#04x}", es8311::read(&mut i2c, r).unwrap_or(0xEE));
            }
        }
        for tone in [&la, &si] {
            amp.set_low();
            let quiet = play(tone, false, 1100, false);
            let control = play(tone, true, 1100, false);
            play(tone, false, 300, false);
            amp.set_high();
            let quiet_on = play(tone, false, 1100, false);
            let heard = play(tone, true, 1100, false);
            play(tone, false, 300, false);
            amp.set_low();
            for (name, l) in [
                ("silenzio, ampli spento", &quiet),
                ("NOTA,     ampli spento", &control),
                ("silenzio, ampli acceso", &quiet_on),
                ("NOTA,     ampli acceso", &heard),
            ] {
                info!(
                    "{} Hz | {name}: alla nota {:>8.1}  rumore totale {:>8.1}  ({} campioni)",
                    tone.hz(), l.tone, l.rms, l.samples
                );
            }
        }
    }
    amp.set_low();
    info!("prova finita, amplificatore spento: ora misuro solo il microfono");
    loop {
        let l = play(&la, false, 900, false);
        info!("microfono: livello {:.1}", l.rms);
    }
}

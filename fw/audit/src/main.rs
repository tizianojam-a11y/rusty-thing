//! rusty-audit: inventario dell'hardware. Interroga i componenti della scheda e scrive l'esito
//! sulla USB-Serial/JTAG. Fa solo letture d'identità: non scrive su microSD, C6 o eFuse e non
//! emette suoni (l'amplificatore resta spento).
//!
//! Pin letti dal firmware di fabbrica (`factory/factory.bin`, indirizzi nell'immagine dell'app):
//! I2C 7/8 (`bsp_i2c_init`, 0x4802c276), I2S 13/12/10/9/48 (`bsp_audio_init`, 0x4802c2dc),
//! amplificatore 11 (`bsp_audio_codec_speaker_init`, 0x4802c652), Ethernet MDC 31, MDIO 52,
//! reset 51 (0x480690ea), microSD sullo slot 0 con LDO4 (0x4802c4a8), RS485 26/27 (0x48036cb4).
//! Pin del C6 (18/19/14-17, reset 54) e della batteria (53): forum Home Assistant, da verificare.

#![no_std]
#![no_main]

mod bitbus;

use bitbus::{Mdio, SdBus, arg_of};
use esp_backtrace as _;
use esp_hal::{
    Blocking,
    analog::adc::{Adc, AdcConfig, Attenuation},
    delay::Delay,
    gpio::{Flex, Input, InputConfig, Level, Output, OutputConfig, Pull},
    i2c::master::{Config as I2cConfig, I2c},
    main,
    psram::{Psram, PsramConfig},
    time::Instant,
    tsens::{Config as TsensConfig, TemperatureSensor},
};
use log::info;

esp_bootloader_esp_idf::esp_app_desc!();

/// Accende il regolatore interno 4, che alimenta microSD e GPIO39-48, a 3,3 V.
/// Stessi campi e stesso ordine di `chip_setup` in esp-hal 1.3.0 (`src/sdmmc/esp32p4.rs`).
fn ldo4_on(delay: &Delay) {
    // SAFETY: indirizzo fisso del PMU nel PAC; si toccano solo i due registri del regolatore 4,
    // che nessun altro usa in questo programma.
    let pmu = unsafe { &*esp32p4::PMU::PTR };
    pmu.ext_ldo_p1_0p2a_ana().modify(|_, w| {
        w.ana_0p2a_en_cur_lim_1().set_bit();
        w.ana_0p2a_en_vdet_1().set_bit()
    });
    pmu.ext_ldo_p1_0p2a().modify(|_, w| {
        w._0p2a_force_tieh_sel_1().set_bit();
        // SAFETY: 0 seleziona il bit `tieh`, valore documentato nel driver di esp-hal.
        unsafe { w._0p2a_tieh_sel_1().bits(0) };
        w._0p2a_tieh_1().set_bit();
        w._0p2a_xpd_1().set_bit()
    });
    delay.delay_micros(500);
    pmu.ext_ldo_p1_0p2a_ana()
        .modify(|_, w| w.ana_0p2a_en_cur_lim_1().clear_bit());
    delay.delay_millis(20);
}

fn psram_test(ptr: *mut u32, bytes: usize) {
    let n = bytes / 4;
    let pat = |i: usize| (i as u32).wrapping_mul(0x9E37_79B9) ^ 0xA5A5_5A5A;
    let t = Instant::now();
    for i in 0..n {
        // SAFETY: `ptr..ptr+bytes` è tutta la PSRAM data da `raw_parts`, che nessun altro usa.
        unsafe { ptr.add(i).write_volatile(pat(i)) };
    }
    let w = t.elapsed().as_micros();
    let t = Instant::now();
    let mut bad = 0u32;
    for i in 0..n {
        // SAFETY: come sopra; ogni parola è stata scritta nel ciclo precedente.
        bad += (unsafe { ptr.add(i).read_volatile() } != pat(i)) as u32;
    }
    let r = t.elapsed().as_micros();
    info!(
        "PSRAM: {} MB provati tutti, {bad} errori; scrittura {} MB/s, lettura {} MB/s",
        bytes >> 20,
        bytes as u64 / w,
        bytes as u64 / r
    );
}

fn i2c_audit(i2c: &mut I2c<'_, Blocking>, delay: &Delay) {
    let mut found = [0u8; 16];
    let mut n = 0;
    for a in 0x08..0x78u8 {
        if i2c.read(a, &mut [0u8; 1]).is_ok() && n < found.len() {
            found[n] = a;
            n += 1;
        }
    }
    info!("I2C (SDA 7, SCL 8): {n} indirizzi {:02x?}", &found[..n]);

    for a in [0x5Du8, 0x14] {
        let mut b = [0u8; 10];
        if i2c.write_read(a, &[0x81, 0x40], &mut b).is_ok() {
            info!(
                "touch {a:#04x}: id {:?} firmware {:#06x} risoluzione {}x{}",
                core::str::from_utf8(&b[..4]).unwrap_or("?"),
                u16::from_le_bytes([b[4], b[5]]),
                u16::from_le_bytes([b[6], b[7]]),
                u16::from_le_bytes([b[8], b[9]])
            );
        }
    }
    let mut id = [0u8; 3];
    for (i, v) in id.iter_mut().enumerate() {
        let mut b = [0u8];
        if i2c.write_read(0x18u8, &[0xFD + i as u8], &mut b).is_ok() {
            *v = b[0];
        }
    }
    info!("codec audio 0x18: id {id:02x?} (ES8311 = 83, 11)");

    for a in [0x36u8, 0x30, 0x10] {
        let mut b = [0u8; 2];
        let mut c = [0u8; 2];
        let r = i2c.write_read(a, &[0x30, 0x0A], &mut b);
        let r2 = i2c.write_read(a, &[0x31, 0x07], &mut c);
        if r.is_ok() || r2.is_ok() {
            info!("camera {a:#04x}: reg 300A {b:02x?} (OV02C10 = 56, 02), reg 3107 {c:02x?}");
        } else {
            info!("camera {a:#04x}: nessuna risposta");
        }
    }

    let (mut a, mut b) = ([0u8; 16], [0u8; 16]);
    let ra = i2c.write_read(0x32u8, &[0x10], &mut a);
    delay.delay_millis(2100);
    let rb = i2c.write_read(0x32u8, &[0x10], &mut b);
    if ra.is_ok() && rb.is_ok() {
        info!("orologio 0x32: reg 10-1F {a:02x?}");
        info!("orologio 0x32: secondi {:02x} -> {:02x} in 2,1 s, flag {:#04x}", a[0], b[0], b[13]);
    } else {
        info!("orologio 0x32: nessuna risposta");
    }
}

fn sd_audit(bus: &mut SdBus<'_>, delay: &Delay) {
    bus.idle(100);
    let _ = bus.cmd::<6>(0, 0);
    bus.idle(16);
    let v2 = bus.cmd::<6>(8, 0x1AA);
    let mut ocr = None;
    for _ in 0..50 {
        if bus.cmd::<6>(55, 0).is_none() {
            break;
        }
        if let Some(r) = bus.cmd::<6>(41, 0x40FF_8000) {
            let o = arg_of(&r);
            ocr = Some(o);
            if o >> 31 == 1 {
                break;
            }
        }
        delay.delay_millis(20);
    }
    let Some(ocr) = ocr else {
        info!("microSD: nessuna scheda risponde (CMD8 {})", v2.is_some());
        return;
    };
    info!("microSD: presente, OCR {ocr:#010x}");
    let Some(cid) = bus.cmd::<17>(2, 0) else { return };
    info!(
        "microSD: costruttore {:#04x}, nome {:?}",
        cid[1],
        core::str::from_utf8(&cid[4..9]).unwrap_or("?")
    );
    let Some(r) = bus.cmd::<6>(3, 0) else { return };
    let rca = arg_of(&r) & 0xFFFF_0000;
    if let Some(csd) = bus.cmd::<17>(9, rca) {
        let c = &csd[1..];
        if c[0] >> 6 == 1 {
            let size = ((c[7] as u32 & 0x3F) << 16) | ((c[8] as u32) << 8) | c[9] as u32;
            info!("microSD: {} MB", (size + 1) / 2);
        } else {
            info!("microSD: CSD {c:02x?}");
        }
    }
}

fn c6_audit(bus: &mut SdBus<'_>, delay: &Delay) {
    bus.idle(100);
    let _ = bus.cmd::<6>(0, 0);
    let Some(r) = bus.cmd::<6>(5, 0) else {
        info!("ESP32-C6: nessuna risposta SDIO");
        return;
    };
    let ocr = arg_of(&r);
    info!("ESP32-C6: risponde su SDIO, R4 {ocr:#010x}, {} funzioni", (ocr >> 28) & 7);
    for _ in 0..50 {
        if bus.cmd::<6>(5, ocr & 0x00FF_FFFF).is_some_and(|r| arg_of(&r) >> 31 == 1) {
            break;
        }
        delay.delay_millis(10);
    }
    let Some(r) = bus.cmd::<6>(3, 0) else { return };
    let _ = bus.cmd::<6>(7, arg_of(&r) & 0xFFFF_0000);
    let mut rd = |a: u32| bus.cmd::<6>(52, (a & 0x1_FFFF) << 9).map_or(0xFF, |r| r[4]);
    let cis = rd(9) as u32 | (rd(10) as u32) << 8 | (rd(11) as u32) << 16;
    let mut p = cis;
    for _ in 0..16 {
        let (tag, len) = (rd(p), rd(p + 1) as u32);
        if tag == 0xFF {
            break;
        }
        if tag == 0x20 {
            let m = [rd(p + 2), rd(p + 3), rd(p + 4), rd(p + 5)];
            info!(
                "ESP32-C6: costruttore {:#06x}, prodotto {:#06x} (Espressif = 0x0092)",
                u16::from_le_bytes([m[0], m[1]]),
                u16::from_le_bytes([m[2], m[3]])
            );
            return;
        }
        p += len + 2;
    }
    info!("ESP32-C6: identificativo non trovato (CIS a {cis:#x})");
}

#[main]
fn main() -> ! {
    let p = esp_hal::init(esp_hal::Config::default());
    esp_log::init_usb!(p);
    let delay = Delay::new();

    // Amplificatore e retroilluminazione spenti per tutta la prova.
    let _amp = Output::new(p.GPIO11, Level::Low, OutputConfig::default());
    let _backlight = Output::new(p.GPIO23, Level::Low, OutputConfig::default());

    let psram = Psram::new(p.PSRAM, PsramConfig::default());
    let (pp, plen) = psram.raw_parts();

    ldo4_on(&delay);

    // GT911: INT basso mentre si rilascia il reset sceglie l'indirizzo 0x5D.
    let mut tp_int = Flex::new(p.GPIO21);
    tp_int.apply_output_config(&OutputConfig::default());
    tp_int.set_low();
    tp_int.set_output_enable(true);
    let mut tp_rst = Output::new(p.GPIO22, Level::Low, OutputConfig::default());
    delay.delay_millis(10);
    tp_rst.set_high();
    delay.delay_millis(60);
    tp_int.set_output_enable(false);
    delay.delay_millis(60);

    let mut i2c = I2c::new(p.I2C0, I2cConfig::default())
        .expect("I2C")
        .with_sda(p.GPIO7)
        .with_scl(p.GPIO8);

    let mut eth_rst = Output::new(p.GPIO51, Level::Low, OutputConfig::default());
    delay.delay_millis(20);
    eth_rst.set_high();
    let mut mdio = Mdio::new(p.GPIO31, p.GPIO52);

    // D3 alto durante CMD0: altrimenti la scheda passa in modo SPI.
    let up = InputConfig::default().with_pull(Pull::Up);
    let _sd_d = (Input::new(p.GPIO39, up), Input::new(p.GPIO40, up), Input::new(p.GPIO41, up));
    let _sd_d3 = Input::new(p.GPIO42, up);
    let mut sd = SdBus::new(p.GPIO43, p.GPIO44);

    let _c6_d = (Input::new(p.GPIO14, up), Input::new(p.GPIO15, up), Input::new(p.GPIO16, up));
    let _c6_d3 = Input::new(p.GPIO17, up);
    let mut c6_rst = Output::new(p.GPIO54, Level::High, OutputConfig::default());
    let mut c6 = SdBus::new(p.GPIO18, p.GPIO19);

    let boot = Input::new(p.GPIO35, up);
    let mut tsens = TemperatureSensor::new(p.TSENS, TsensConfig::default()).expect("sensore di temperatura");
    let mut adc_cfg = AdcConfig::new();
    let mut vbat = adc_cfg.enable_pin(p.GPIO53, Attenuation::_11dB);
    let mut adc = Adc::new(p.ADC2, adc_cfg).expect("ADC2");

    let mut pass = 0;
    loop {
        pass += 1;
        info!("===== AUDIT giro {pass} =====");
        psram_test(pp.cast(), plen);
        let t = tsens.get_temperature();
        info!("chip: {:.1} gradi C", t.to_celsius().unwrap_or(t.to_uncalibrated_celsius()));
        i2c_audit(&mut i2c, &delay);

        let mut any = false;
        for a in 0..32 {
            let (id1, id2) = (mdio.read(a, 2), mdio.read(a, 3));
            if (id1 != 0xFFFF && id1 != 0) || (id2 != 0xFFFF && id2 != 0) {
                any = true;
                let _ = mdio.read(a, 1);
                let st = mdio.read(a, 1);
                info!(
                    "Ethernet: chip all'indirizzo {a}, id {id1:04x}:{id2:04x} (IP101 = 0243:0c5x), cavo {}",
                    if st & 4 != 0 { "collegato" } else { "scollegato" }
                );
            }
        }
        if !any {
            info!("Ethernet: nessun chip risponde su MDIO");
        }

        sd_audit(&mut sd, &delay);

        // Riavvio del C6 per partire da uno stato noto; il suo firmware non viene toccato.
        for high_is_run in [true, false] {
            c6_rst.set_level((!high_is_run).into());
            delay.delay_millis(50);
            c6_rst.set_level(high_is_run.into());
            delay.delay_millis(1500);
            info!("ESP32-C6: prova con GPIO54 {}", if high_is_run { "alto" } else { "basso" });
            c6_audit(&mut c6, &delay);
        }

        let sum: u32 = (0..16).map(|_| adc.read_blocking(&mut vbat).unwrap_or(0) as u32).sum();
        info!("batteria (GPIO53): lettura grezza {} su 4095", sum / 16);
        info!("tasto BOOT (GPIO35): {}", if boot.is_high() { "rilasciato" } else { "premuto" });
        info!("===== FINE giro {pass} =====");
        delay.delay_millis(4000);
    }
}

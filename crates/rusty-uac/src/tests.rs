//! Configurazioni costruite a mano secondo i campi delle strutture di audio.h e audio-v2.h. Le prime due sono inventate,
//! quella Apple viene da un dispositivo vero.

extern crate std;
use super::*;
use std::vec::Vec;

fn interface(number: u8, alt: u8, endpoints: u8, subclass: u8, protocol: u8) -> Vec<u8> {
    std::vec![9, INTERFACE, number, alt, endpoints, AUDIO, subclass, protocol, 0]
}

fn config(parts: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = parts.concat();
    let total = (9 + body.len()) as u16;
    let mut c = std::vec![9, CONFIG, total as u8, (total >> 8) as u8, 2, 1, 0, 0x80, 50];
    c.extend(body);
    c
}

/// Cuffie UAC1 col microfono: IT 1 (USB) -> FU 2 (muto e volume generali) -> OT 3 (cuffie); IT 4 (microfono) -> OT 5 (USB).
fn uac1_headset() -> Vec<u8> {
    config(&[
        interface(0, 0, 0, CONTROL, 0),
        std::vec![10, CS_INTERFACE, 0x01, 0x00, 0x01, 0, 0, 2, 1, 2],
        std::vec![12, CS_INTERFACE, INPUT_TERMINAL, 1, 0x01, 0x01, 0, 2, 3, 0, 0, 0],
        std::vec![10, CS_INTERFACE, FEATURE_UNIT, 2, 1, 1, 0x03, 0x00, 0x00, 0],
        std::vec![9, CS_INTERFACE, OUTPUT_TERMINAL, 3, 0x02, 0x03, 0, 2, 0],
        std::vec![12, CS_INTERFACE, INPUT_TERMINAL, 4, 0x01, 0x02, 0, 1, 0, 0, 0, 0],
        std::vec![9, CS_INTERFACE, OUTPUT_TERMINAL, 5, 0x01, 0x01, 0, 4, 0],
        interface(1, 0, 0, STREAMING, 0),
        interface(1, 1, 1, STREAMING, 0),
        std::vec![7, CS_INTERFACE, AS_GENERAL, 1, 1, 0x01, 0x00],
        // Tipo I, 2 canali, 2 byte, 16 bit, 2 frequenze: 44100 e 48000.
        std::vec![14, CS_INTERFACE, FORMAT_TYPE, 1, 2, 2, 16, 2, 0x44, 0xac, 0x00, 0x80, 0xbb, 0x00],
        // OUT 1, isocrono adattivo, 192 byte, ogni quadro; bRefresh e bSynchAddress a 0.
        std::vec![9, ENDPOINT, 0x01, 0x09, 192, 0, 1, 0, 0],
        std::vec![7, CS_ENDPOINT, EP_GENERAL, 0x01, 0, 0, 0],
        interface(2, 0, 0, STREAMING, 0),
        interface(2, 1, 1, STREAMING, 0),
        std::vec![7, CS_INTERFACE, AS_GENERAL, 5, 1, 0x01, 0x00],
        std::vec![11, CS_INTERFACE, FORMAT_TYPE, 1, 1, 2, 16, 1, 0x80, 0xbb, 0x00],
        std::vec![9, ENDPOINT, 0x82, 0x05, 96, 0, 1, 0, 0],
        std::vec![7, CS_ENDPOINT, EP_GENERAL, 0x01, 0, 0, 0],
    ])
}

/// Cuffie UAC2 ad alta velocità con orologio proprio e ritorno: orologio 0x10, IT 1 -> FU 2 -> OT 3. Due impostazioni:
/// 24 bit in 3 byte, e 16 bit.
fn uac2_headphones() -> Vec<u8> {
    let mut fu = std::vec![18, CS_INTERFACE, FEATURE_UNIT, 2, 1];
    fu.extend(0x0000_000fu32.to_le_bytes()); // generale: muto e volume si cambiano
    fu.extend(0u32.to_le_bytes());
    fu.extend(0u32.to_le_bytes());
    fu.push(0);
    let general = |link: u8| {
        let mut g = std::vec![16, CS_INTERFACE, AS_GENERAL, link, 0, FORMAT_TYPE_I];
        g.extend(1u32.to_le_bytes());
        g.push(2);
        g.extend(3u32.to_le_bytes());
        g.push(0);
        g
    };
    let alt = |alt: u8, subslot: u8, bits: u8| {
        std::vec![
            interface(1, alt, 2, STREAMING, PROTOCOL_V2),
            general(1),
            std::vec![6, CS_INTERFACE, FORMAT_TYPE, FORMAT_TYPE_I, subslot, bits],
            // OUT 1 isocrono asincrono, 1 microquadro.
            std::vec![7, ENDPOINT, 0x01, 0x05, 48, 0, 1],
            std::vec![8, CS_ENDPOINT, EP_GENERAL, 0, 0, 0, 0, 0],
            // IN 1 isocrono, uso: ritorno; 4 byte, ogni 8 microquadri.
            std::vec![7, ENDPOINT, 0x81, 0x11, 4, 0, 4],
        ]
        .concat()
    };
    config(&[
        std::vec![8, 0x0b, 0, 2, AUDIO, 0, PROTOCOL_V2, 0],
        interface(0, 0, 0, CONTROL, PROTOCOL_V2),
        std::vec![9, CS_INTERFACE, 0x01, 0x00, 0x02, 0x04, 0, 0, 0],
        std::vec![8, CS_INTERFACE, CLOCK_SOURCE, 0x10, 0x03, 0x07, 0, 0],
        std::vec![17, CS_INTERFACE, INPUT_TERMINAL, 1, 0x01, 0x01, 0, 0x10, 2, 3, 0, 0, 0, 0, 0, 0, 0],
        fu,
        std::vec![12, CS_INTERFACE, OUTPUT_TERMINAL, 3, 0x02, 0x03, 0, 2, 0x10, 0, 0, 0],
        interface(1, 0, 0, STREAMING, PROTOCOL_V2),
        alt(1, 3, 24),
        alt(2, 2, 16),
    ])
}

#[test]
fn uac1_sceglie_le_cuffie_e_non_il_microfono() {
    let s = speaker(&uac1_headset()).unwrap();
    assert_eq!(s.version, Version::One);
    assert_eq!((s.control, s.interface, s.alt), (0, 1, 1));
    assert_eq!(s.data, Endpoint { address: 0x01, max_packet: 192, extra: 0, interval: 1 });
    assert_eq!((s.sync, s.feedback), (Sync::Adaptive, None));
    assert_eq!((s.channels, s.bytes, s.bits), (2, 2, 16));
    assert!(s.rates.has(48_000) && s.rates.has(44_100) && !s.rates.has(96_000));
    assert!(s.rate_control);
    assert_eq!(s.terminal, TERMINAL_HEADPHONES);
    assert_eq!(s.volume, Some(Volume { unit: 2, mute: Some(0), level: Some(0) }));
    assert_eq!(s.clock, None);
}

#[test]
fn uac2_prende_16_bit_l_orologio_e_il_ritorno() {
    let s = speaker(&uac2_headphones()).unwrap();
    assert_eq!(s.version, Version::Two);
    assert_eq!((s.interface, s.alt), (1, 2));
    assert_eq!((s.channels, s.bytes, s.bits), (2, 2, 16));
    assert_eq!(s.sync, Sync::Async);
    assert_eq!(s.feedback, Some(Endpoint { address: 0x81, max_packet: 4, extra: 0, interval: 4 }));
    assert_eq!(s.clock, Some(0x10));
    assert_eq!(s.volume, Some(Volume { unit: 2, mute: Some(0), level: Some(0) }));
    assert_eq!(s.terminal, TERMINAL_HEADPHONES);
    assert_eq!(s.data.period_us(true), 125);
    assert_eq!(s.feedback.unwrap().period_us(true), 1000);
}

#[test]
fn senza_48k_o_senza_uscita() {
    let mut c = uac1_headset();
    // 48000 diventa 32000: resta 44100, che qui non si fa.
    let at = c.windows(3).position(|w| w == [0x80, 0xbb, 0x00]).unwrap();
    c[at..at + 3].copy_from_slice(&[0x00, 0x7d, 0x00]);
    assert_eq!(speaker(&c), Err(Why::NoFormat));
    let mic_only = config(&[
        interface(0, 0, 0, CONTROL, 0),
        std::vec![12, CS_INTERFACE, INPUT_TERMINAL, 4, 0x01, 0x02, 0, 1, 0, 0, 0, 0],
        std::vec![9, CS_INTERFACE, OUTPUT_TERMINAL, 5, 0x01, 0x01, 0, 4, 0],
    ]);
    assert_eq!(speaker(&mic_only), Err(Why::NoOutput));
    assert_eq!(speaker(&config(&[])), Err(Why::NotAudio));
}

#[test]
fn descrittori_rotti_non_fanno_danni() {
    let c = uac2_headphones();
    for cut in 0..c.len() {
        let _ = speaker(&c[..cut]);
    }
    let mut bad = uac1_headset();
    bad[9] = 1; // un bLength sotto 2 ferma la lettura
    assert_eq!(speaker(&bad), Err(Why::NotAudio));
}

#[test]
fn dispositivo_configurazione_e_stringhe() {
    let d = [18, DEVICE, 0x00, 0x02, 0, 0, 0, 64, 0x34, 0x12, 0x78, 0x56, 0x00, 0x01, 1, 2, 0, 1];
    let dev = Device::parse(&d).unwrap();
    assert_eq!((dev.usb, dev.max_packet0, dev.vendor, dev.product), (0x0200, 64, 0x1234, 0x5678));
    assert_eq!((dev.manufacturer_name, dev.product_name, dev.configurations), (1, 2, 1));
    assert_eq!(Device::parse(&d[..8]).unwrap().max_packet0, 64);
    assert_eq!(config_length(&uac1_headset()[..9]), Some((uac1_headset().len() as u16, 1)));
    let s = [10, STRING, b'U', 0, b'S', 0, b'B', 0, 0xe9, 0];
    let mut out = [0; 8];
    assert_eq!(ascii(&s, &mut out), "USB?");
}

#[test]
fn richieste() {
    use setup::*;
    assert_eq!(descriptor(DEVICE, 0, 18), [0x80, 6, 0, 1, 0, 0, 18, 0]);
    assert_eq!(string(2, ENGLISH, 255), [0x80, 6, 2, 3, 0x09, 0x04, 255, 0]);
    assert_eq!(set_address(1), [0, 5, 1, 0, 0, 0, 0, 0]);
    assert_eq!(set_configuration(1), [0, 9, 1, 0, 0, 0, 0, 0]);
    assert_eq!(set_interface(1, 2), [1, 0x0b, 2, 0, 1, 0, 0, 0]);
    assert_eq!(set_rate(Version::One, 0x01, 0, 0), [0x22, 1, 0, 1, 0x01, 0, 3, 0]);
    assert_eq!(set_rate(Version::Two, 0, 0, 0x10), [0x21, 1, 0, 1, 0, 0x10, 4, 0]);
    assert_eq!(get_rate(Version::Two, 0, 0, 0x10), [0xa1, 1, 0, 1, 0, 0x10, 4, 0]);
    assert_eq!(rate_range(2, 10, 98), [0xa1, 2, 0, 1, 2, 10, 98, 0]);
    // Due intervalli, 44,1 e 48 kHz; il terzo dichiarato ma tagliato non conta.
    let mut r: Vec<u8> = Vec::from([3, 0]);
    for v in [44_100u32, 44_100, 0, 48_000, 48_000, 0] {
        r.extend_from_slice(&v.to_le_bytes());
    }
    r.extend_from_slice(&[1, 2, 3]);
    assert_eq!(rate_ranges(&r).collect::<Vec<_>>(), [(44_100, 44_100, 0), (48_000, 48_000, 0)]);
    assert_eq!(rate_bytes(Version::One, 48_000), ([0x80, 0xbb, 0, 0], 3));
    assert_eq!(rate_from(&[0x80, 0xbb, 0]), 48_000);
    assert_eq!(set_feature(MUTE, 0, 2, 0), [0x21, 1, 0, 1, 0, 2, 1, 0]);
    assert_eq!(get_feature(Version::One, VOLUME, Ask::Most, 0, 2, 0), [0xa1, 0x83, 0, 2, 0, 2, 2, 0]);
    assert_eq!(get_feature(Version::Two, VOLUME, Ask::Most, 0, 2, 0), [0xa1, 2, 0, 2, 0, 2, 8, 0]);
}

#[test]
fn passo_a_piena_velocita() {
    let mut p = Pace::new(RATE, 1000, 49);
    assert!((0..1000).all(|_| p.frames() == 48));
    // Ritorno di 48,25 quadri per ms in 10.14: un pacchetto su quattro ne porta 49.
    assert!(p.feedback(&(48 * 16384 + 4096u32).to_le_bytes()[..3], false));
    let n: usize = (0..400).map(|_| p.frames()).sum();
    assert_eq!(n, 400 * 48 + 100);
    // Lo stesso valore in 16.16, come mandano alcune cuffie: preso lo stesso.
    let mut q = Pace::new(RATE, 1000, 49);
    assert!(q.feedback(&(48u32 << 16 | 1 << 14).to_le_bytes(), false));
    assert_eq!(q.per_packet(), 48 << 16 | 1 << 14);
    // Fuori di più di un ottavo: ignorato.
    assert!(!q.feedback(&(60u32 << 14).to_le_bytes()[..3], false));
}

#[test]
fn passo_ad_alta_velocita_e_tetto() {
    let mut p = Pace::new(RATE, 125, 8);
    assert!((0..80).all(|_| p.frames() == 6));
    assert!(p.feedback(&(6u32 << 16).to_le_bytes(), true));
    // Pacchetto ogni 1 ms ad alta velocità, ritorno per microquadro: si moltiplica per 8.
    let mut q = Pace::new(RATE, 1000, 49);
    assert!(q.feedback(&(6u32 << 16).to_le_bytes(), true));
    assert_eq!(q.per_packet(), 48 << 16);
    // Un tetto basso taglia, ma il debito non cresce senza fine.
    let mut r = Pace::new(RATE, 1000, 40);
    for _ in 0..100 {
        assert_eq!(r.frames(), 40);
    }
    r.per = 1 << 16;
    let n: usize = (0..10).map(|_| r.frames()).sum();
    assert!(n < 40);
}

#[test]
fn formati() {
    let frames = [0x1234i16, -2, 100, 300];
    let mut out = [0u8; 16];
    assert_eq!(pack(&frames, 2, 2, &mut out), 8);
    assert_eq!(&out[..8], &[0x34, 0x12, 0xfe, 0xff, 100, 0, 0x2c, 1]);
    assert_eq!(pack(&frames, 2, 3, &mut out), 12);
    assert_eq!(&out[..6], &[0, 0x34, 0x12, 0, 0xfe, 0xff]);
    assert_eq!(pack(&frames, 1, 4, &mut out), 8);
    assert_eq!(&out[..4], &[0, 0, 0x19, 0x09]);
    assert_eq!(&out[4..8], &[0, 0, 200, 0]);
    // Più canali: il terzo tace. Spazio per un quadro solo.
    let mut small = [0xffu8; 6];
    assert_eq!(pack(&frames, 3, 2, &mut small), 6);
    assert_eq!(small, [0x34, 0x12, 0xfe, 0xff, 0, 0]);
}

/// L'adattatore Apple da USB-C a jack 3,5 mm (05ac:110a), configurazione 1, ricostruito campo per campo da un `lsusb -v`
/// pubblico (linux-hardware.org, sonda 4d32ae8341): UAC2 a piena velocità, uscita dichiarata "cuffie col microfono"
/// (0x0402), volume prima di un mixer, endpoint sincroni senza ritorno, due interfacce HID per i tasti.
/// Le EarPods USB-C (05ac:110b, sonda adbbf86d12) hanno la configurazione 1 identica, campo per campo.
fn apple_usb_c() -> Vec<u8> {
    let le = |v: u32| v.to_le_bytes();
    let fu = |id: u8, source: u8, controls: &[u32]| {
        let mut d = std::vec![(6 + controls.len() * 4) as u8, CS_INTERFACE, FEATURE_UNIT, id, source];
        for &c in controls {
            d.extend(le(c));
        }
        d.push(0);
        d
    };
    let it = |id: u8, kind: u16, assoc: u8, clock: u8, channels: u8, config: u32| {
        let mut d = std::vec![17, CS_INTERFACE, INPUT_TERMINAL, id, kind as u8, (kind >> 8) as u8, assoc, clock, channels];
        d.extend(le(config));
        d.extend([0, 0, 0, 0]);
        d
    };
    let ot = |id: u8, kind: u16, assoc: u8, source: u8, clock: u8| {
        std::vec![12, CS_INTERFACE, OUTPUT_TERMINAL, id, kind as u8, (kind >> 8) as u8, assoc, source, clock, 0, 0, 0]
    };
    let general = |link: u8, channels: u8, config: u32| {
        let mut g = std::vec![16, CS_INTERFACE, AS_GENERAL, link, 0x05, FORMAT_TYPE_I];
        g.extend(le(1));
        g.push(channels);
        g.extend(le(config));
        g.push(0);
        g
    };
    let stream = |number: u8, alt: u8, link: u8, channels: u8, config: u32, subslot: u8, bits: u8, ep: u8, size: u16| {
        std::vec![
            interface(number, alt, 1, STREAMING, PROTOCOL_V2),
            general(link, channels, config),
            std::vec![6, CS_INTERFACE, FORMAT_TYPE, FORMAT_TYPE_I, subslot, bits],
            // Isocrono, sincrono, dati (bmAttributes 13), ogni quadro.
            std::vec![7, ENDPOINT, ep, 0x0d, size as u8, (size >> 8) as u8, 1],
            std::vec![8, CS_ENDPOINT, EP_GENERAL, 0, 0, 1, 0x64, 0],
        ]
        .concat()
    };
    let hid = |number: u8, ep: u8| {
        std::vec![
            std::vec![9, INTERFACE, number, 0, 1, 3, 0, 0, 0],
            // La lunghezza del descrittore dei rapporti (0x40) è inventata: quel lsusb non lo leggeva.
            std::vec![9, 0x21, 0x11, 0x01, 0, 1, 0x22, 0x40, 0],
            std::vec![7, ENDPOINT, ep, 0x03, 0x40, 0, 1],
        ]
        .concat()
    };
    config(&[
        std::vec![8, 0x0b, 0, 3, AUDIO, 0, PROTOCOL_V2, 0],
        interface(0, 0, 1, CONTROL, PROTOCOL_V2),
        std::vec![9, CS_INTERFACE, 0x01, 0x00, 0x02, 4, 0x91, 0x00, 0],
        it(1, 0x0101, 0, 9, 2, 3),
        fu(2, 8, &[0x3, 0xc, 0xc]),
        ot(3, 0x0402, 4, 2, 9),
        it(4, 0x0402, 3, 10, 1, 4),
        fu(5, 4, &[0x3, 0xc]),
        ot(6, 0x0101, 0, 5, 10),
        fu(7, 4, &[0x3, 0xc]),
        // Mixer 8: due ingressi (1 e 7), due canali; un byte di controlli del mixer.
        std::vec![16, CS_INTERFACE, MIXER_UNIT, 8, 2, 1, 7, 2, 3, 0, 0, 0, 0, 0, 0, 0],
        std::vec![8, CS_INTERFACE, CLOCK_SOURCE, 9, 7, 7, 0, 0],
        std::vec![8, CS_INTERFACE, CLOCK_SOURCE, 10, 7, 7, 0, 0],
        std::vec![7, ENDPOINT, 0x81, 0x03, 6, 0, 1],
        interface(1, 0, 0, STREAMING, PROTOCOL_V2),
        stream(1, 1, 1, 2, 3, 3, 24, 0x02, 0x120),
        stream(1, 2, 1, 2, 3, 2, 16, 0x02, 0xc0),
        interface(2, 0, 0, STREAMING, PROTOCOL_V2),
        stream(2, 1, 6, 1, 4, 2, 16, 0x83, 0x60),
        stream(2, 2, 6, 1, 4, 3, 24, 0x83, 0x90),
        hid(3, 0x85),
        hid(4, 0x86),
    ])
}

#[test]
fn adattatore_apple_usb_c() {
    let dev = Device::parse(&[18, DEVICE, 0x01, 0x02, 0xef, 2, 1, 64, 0xac, 0x05, 0x0a, 0x11, 0x50, 0x26, 1, 2, 3, 3]).unwrap();
    assert_eq!((dev.vendor, dev.product, dev.usb, dev.class, dev.max_packet0, dev.configurations), (0x05ac, 0x110a, 0x0201, 0xef, 64, 3));
    let c = apple_usb_c();
    assert_eq!(config_length(&c[..9]).unwrap().1, 1);
    let s = speaker(&c).unwrap();
    assert_eq!(s.version, Version::Two);
    assert_eq!((s.control, s.interface, s.alt), (0, 1, 2));
    assert_eq!((s.channels, s.bytes, s.bits), (2, 2, 16));
    assert_eq!(s.data, Endpoint { address: 0x02, max_packet: 192, extra: 0, interval: 1 });
    assert_eq!((s.sync, s.feedback), (Sync::Sync, None));
    assert_eq!(s.clock, Some(9));
    // Il volume sta prima del mixer: muto generale, volume per canale.
    assert_eq!(s.volume, Some(Volume { unit: 2, mute: Some(0), level: Some(1) }));
    assert_eq!(s.terminal, 0x0402);
    assert_eq!(s.data.period_us(false), 1000);
    // Sincrono a piena velocità: 48 quadri per pacchetto, sempre, e stanno nei 192 byte.
    let mut pace = Pace::new(RATE, 1000, 192 / s.frame_bytes());
    assert!((0..1000).all(|_| pace.frames() == 48));
}

#[test]
fn microfono() {
    // Apple: interfaccia 2, mono a 16 bit, sincrono; orologio 10; volume dell'unità 5 (IT 4 -> FU 5 -> OT 6).
    let m = microphone(&apple_usb_c()).unwrap();
    assert_eq!((m.version, m.control, m.interface, m.alt), (Version::Two, 0, 2, 1));
    assert_eq!((m.channels, m.bytes, m.bits), (1, 2, 16));
    assert_eq!(m.data, Endpoint { address: 0x83, max_packet: 96, extra: 0, interval: 1 });
    assert_eq!((m.sync, m.feedback), (Sync::Sync, None));
    assert_eq!(m.clock, Some(10));
    assert_eq!(m.volume, Some(Volume { unit: 5, mute: Some(0), level: Some(1) }));
    assert_eq!(m.terminal, 0x0402);
    // UAC1: il microfono senza unità del volume, 48 kHz in elenco, endpoint asincrono.
    let m = microphone(&uac1_headset()).unwrap();
    assert_eq!((m.version, m.interface, m.alt, m.channels), (Version::One, 2, 1, 1));
    assert_eq!(m.data, Endpoint { address: 0x82, max_packet: 96, extra: 0, interval: 1 });
    assert_eq!((m.sync, m.volume, m.terminal), (Sync::Async, None, 0x0201));
    assert!(m.rates.has(48_000));
    // Cuffie senza microfono; e l'uscita non cambia.
    assert_eq!(microphone(&uac2_headphones()), Err(Why::NoOutput));
    assert_eq!(speaker(&uac1_headset()).unwrap().interface, 1);
}

#[test]
fn dal_microfono_al_mono() {
    let mut out = [0i16; 4];
    // Mono a 16 bit.
    assert_eq!(unpack(&[0x34, 0x12, 0xfe, 0xff], 1, 2, &mut out), 2);
    assert_eq!(out[..2], [0x1234, -2]);
    // Mono a 24 bit: i 16 alti.
    assert_eq!(unpack(&[0xaa, 0x34, 0x12, 0xbb, 0x00, 0x80], 1, 3, &mut out), 2);
    assert_eq!(out[..2], [0x1234, i16::MIN]);
    // Stereo a 16 bit: la media; un pezzo di quadro in fondo non conta.
    assert_eq!(unpack(&[0x00, 0x10, 0x00, 0x20, 0x01], 2, 2, &mut out), 1);
    assert_eq!(out[0], 0x1800);
    // Più campioni che spazio.
    assert_eq!(unpack(&[0u8; 20], 1, 2, &mut out), 4);
}

#[test]
fn interfacce_dei_tasti() {
    let (list, n) = hid::interfaces(&apple_usb_c());
    assert_eq!(n, 2);
    assert_eq!(list[0], hid::Interface { number: 3, endpoint: 0x85, max_packet: 64, interval: 1, report_length: 0x40 });
    assert_eq!(list[1].number, 4);
    assert_eq!(setup::report_descriptor(3, 0x40), [0x81, 6, 0, 0x22, 3, 0, 0x40, 0]);
    assert_eq!(setup::set_idle(3), [0x21, 0x0a, 0, 0, 3, 0, 0, 0]);
}

#[test]
fn tasti_a_bit() {
    // Consumer Control: volume su, giù, muto, play in 4 bit, poi 4 bit di riempimento.
    let d = [
        0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x15, 0x00, 0x25, 0x01, 0x09, 0xe9, 0x09, 0xea, 0x09, 0xe2, 0x09, 0xcd, 0x75, 0x01,
        0x95, 0x04, 0x81, 0x02, 0x95, 0x04, 0x81, 0x01, 0xc0,
    ];
    let k = hid::Keys::parse(&d).unwrap();
    assert_eq!(k.read(&[0b0001]), hid::Pressed { up: true, ..Default::default() });
    assert_eq!(k.read(&[0b0010]), hid::Pressed { down: true, ..Default::default() });
    assert_eq!(k.read(&[0b1100]), hid::Pressed { mute: true, play: true, ..Default::default() });
    assert!(!k.read(&[0b1111_0000]).any());
    assert!(!k.read(&[]).any());
}

#[test]
fn tasti_a_elenco_con_numero() {
    // Prima un rapporto 1 di un'altra pagina (tastiera, 8 bit), poi il 2: un posto da 16 bit col numero del tasto.
    let d = [
        0x05, 0x07, 0x85, 0x01, 0x75, 0x08, 0x95, 0x01, 0x81, 0x00, // pagina tastiera, rapporto 1
        0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x02, 0x19, 0x00, 0x2a, 0x3c, 0x02, 0x15, 0x00, 0x26, 0x3c, 0x02, 0x95, 0x01,
        0x75, 0x10, 0x81, 0x00, 0xc0,
    ];
    let k = hid::Keys::parse(&d).unwrap();
    assert_eq!(k.read(&[2, 0xe9, 0x00]), hid::Pressed { up: true, ..Default::default() });
    assert_eq!(k.read(&[2, 0xcd, 0x00]), hid::Pressed { play: true, ..Default::default() });
    assert!(!k.read(&[2, 0, 0]).any());
    // Lo stesso valore nel rapporto 1 non è un tasto Consumer.
    assert!(!k.read(&[1, 0xe9]).any());
    // Senza tasti Consumer, niente.
    assert_eq!(hid::Keys::parse(&d[..10]), None);
    // Descrittori rotti non fanno danni.
    for cut in 0..d.len() {
        let _ = hid::Keys::parse(&d[..cut]);
    }
}

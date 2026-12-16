//! I comandi Wi-Fi e ciò che il chip risponde. Numeri e campi da `esp_hosted_rpc.proto`.

use crate::pb::{Fields, Writer};

/// Numeri dei comandi. La risposta ha lo stesso numero più [`ANSWER`].
pub mod command {
    pub const GET_MAC: u32 = 257;
    pub const SET_MODE: u32 = 260;
    pub const SET_POWER_SAVE: u32 = 270;
    pub const SET_MAX_POWER: u32 = 275;
    pub const INIT: u32 = 278;
    pub const START: u32 = 280;
    pub const CONNECT: u32 = 282;
    pub const DISCONNECT: u32 = 283;
    pub const SET_CONFIG: u32 = 284;
    pub const SCAN_START: u32 = 286;
    pub const SCAN_COUNT: u32 = 288;
    pub const SCAN_RECORDS: u32 = 289;
    pub const JOINED: u32 = 294;
    pub const SET_STORAGE: u32 = 313;
    pub const PHY_MODE: u32 = 339;
    pub const VERSION: u32 = 350;
}
pub const ANSWER: u32 = 256;

/// Configurazione della radio. Valori di `WIFI_INIT_CONFIG_DEFAULT` di ESP-IDF 5.5 per il C6; buffer e
/// finestra AMPDU da `docs/performance_optimization.md` di ESP-Hosted, che li prova su P4 + C6.
///
/// La finestra però è 16 e non 32 come dicono loro: con 32 la ricezione restava spesso ferma fra 0 e 5
/// Mbit/s per tutta la connessione, con 16 arriva a 35 (misure in docs/bench/bench.md).
pub fn init(w: &mut Writer) {
    w.message(1, |w| {
        for (field, value) in [
            (1, 16),  // buffer di ricezione fissi
            (2, 64),  // e dinamici
            (3, 1),   // buffer di trasmissione dinamici
            (5, 64),  // quanti
            (8, 1),   // AMPDU in ricezione
            (9, 1),   // e in trasmissione
            (11, 1),  // usa la memoria non volatile del chip
            (13, 16), // finestra AMPDU: vedi sopra
            (15, 752),
            (16, 32),
            (17, 0x121), // WPA3, 11r, autenticazione aziendale
            (18, 1),
            (19, 7),
            (20, 0x1F2F_3F4F), // firma che il driver controlla
            (22, 5),
            (23, 3),
        ] {
            w.uint(field, value);
        }
    });
}

/// I dati per entrare in una rete. `password` vuota = rete aperta.
pub fn station(w: &mut Writer, ssid: &[u8], password: &[u8]) {
    // Il campo 1 dice a quale interfaccia si riferisce: la stazione è la 0, e gli zeri non si scrivono.
    w.message(2, |w| {
        w.message(2, |w| {
            w.bytes(1, ssid);
            w.bytes(2, password);
            // Tutti i canali, non il primo che risponde: si sceglie il punto d'accesso più forte.
            w.uint(3, 1);
            // Niente reti meno sicure di WPA2, se c'è una password.
            w.message(9, |w| w.uint(2, if password.is_empty() { 0 } else { 3 }));
            w.message(10, |w| w.uint(1, 1));
        });
    });
}

/// L'esito di un comando: 0, o un codice `esp_err_t`. Nella risposta col MAC sta in un altro campo.
pub fn outcome(id: u32, body: &[u8]) -> i32 {
    let field = if id == command::GET_MAC + ANSWER { 2 } else { 1 };
    Fields::new(body).get(field).map_or(0, |v| v.int())
}

pub fn mac(body: &[u8]) -> Option<[u8; 6]> {
    Fields::new(body).get(1)?.bytes().try_into().ok()
}

/// Maggiore, minore e correzione.
pub fn version(body: &[u8]) -> [u32; 3] {
    [2, 3, 4].map(|f| Fields::new(body).get(f).map_or(0, |v| v.uint() as u32))
}

pub fn scan_count(body: &[u8]) -> u32 {
    Fields::new(body).get(2).map_or(0, |v| v.uint() as u32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    Open,
    /// WEP e WPA: superate, non ci si collega.
    Old,
    Wpa2,
    Wpa3,
    /// Con nome utente (aziendale) o altro che non sappiamo usare.
    Other,
}

/// Una rete trovata. Il nome può non essere testo valido: lo sceglie chi configura la rete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Network {
    name: [u8; 32],
    len: u8,
    pub bssid: [u8; 6],
    pub channel: u8,
    /// Potenza in dBm: -30 fortissimo, -90 appena percepibile.
    pub signal: i8,
    pub security: Security,
}

impl Network {
    /// Vuoto se la rete è nascosta.
    pub fn name(&self) -> &[u8] {
        &self.name[..self.len as usize]
    }

    fn parse(record: &[u8]) -> Option<Self> {
        let f = Fields::new(record);
        let number = |field| f.get(field).map_or(0, |v| v.int());
        let raw = f.get(2).map_or(&[][..], |v| v.bytes());
        // Il chip aggiunge uno zero in fondo ai nomi più corti di 32.
        let raw = &raw[..raw.iter().position(|&b| b == 0).unwrap_or(raw.len()).min(32)];
        let mut name = [0; 32];
        name[..raw.len()].copy_from_slice(raw);
        Some(Self {
            name,
            len: raw.len() as u8,
            bssid: f.get(1)?.bytes().try_into().ok()?,
            channel: number(3) as u8,
            signal: number(5).clamp(-128, 0) as i8,
            security: match number(6) {
                0 => Security::Open,
                1 | 2 => Security::Old,
                3 | 4 => Security::Wpa2,
                6 | 7 => Security::Wpa3,
                _ => Security::Other,
            },
        })
    }
}

/// Le reti nella risposta a [`command::SCAN_RECORDS`].
pub fn networks(body: &[u8]) -> impl Iterator<Item = Network> {
    Fields::new(body).filter(|(n, _)| *n == 3).filter_map(|(_, v)| Network::parse(v.bytes()))
}

/// La rete in cui si è entrati, nella risposta a [`command::JOINED`]: canale e segnale sono di adesso.
pub fn joined(body: &[u8]) -> Option<Network> {
    Network::parse(Fields::new(body).get(2)?.bytes())
}

/// Come si parla col router, nella risposta a [`command::PHY_MODE`]: numeri di `wifi_phy_mode_t`.
pub fn phy_mode(body: &[u8]) -> u32 {
    Fields::new(body).get(2).map_or(0, |v| v.uint() as u32)
}

/// Ciò che il chip comunica di sua iniziativa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Il firmware del chip è partito.
    Booted,
    /// La radio è accesa.
    Started,
    ScanDone,
    Connected { channel: u8 },
    /// Il motivo è quello dello standard 802.11, o oltre 200 uno di ESP-IDF (`wifi_err_reason_t`).
    Disconnected { reason: u32 },
    /// Un altro messaggio. Per il 773, che porta gli eventi senza dettagli, il secondo numero dice quale
    /// (`wifi_event_t` di ESP-IDF).
    Other(u32, u32),
}

impl Event {
    pub fn parse(id: u32, body: &[u8]) -> Self {
        let f = Fields::new(body);
        let detail = |field| f.get(2).and_then(|v| Fields::new(v.bytes()).get(field)).map_or(0, |v| v.uint() as u32);
        match id {
            769 => Event::Booted,
            773 if f.get(2).is_some_and(|v| v.uint() == 2) => Event::Started,
            774 => Event::ScanDone,
            775 => Event::Connected { channel: detail(4) as u8 },
            776 => Event::Disconnected { reason: detail(4) },
            _ => Event::Other(id, if id == 773 { f.get(2).map_or(0, |v| v.uint() as u32) } else { 0 }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_scan() {
        let mut buf = [0; 512];
        let mut w = Writer::new(&mut buf);
        w.uint(2, 2);
        w.message(3, |w| {
            w.bytes(1, &[1, 2, 3, 4, 5, 6]);
            w.bytes(2, b"Casa\0");
            w.uint(3, 11);
            w.int(5, -61);
            w.uint(6, 3);
            w.message(11, |w| w.bytes(1, b"IT"));
        });
        w.message(3, |w| {
            w.bytes(1, &[9; 6]);
            w.bytes(2, &[b'n'; 32]);
            w.int(5, -90);
            w.uint(6, 7);
        });
        // Senza un indirizzo valido la voce si salta.
        w.message(3, |w| w.bytes(2, b"rotta"));
        let body = w.finish().unwrap();
        assert_eq!((outcome(545, body), scan_count(body)), (0, 2));
        let all: std::vec::Vec<_> = networks(body).collect();
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].name(), all[0].channel, all[0].signal, all[0].security), (&b"Casa"[..], 11, -61, Security::Wpa2));
        assert_eq!((all[1].name().len(), all[1].signal, all[1].security), (32, -90, Security::Wpa3));
    }

    #[test]
    fn events_and_outcomes() {
        let mut buf = [0; 64];
        let mut w = Writer::new(&mut buf);
        w.message(2, |w| {
            w.bytes(1, b"Casa");
            w.uint(4, 15);
        });
        let body = w.finish().unwrap();
        assert_eq!(Event::parse(776, body), Event::Disconnected { reason: 15 });
        assert_eq!(Event::parse(773, &[0x10, 2]), Event::Started);
        assert_eq!(Event::parse(773, &[0x10, 3]), Event::Other(773, 3));
        assert_eq!(outcome(536, &[0x08, 0x81, 0x60]), 0x3001);
        assert_eq!(mac(&[0x0A, 6, 1, 2, 3, 4, 5, 6]), Some([1, 2, 3, 4, 5, 6]));
        assert_eq!(outcome(513, &[0x0A, 6, 1, 2, 3, 4, 5, 6]), 0);
    }

    /// I comandi che il firmware legge senza controllare devono avere tutti i sottomessaggi.
    #[test]
    fn station_has_every_submessage() {
        let mut buf = [0; 256];
        let mut w = Writer::new(&mut buf);
        station(&mut w, b"Casa", b"");
        let cfg = Fields::new(w.finish().unwrap()).get(2).unwrap().bytes();
        let sta = Fields::new(Fields::new(cfg).get(2).unwrap().bytes());
        assert_eq!(sta.get(1).unwrap().bytes(), b"Casa");
        assert!(sta.get(9).is_some() && sta.get(10).is_some());
    }
}

//! Il filo cifrato fra il tablet e l'officina sul PC, e ciò che si dicono.
//!
//! Chi ha il codice parla, gli altri no: è un [Noise](https://noiseprotocol.org) `NNpsk0`, dove la chiave in comune viene dal codice che il PC
//! mostra e che sul tablet si scrive una volta sola. Le chiavi di ogni collegamento sono nuove: chi scoprisse il codice domani non legge ciò che è
//! passato oggi.
//!
//! Qui non c'è la rete: [`Wire`] prende i byte arrivati e prepara quelli da mandare, e chi la usa li porta in giro.

#![no_std]

extern crate alloc;

use alloc::{
    boxed::Box,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use snow::{
    Builder, HandshakeState, TransportState,
    params::{CipherChoice, DHChoice, HashChoice},
    resolvers::{CryptoResolver, DefaultResolver},
    types::{Cipher, Dh, Hash, Random},
};

/// Dove ascolta l'officina.
pub const PORT: u16 = 7824;
/// Un messaggio più lungo non è nostro: il programma di un'app sta ampiamente sotto.
pub const MOST: usize = 8 << 20;

const PATTERN: &str = "Noise_NNpsk0_25519_ChaChaPoly_SHA256";
/// Cambia se cambia ciò che si dicono: con un'altra versione il saluto non riesce.
const PROLOGUE: &[u8] = b"rusty-link 1";
/// Quanti byte di messaggio in un pezzo, e quanti ne aggiunge la cifratura.
const PIECE: usize = 16 * 1024;
const TAG: usize = 16;
/// Il primo byte di ogni pezzo: ne viene un altro, o il messaggio finisce qui.
const MORE: u8 = 0;
const LAST: u8 = 1;

/// Ciò che chiede il tablet.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Ask {
    /// Che app ci sono.
    List,
    /// Una cosa da costruire, o da cambiare se c'è `id`. `trail`: com'è andata l'ultima volta che l'app ha girato sul tablet.
    Wish { id: Option<String>, text: String, trail: Option<String> },
    /// Basta così.
    Stop,
    /// Il programma di un'app, da installare.
    Fetch { id: String },
}

/// A che punto è il lavoro.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Stage {
    Thinking,
    Writing,
    Trying,
    Fixing,
    Looking,
}

/// Ciò che è venuto fuori.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Made {
    pub id: String,
    pub name: String,
    /// Due parole di Claude.
    pub text: String,
    /// Lo schermo dell'app, in RGB565: larghezza, altezza e pixel. Vuoto se non c'è.
    pub picture: (u16, u16, Vec<u8>),
}

/// Ciò che risponde il PC. Appena ci si collega dice da solo a che punto è.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Tell {
    /// Nome breve e nome per esteso, dall'ultima toccata.
    Apps(Vec<(String, String)>),
    /// Non sta facendo niente.
    Idle,
    Working(Stage),
    Done(Made),
    Failed(String),
    /// I file da mettere nella cartella dell'app: percorso e contenuto.
    Parcel { id: String, files: Vec<(String, Vec<u8>)> },
    /// C'è già un lavoro in corso.
    Busy,
}

/// Il codice che lega un tablet a un PC: sedici lettere, a gruppi di quattro. Mancano quelle che si confondono.
#[derive(Clone, PartialEq, Eq)]
pub struct Code([u8; 16]);

const LETTERS: &[u8; 23] = b"abcdefghjkmnpqrstuvwxyz";

impl Code {
    /// Un codice nuovo.
    pub fn new(random: fn(&mut [u8])) -> Self {
        let mut code = [0; 16];
        for c in &mut code {
            // Si scarta ciò che renderebbe alcune lettere più frequenti.
            *c = loop {
                let mut b = [0];
                random(&mut b);
                if (b[0] as usize) < 256 / LETTERS.len() * LETTERS.len() {
                    break LETTERS[b[0] as usize % LETTERS.len()];
                }
            };
        }
        Self(code)
    }

    /// Com'è stato scritto: spazi, trattini e maiuscole non contano.
    pub fn read(text: &str) -> Option<Self> {
        let mut code = [0; 16];
        let mut n = 0;
        for b in text.bytes().filter(|b| !matches!(b, b' ' | b'-')) {
            *code.get_mut(n)? = Some(b.to_ascii_lowercase()).filter(|b| LETTERS.contains(b))?;
            n += 1;
        }
        (n == 16).then_some(Self(code))
    }

    /// Da mostrare: `abcd efgh jkmn pqrs`.
    pub fn text(&self) -> String {
        self.0.chunks(4).map(|c| core::str::from_utf8(c).unwrap_or("")).collect::<Vec<_>>().join(" ")
    }

    /// 72 bit a caso, e i giri aggiungono il lavoro di altri 12 a chi li volesse indovinare tutti.
    fn key(&self) -> [u8; 32] {
        let mut key = [0; 32];
        pbkdf2::pbkdf2_hmac::<sha2::Sha256>(&self.0, PROLOGUE, 4096, &mut key);
        key
    }
}

/// Il generatore di chi usa il filo.
struct Dice(fn(&mut [u8]));

impl Random for Dice {
    fn try_fill_bytes(&mut self, to: &mut [u8]) -> Result<(), snow::Error> {
        (self.0)(to);
        Ok(())
    }
}

impl CryptoResolver for Dice {
    fn resolve_rng(&self) -> Option<Box<dyn Random>> {
        Some(Box::new(Dice(self.0)))
    }
    fn resolve_dh(&self, choice: &DHChoice) -> Option<Box<dyn Dh>> {
        DefaultResolver.resolve_dh(choice)
    }
    fn resolve_hash(&self, choice: &HashChoice) -> Option<Box<dyn Hash>> {
        DefaultResolver.resolve_hash(choice)
    }
    fn resolve_cipher(&self, choice: &CipherChoice) -> Option<Box<dyn Cipher>> {
        DefaultResolver.resolve_cipher(choice)
    }
}

/// Il filo non si può più usare.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Broken {
    /// Il saluto non torna: il codice è diverso, o di là non c'è l'officina.
    Stranger,
    /// Dopo il saluto è arrivato qualcosa che non si legge.
    Garbled,
}

enum State {
    Hello(Box<HandshakeState>),
    Open(Box<TransportState>),
    Dead(Broken),
}

/// Un capo del filo.
pub struct Wire {
    state: State,
    /// Arrivati e non ancora letti.
    inbox: Vec<u8>,
    /// Da mandare.
    pub outbox: Vec<u8>,
    /// Il messaggio che si sta ricomponendo.
    whole: Vec<u8>,
}

impl Wire {
    /// Il capo che chiama: il tablet.
    pub fn call(code: &Code, random: fn(&mut [u8])) -> Self {
        let mut w = Self::new(code, random, true);
        if let State::Hello(h) = &mut w.state {
            let mut hello = [0; 128];
            match h.write_message(&[], &mut hello) {
                Ok(n) => frame(&mut w.outbox, &hello[..n]),
                Err(_) => w.state = State::Dead(Broken::Stranger),
            }
        }
        w
    }

    /// Il capo che risponde: il PC.
    pub fn answer(code: &Code, random: fn(&mut [u8])) -> Self {
        Self::new(code, random, false)
    }

    fn new(code: &Code, random: fn(&mut [u8]), caller: bool) -> Self {
        let key = code.key();
        let state = PATTERN
            .parse()
            .and_then(|p| {
                let b = Builder::with_resolver(p, Box::new(Dice(random))).psk(0, &key)?.prologue(PROLOGUE)?;
                if caller { b.build_initiator() } else { b.build_responder() }
            })
            .map_or(State::Dead(Broken::Stranger), |h| State::Hello(Box::new(h)));
        Self { state, inbox: Vec::new(), outbox: Vec::new(), whole: Vec::new() }
    }

    /// Ci si è riconosciuti.
    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open(_))
    }

    /// Mette un messaggio fra i byte da mandare. Prima del saluto, o dopo un guasto, non fa niente.
    pub fn send(&mut self, message: &impl Serialize) {
        let State::Open(t) = &mut self.state else { return };
        let Ok(bytes) = postcard::to_allocvec(message) else { return };
        let (mut plain, mut sealed) = (Vec::with_capacity(PIECE + 1), vec![0; PIECE + 1 + TAG]);
        let count = bytes.len().div_ceil(PIECE).max(1);
        for i in 0..count {
            plain.clear();
            plain.push(if i + 1 == count { LAST } else { MORE });
            plain.extend_from_slice(bytes.get(i * PIECE..).map_or(&[][..], |b| &b[..b.len().min(PIECE)]));
            match t.write_message(&plain, &mut sealed) {
                Ok(n) => frame(&mut self.outbox, &sealed[..n]),
                Err(_) => return self.state = State::Dead(Broken::Garbled),
            }
        }
    }

    /// Ciò che è arrivato dalla rete.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.inbox.extend_from_slice(bytes);
    }

    /// Il prossimo messaggio, se c'è tutto.
    pub fn next<T: DeserializeOwned>(&mut self) -> Result<Option<T>, Broken> {
        let mut used = 0;
        let out = loop {
            let rest = &self.inbox[used..];
            if let State::Dead(why) = self.state {
                break Err(why);
            }
            let Some(long) = rest.first_chunk::<2>().map(|l| u16::from_be_bytes(*l) as usize) else { break Ok(None) };
            if rest.len() < 2 + long {
                break Ok(None);
            }
            used += 2 + long;
            match self.take(used - long, long) {
                Ok(false) => {}
                Ok(true) => {
                    let whole = core::mem::take(&mut self.whole);
                    match postcard::from_bytes(&whole) {
                        Ok(m) => break Ok(Some(m)),
                        Err(_) => self.state = State::Dead(Broken::Garbled),
                    }
                }
                Err(why) => self.state = State::Dead(why),
            }
        };
        self.inbox.drain(..used);
        out
    }

    /// Un pezzo, a `at` fra i byte arrivati. Dice se il messaggio è intero.
    fn take(&mut self, at: usize, long: usize) -> Result<bool, Broken> {
        let piece = &self.inbox[at..at + long];
        match &mut self.state {
            State::Hello(h) => {
                let mut room = [0; 128];
                h.read_message(piece, &mut room).map_err(|_| Broken::Stranger)?;
                if !h.is_handshake_finished() {
                    let n = h.write_message(&[], &mut room).map_err(|_| Broken::Stranger)?;
                    frame(&mut self.outbox, &room[..n]);
                }
                let State::Hello(h) = core::mem::replace(&mut self.state, State::Dead(Broken::Stranger)) else { return Err(Broken::Stranger) };
                self.state = State::Open(Box::new(h.into_transport_mode().map_err(|_| Broken::Stranger)?));
                Ok(false)
            }
            State::Open(t) => {
                let mut plain = vec![0; long];
                let n = t.read_message(piece, &mut plain).map_err(|_| Broken::Garbled)?;
                let (mark, data) = plain[..n].split_first().ok_or(Broken::Garbled)?;
                if self.whole.len() + data.len() > MOST {
                    return Err(Broken::Garbled);
                }
                self.whole.extend_from_slice(data);
                Ok(*mark == LAST)
            }
            State::Dead(why) => Err(*why),
        }
    }
}

fn frame(to: &mut Vec<u8>, data: &[u8]) {
    to.extend_from_slice(&(data.len() as u16).to_be_bytes());
    to.extend_from_slice(data);
}

/// Un indirizzo scritto a mano: `192.168.1.20`, o con la porta in fondo, `192.168.1.20:7824`.
pub fn address(text: &str) -> Option<(String, u16)> {
    let text = text.trim();
    let (host, port) = match text.split_once(':') {
        Some((h, p)) => (h, p.parse().ok().filter(|p| *p != 0)?),
        None => (text, PORT),
    };
    let good = !host.is_empty() && host.len() <= 100 && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    good.then(|| (host.to_string(), port))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use core::cell::Cell;

    std::thread_local!(static SEED: Cell<u32> = const { Cell::new(7) });

    fn dice(to: &mut [u8]) {
        for b in to {
            let mut s = SEED.get();
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            SEED.set(s);
            *b = (s >> 11) as u8;
        }
    }

    /// Porta i byte da un capo all'altro, `step` alla volta.
    fn carry(a: &mut Wire, b: &mut Wire, step: usize) {
        for c in core::mem::take(&mut a.outbox).chunks(step) {
            b.feed(c);
        }
    }

    fn pair(a: &Code, b: &Code) -> (Wire, Wire) {
        let (mut tablet, mut pc) = (Wire::call(a, dice), Wire::answer(b, dice));
        carry(&mut tablet, &mut pc, 7);
        let _ = pc.next::<Ask>();
        carry(&mut pc, &mut tablet, 7);
        let _ = tablet.next::<Tell>();
        (tablet, pc)
    }

    #[test]
    fn un_codice_si_scrive_come_capita() {
        let c = Code::new(dice);
        assert!(Code::read(&c.text()) == Some(c.clone()) && c.text().len() == 19);
        assert!(Code::read(&c.text().to_uppercase().replace(' ', "-")) == Some(c.clone()));
        for bad in ["", "abcd", "abcd efgh jkmn pqrl", &(c.text() + "a")] {
            assert!(Code::read(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn i_messaggi_arrivano_interi_e_in_ordine() {
        let code = Code::new(dice);
        let (mut tablet, mut pc) = pair(&code, &code);
        assert!(tablet.is_open() && pc.is_open());
        let wish = Ask::Wish { id: None, text: "un orologio".into(), trail: None };
        tablet.send(&wish);
        tablet.send(&Ask::List);
        assert!(!tablet.outbox.windows(8).any(|w| w == b"orologio"), "non si legge da fuori");
        carry(&mut tablet, &mut pc, 5);
        assert_eq!((pc.next(), pc.next(), pc.next::<Ask>()), (Ok(Some(wish)), Ok(Some(Ask::List)), Ok(None)));
        // Più pezzi, e anche un messaggio lungo esattamente un pezzo.
        for long in [0, PIECE - 20, PIECE, 5 * PIECE + 3, 900_000] {
            let parcel = Tell::Parcel { id: "app1".into(), files: vec![("bin/app".into(), (0..long).map(|i| (i * 7) as u8).collect())] };
            pc.send(&parcel);
            carry(&mut pc, &mut tablet, 1460);
            assert_eq!(tablet.next(), Ok(Some(parcel)));
        }
    }

    #[test]
    fn chi_non_ha_il_codice_resta_fuori() {
        let (tablet, mut pc) = pair(&Code::new(dice), &Code::new(dice));
        assert!(!tablet.is_open() && !pc.is_open());
        assert_eq!(pc.next::<Ask>(), Err(Broken::Stranger));
        pc.send(&Tell::Idle);
        assert!(pc.outbox.is_empty());
    }

    #[test]
    fn un_byte_cambiato_per_strada_ferma_tutto() {
        let code = Code::new(dice);
        // Un messaggio così corto sta in venti byte: due di lunghezza, due di contenuto, sedici di controllo.
        for at in 0..20 {
            let (mut tablet, mut pc) = pair(&code, &code);
            tablet.send(&Ask::List);
            tablet.send(&Ask::List);
            tablet.outbox[at] ^= 1;
            carry(&mut tablet, &mut pc, 64);
            assert_ne!(pc.next(), Ok(Some(Ask::List)), "{at}");
        }
        // Lo stesso messaggio due volte: la seconda non vale.
        let (mut tablet, mut pc) = pair(&code, &code);
        tablet.send(&Ask::List);
        pc.feed(&tablet.outbox.clone());
        pc.feed(&tablet.outbox);
        assert_eq!((pc.next(), pc.next::<Ask>()), (Ok(Some(Ask::List)), Err(Broken::Garbled)));
    }

    #[test]
    fn gli_indirizzi_scritti_a_mano() {
        assert_eq!(address(" 192.168.1.20 "), Some(("192.168.1.20".into(), PORT)));
        assert_eq!(address("pc-casa:80"), Some(("pc-casa".into(), 80)));
        for bad in ["", ":80", "a b", "pc:0", "pc:x", "http://pc"] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }
}

//! Le impostazioni che restano dopo lo spegnimento.
//!
//! Sulla flash c'è un registro circolare: ogni salvataggio scrive una pagina nuova dopo l'ultima, con
//! un numero progressivo e una somma di controllo. Vale la più recente che sia integra. Così la
//! corrente può mancare in qualunque istante senza perdere le impostazioni di prima, e l'usura si
//! spalma su tutti i settori.

#![cfg_attr(not(test), no_std)]

pub mod sealed;
pub mod vault;

/// Parole in una registrazione: una pagina della flash, che si programma in un colpo solo.
pub const WORDS: usize = 64;
const PAGE: u32 = 4 * WORDS as u32;
pub const SECTOR: u32 = 4096;
const PER_SECTOR: u32 = SECTOR / PAGE;
/// "RST" e la versione del formato.
const MAGIC: u32 = u32::from_le_bytes(*b"RST\x01");
const ERASED: u32 = u32::MAX;
/// Quanto occupa un gamepad abbinato.
pub const GAMEPAD: usize = 33;
/// Numero progressivo e contenuto stanno fra la sigla e la somma di controllo.
const BODY: usize = 8;
const SCREEN_OFF: usize = BODY + 101 + GAMEPAD;
const LOOK: usize = SCREEN_OFF + 2;
const ZONE: usize = LOOK + 5;
const CAST: usize = ZONE + 1;
/// Il suono ([`Sound`]): cassa, opzioni, microfono, poi le cuffie già viste.
const SOUND: usize = CAST + 1;
const PHONES: usize = SOUND + 3;
/// Quante cuffie si ricordano, e quanto occupa ognuna: produttore, prodotto, volume, microfono.
pub const PHONES_KEPT: usize = 4;
const PHONE: usize = 6;
const _: () = assert!(PHONES + PHONES_KEPT * PHONE <= 4 * (WORDS - 1));

/// La zona di flash che ospita il registro. Gli indirizzi partono da zero.
pub trait Store {
    type Error;
    /// Almeno due: mentre se ne cancella uno, l'altro conserva le impostazioni in vigore.
    fn sectors(&self) -> u32;
    fn read(&mut self, at: u32, page: &mut [u32; WORDS]) -> Result<(), Self::Error>;
    fn write(&mut self, at: u32, page: &[u32; WORDS]) -> Result<(), Self::Error>;
    fn erase(&mut self, sector: u32) -> Result<(), Self::Error>;
}

/// Testo corto senza allocare.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Text<const N: usize> {
    bytes: [u8; N],
    len: u8,
}

impl<const N: usize> Text<N> {
    pub fn new(text: &[u8]) -> Option<Self> {
        let mut bytes = [0; N];
        bytes.get_mut(..text.len())?.copy_from_slice(text);
        Some(Self { bytes, len: text.len() as u8 })
    }

    pub fn get(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }
}

/// Una rete in cui si è già entrati. Non si può stampare: la password non deve finire in un log.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SavedNetwork {
    pub name: Text<32>,
    pub password: Text<64>,
}

impl SavedNetwork {
    pub fn new(name: &[u8], password: &[u8]) -> Option<Self> {
        (!name.is_empty()).then_some(())?;
        Some(Self { name: Text::new(name)?, password: Text::new(password)? })
    }
}

/// Lo schermo resta acceso.
pub const NEVER: u16 = u16::MAX;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Luminosità dello schermo, in percentuale.
    pub brightness: u8,
    /// 0 = italiano, 1 = inglese.
    pub language: u8,
    /// Dopo quanti secondi senza tocchi si spegne lo schermo; [`NEVER`] = mai.
    pub screen_off: u16,
    /// Come si vede la camera: che cosa vuol dire lo sa `rusty_camera::Look`. Zeri: come di partenza.
    pub look: [u8; 5],
    pub network: Option<SavedNetwork>,
    /// Il gamepad abbinato. Che cosa contiene lo sa chi l'ha messo, ma c'è la sua chiave.
    pub gamepad: Option<[u8; GAMEPAD]>,
    /// Il fuso orario: che cosa vuol dire lo sa `rusty_time::Zone`. Le registrazioni di prima hanno 0, l'Europa centrale.
    pub zone: u8,
    /// Che cosa si trasmette in rete: 0 audio e video, 1 solo il video, 2 solo l'audio, 3 niente. Le registrazioni di
    /// prima hanno 0: tutto, come prima.
    pub cast: u8,
    pub sound: Sound,
}

/// Le regolazioni del suono. Nelle registrazioni di prima qui ci sono zeri: valgono quelle di partenza.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sound {
    /// Il volume della cassa in percentuale, da 0 a 100.
    pub speaker: u8,
    /// Il muto: vale per la cassa e per le cuffie.
    pub muted: bool,
    /// I suoni dei tocchi, dei tasti e degli avvisi del sistema.
    pub clicks: bool,
    /// Il guadagno del microfono del tablet, in gradini da 6 dB dal minimo: da 0 a 7.
    pub mic: u8,
    /// Le cuffie già viste, la più recente per prima.
    pub phones: [Option<Phones>; PHONES_KEPT],
}

/// Un modello di cuffie e le sue regolazioni.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Phones {
    /// Il produttore e il prodotto, come li dice l'USB.
    pub vendor: u16,
    pub product: u16,
    /// Il volume in percentuale della scala delle cuffie, da 0 a 100.
    pub volume: u8,
    /// Il guadagno del loro microfono in percentuale della sua scala, da 0 a 100.
    pub mic: u8,
}

impl Sound {
    /// Il volume della cassa di prima: −10 dB del codec.
    pub const DEFAULT: Self = Self { speaker: 80, muted: false, clicks: true, mic: 4, phones: [None; PHONES_KEPT] };
    /// Il gradino più alto del microfono del tablet: 42 dB.
    pub const MIC_MAX: u8 = 7;

    /// Le regolazioni salvate di questo modello di cuffie.
    pub fn phones(&self, vendor: u16, product: u16) -> Option<Phones> {
        self.phones.iter().flatten().find(|p| (p.vendor, p.product) == (vendor, product)).copied()
    }

    /// Ricorda queste cuffie per prime; se non c'è posto si dimentica la più vecchia.
    pub fn remember(&mut self, phones: Phones) {
        let at = self.phones.iter().position(|p| p.is_some_and(|p| (p.vendor, p.product) == (phones.vendor, phones.product)));
        let end = at.unwrap_or(PHONES_KEPT - 1);
        self.phones.copy_within(..end, 1);
        self.phones[0] = Some(phones);
    }

    fn encode(&self, b: &mut [u8]) {
        b[SOUND] = self.speaker.min(100) + 1;
        b[SOUND + 1] = self.muted as u8 | (!self.clicks as u8) << 1;
        b[SOUND + 2] = self.mic.min(Self::MIC_MAX) + 1;
        for (i, p) in self.phones.iter().enumerate() {
            if let Some(p) = p {
                let at = &mut b[PHONES + i * PHONE..][..PHONE];
                at[..2].copy_from_slice(&p.vendor.to_le_bytes());
                at[2..4].copy_from_slice(&p.product.to_le_bytes());
                (at[4], at[5]) = (p.volume.min(100) + 1, p.mic.min(100) + 1);
            }
        }
    }

    fn decode(b: &[u8]) -> Self {
        let d = Self::DEFAULT;
        let phones = core::array::from_fn(|i| {
            let at = &b[PHONES + i * PHONE..][..PHONE];
            (at[4] != 0).then(|| Phones {
                vendor: u16::from_le_bytes([at[0], at[1]]),
                product: u16::from_le_bytes([at[2], at[3]]),
                volume: (at[4] - 1).min(100),
                mic: at[5].saturating_sub(1).min(100),
            })
        });
        Self {
            speaker: b[SOUND].checked_sub(1).map_or(d.speaker, |v| v.min(100)),
            muted: b[SOUND + 1] & 1 != 0,
            clicks: b[SOUND + 1] & 2 == 0,
            mic: b[SOUND + 2].checked_sub(1).map_or(d.mic, |v| v.min(Self::MIC_MAX)),
            phones,
        }
    }
}

impl Settings {
    pub const DEFAULT: Self = Self { brightness: 80, language: 0, screen_off: 120, look: [0; 5], network: None, gamepad: None, zone: 0, cast: 0, sound: Sound::DEFAULT };

    fn encode(&self, number: u32) -> [u32; WORDS] {
        let mut b = [0u8; PAGE as usize];
        b[..4].copy_from_slice(&MAGIC.to_le_bytes());
        b[4..BODY].copy_from_slice(&number.to_le_bytes());
        b[BODY] = self.brightness;
        b[BODY + 1] = self.language;
        if let Some(n) = &self.network {
            (b[BODY + 2], b[BODY + 3]) = (n.name.len, n.password.len);
            b[BODY + 4..BODY + 36].copy_from_slice(&n.name.bytes);
            b[BODY + 36..BODY + 100].copy_from_slice(&n.password.bytes);
        }
        // Le registrazioni di prima qui hanno zeri: nessun gamepad.
        if let Some(g) = &self.gamepad {
            b[BODY + 100] = 1;
            b[BODY + 101..][..GAMEPAD].copy_from_slice(g);
        }
        b[SCREEN_OFF..SCREEN_OFF + 2].copy_from_slice(&self.screen_off.to_le_bytes());
        b[LOOK..LOOK + 5].copy_from_slice(&self.look);
        b[ZONE] = self.zone;
        b[CAST] = self.cast;
        self.sound.encode(&mut b);
        let mut page = [0; WORDS];
        for (w, b) in page.iter_mut().zip(b.as_chunks::<4>().0) {
            *w = u32::from_le_bytes(*b);
        }
        page[WORDS - 1] = checksum(&page[..WORDS - 1]);
        page
    }

    /// Numero progressivo e impostazioni, se la pagina è integra.
    fn decode(page: &[u32; WORDS]) -> Option<(u32, Self)> {
        if page[0] != MAGIC || page[WORDS - 1] != checksum(&page[..WORDS - 1]) {
            return None;
        }
        let mut b = [0u8; PAGE as usize];
        for (b, w) in b.as_chunks_mut::<4>().0.iter_mut().zip(page) {
            *b = w.to_le_bytes();
        }
        let part = |from: usize, len: u8, room: usize| b[from..from + room].get(..len as usize);
        let network = match b[BODY + 2] {
            0 => None,
            len => Some(SavedNetwork::new(part(BODY + 4, len, 32)?, part(BODY + 36, b[BODY + 3], 64)?)?),
        };
        let gamepad = (b[BODY + 100] == 1).then(|| b[BODY + 101..][..GAMEPAD].try_into().ok()).flatten();
        let screen_off = match u16::from_le_bytes([b[SCREEN_OFF], b[SCREEN_OFF + 1]]) {
            // Le registrazioni di prima non ce l'hanno.
            0 => Self::DEFAULT.screen_off,
            s => s,
        };
        let look = core::array::from_fn(|i| b[LOOK + i]);
        Some((page[1], Self { brightness: b[BODY].min(100), language: b[BODY + 1], screen_off, look, network, gamepad, zone: b[ZONE], cast: b[CAST].min(3), sound: Sound::decode(&b) }))
    }
}

/// CRC-32 (IEEE 802.3).
fn checksum(words: &[u32]) -> u32 {
    !words.iter().flat_map(|w| w.to_le_bytes()).fold(u32::MAX, |crc, byte| {
        (0..8).fold(crc ^ byte as u32, |c, _| (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg()))
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Store(E),
    /// La flash non conserva ciò che si scrive.
    Worn,
}

impl<E> From<E> for Error<E> {
    fn from(e: E) -> Self {
        Self::Store(e)
    }
}

pub struct Journal<S> {
    store: S,
    /// Pagina e numero dell'ultima registrazione valida.
    last: Option<(u32, u32)>,
    saved: Settings,
}

impl<S: Store> Journal<S> {
    /// Cerca le impostazioni in vigore. Su una flash mai usata valgono quelle di partenza.
    pub fn open(mut store: S) -> Result<Self, Error<S::Error>> {
        let mut last: Option<(u32, u32)> = None;
        let mut saved = Settings::DEFAULT;
        let mut page = [0; WORDS];
        for at in 0..store.sectors() * PER_SECTOR {
            store.read(at * PAGE, &mut page)?;
            if let Some((number, settings)) = Settings::decode(&page)
                && last.is_none_or(|(_, n)| number > n)
            {
                (last, saved) = (Some((at, number)), settings);
            }
        }
        Ok(Self { store, last, saved })
    }

    /// La flash su cui scrive.
    pub fn store(&mut self) -> &mut S {
        &mut self.store
    }

    /// Le impostazioni che si ritroverebbero dopo uno spegnimento adesso.
    pub fn saved(&self) -> &Settings {
        &self.saved
    }

    /// Salva, se qualcosa è cambiato. Quando una rete o un gamepad si dimentica o si sostituisce,
    /// cancella anche tutte le copie vecchie: password e chiavi non devono restare nella flash.
    pub fn save(&mut self, settings: &Settings) -> Result<(), Error<S::Error>> {
        if *settings == self.saved {
            return Ok(());
        }
        let wipe = self.saved.network.is_some() && self.saved.network != settings.network
            || self.saved.gamepad.is_some() && self.saved.gamepad != settings.gamepad;
        let pages = self.store.sectors() * PER_SECTOR;
        let number = self.last.map_or(1, |(_, n)| n + 1);
        let page = settings.encode(number);
        let home = self.last.map(|(at, _)| at / PER_SECTOR);
        let mut at = match self.last {
            None => 0,
            Some((at, _)) if wipe => (at / PER_SECTOR + 1) * PER_SECTOR % pages,
            Some((at, _)) => (at + 1) % pages,
        };
        // Si salta ciò che un'interruzione di corrente ha lasciato a metà, senza mai tornare a
        // cancellare il settore delle impostazioni in vigore.
        for _ in 0..pages {
            let sector = at / PER_SECTOR;
            if at.is_multiple_of(PER_SECTOR) {
                if Some(sector) == home {
                    break;
                }
                self.store.erase(sector)?;
            }
            let mut check = [0; WORDS];
            self.store.read(at * PAGE, &mut check)?;
            if check == [ERASED; WORDS] {
                self.store.write(at * PAGE, &page)?;
                self.store.read(at * PAGE, &mut check)?;
                if check == page {
                    (self.last, self.saved) = (Some((at, number)), *settings);
                    if wipe {
                        for other in (0..self.store.sectors()).filter(|s| *s != sector) {
                            self.store.erase(other)?;
                        }
                    }
                    return Ok(());
                }
            }
            at = (at + 1) % pages;
        }
        Err(Error::Worn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flash finta: la scrittura può solo abbassare i bit, e la corrente può mancare a metà.
    #[derive(Clone)]
    struct Fake {
        words: Vec<u32>,
        erased: [u32; 3],
        /// Parole che si riescono ancora a scrivere, e settori a cancellare, prima del buio.
        power: usize,
    }

    impl Fake {
        fn new(fill: u32) -> Self {
            Self { words: vec![fill; 3 * 1024], erased: [0; 3], power: usize::MAX }
        }

        fn contains(&self, text: &[u8]) -> bool {
            let bytes: Vec<u8> = self.words.iter().flat_map(|w| w.to_le_bytes()).collect();
            bytes.windows(text.len()).any(|w| w == text)
        }
    }

    impl Store for Fake {
        type Error = ();

        fn sectors(&self) -> u32 {
            3
        }

        fn read(&mut self, at: u32, page: &mut [u32; WORDS]) -> Result<(), ()> {
            page.copy_from_slice(&self.words[at as usize / 4..][..WORDS]);
            Ok(())
        }

        fn write(&mut self, at: u32, page: &[u32; WORDS]) -> Result<(), ()> {
            for (w, new) in self.words[at as usize / 4..].iter_mut().zip(page) {
                self.power = self.power.checked_sub(1).ok_or(())?;
                *w &= new;
            }
            Ok(())
        }

        fn erase(&mut self, sector: u32) -> Result<(), ()> {
            for w in &mut self.words[sector as usize * 1024..][..1024] {
                self.power = self.power.checked_sub(1).ok_or(())?;
                *w = ERASED;
            }
            self.erased[sector as usize] += 1;
            Ok(())
        }
    }

    fn with(brightness: u8, password: &[u8]) -> Settings {
        Settings { brightness, language: 1, screen_off: 30 + brightness as u16, look: [brightness, 2, 3, 4, 1], network: SavedNetwork::new(b"Casa", password), gamepad: Some(*b"chiave-del-gamepad-di-33-caratteri".first_chunk().unwrap()), zone: brightness % 4, cast: brightness % 3, sound: Sound { speaker: brightness % 101, muted: brightness % 2 == 1, clicks: brightness % 3 != 0, mic: brightness % 8, phones: [Some(Phones { vendor: 0x05ac, product: 0x110b, volume: brightness % 101, mic: 7 }), None, None, None] } }
    }

    fn reopen(flash: &Fake) -> Settings {
        let mut flash = flash.clone();
        flash.power = usize::MAX;
        *Journal::open(flash).unwrap().saved()
    }

    #[test]
    fn sound_comes_back_and_old_pages_get_the_defaults() {
        let mut s = Settings::DEFAULT;
        s.sound = Sound { speaker: 0, muted: true, clicks: false, mic: 7, phones: [None; PHONES_KEPT] };
        for n in 0..6u16 {
            s.sound.remember(Phones { vendor: 0x05ac, product: n, volume: 100 - n as u8, mic: n as u8 });
        }
        // Le stesse cuffie tornano in testa senza raddoppiare.
        s.sound.remember(Phones { vendor: 0x05ac, product: 3, volume: 0, mic: 100 });
        let order: Vec<_> = s.sound.phones.iter().map(|p| p.unwrap().product).collect();
        assert_eq!(order, [3, 5, 4, 2]);
        assert_eq!(s.sound.phones(0x05ac, 3).unwrap().volume, 0);
        assert!(s.sound.phones(0x05ac, 1).is_none());
        let (_, back) = Settings::decode(&s.encode(7)).unwrap();
        assert!(back == s);
        // Una pagina di prima, senza il suono: tutto a zero dopo `cast`.
        let mut old = Settings::DEFAULT.encode(1);
        let (_, back) = Settings::decode(&old).unwrap();
        assert_eq!(back.sound, Sound::DEFAULT);
        for w in &mut old[SOUND / 4..WORDS - 1] {
            *w = 0;
        }
        old[WORDS - 1] = checksum(&old[..WORDS - 1]);
        assert_eq!(Settings::decode(&old).unwrap().1.sound, Sound::DEFAULT);
    }

    #[test]
    fn checksum_is_the_standard_one() {
        assert_eq!(checksum(&[u32::from_le_bytes(*b"1234"), u32::from_le_bytes(*b"5678")]), 0x9AE0_DAAF);
    }

    #[test]
    fn starts_from_defaults_on_any_content() {
        for fill in [ERASED, 0, 0xDEAD_BEEF] {
            let mut j = Journal::open(Fake::new(fill)).unwrap();
            assert!(*j.saved() == Settings::DEFAULT);
            j.save(&with(50, b"segreta-1")).unwrap();
            assert!(reopen(&j.store) == with(50, b"segreta-1"));
        }
    }

    #[test]
    fn keeps_the_latest_and_spreads_the_wear() {
        let mut j = Journal::open(Fake::new(ERASED)).unwrap();
        for i in 0..480u32 {
            j.save(&with((i % 100) as u8, b"segreta-1")).unwrap();
            assert!(reopen(&j.store) == with((i % 100) as u8, b"segreta-1"));
        }
        assert_eq!(j.store.erased, [10; 3]);
        // Salvare le stesse cose non consuma niente.
        let before = j.store.words.clone();
        j.save(&with(79, b"segreta-1")).unwrap();
        assert!(j.store.words == before);
    }

    #[test]
    fn forgetting_leaves_no_password_behind() {
        let mut j = Journal::open(Fake::new(ERASED)).unwrap();
        for i in 0..40 {
            j.save(&with(i, b"segreta-1")).unwrap();
        }
        j.save(&with(40, b"segreta-2")).unwrap();
        assert!(!j.store.contains(b"segreta-1") && j.store.contains(b"segreta-2"));
        j.save(&Settings { network: None, ..with(40, b"") }).unwrap();
        assert!(!j.store.contains(b"segreta-2") && !j.store.contains(b"Casa"));
        assert!(reopen(&j.store).network.is_none() && reopen(&j.store).brightness == 40);
        assert!(j.store.contains(b"chiave-del-gamepad"));
        let last = Settings { network: None, gamepad: None, ..with(40, b"") };
        j.save(&last).unwrap();
        assert!(!j.store.contains(b"chiave-del-gamepad") && reopen(&j.store) == last);
    }

    /// La corrente manca in ogni punto possibile: restano le impostazioni di prima o le nuove, e il
    /// salvataggio seguente funziona.
    #[test]
    fn survives_a_power_cut_anywhere() {
        for saves in [1, 15, 16, 47, 48] {
            for new in [with(99, b"segreta-1"), with(99, b"segreta-2")] {
                let mut j = Journal::open(Fake::new(ERASED)).unwrap();
                for i in 0..saves {
                    j.save(&with(i, b"segreta-1")).unwrap();
                }
                let old = *j.saved();
                for power in 0..3300 {
                    let mut flash = j.store.clone();
                    flash.power = power;
                    let mut cut = Journal::open(flash).unwrap();
                    let _ = cut.save(&new);
                    let mut flash = cut.store;
                    flash.power = usize::MAX;
                    let mut again = Journal::open(flash).unwrap();
                    assert!(*again.saved() == old || *again.saved() == new, "{saves} {power}");
                    again.save(&with(7, b"segreta-3")).unwrap();
                    assert!(reopen(&again.store) == with(7, b"segreta-3"));
                }
            }
        }
    }
}

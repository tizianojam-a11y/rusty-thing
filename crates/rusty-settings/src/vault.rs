//! Ciò che un'app vuole ritrovare: account, preferenze, dove si era rimasti. Un pezzo solo per app, e ognuna vede il suo.
//!
//! Un settore della flash per pezzo. Quello nuovo si scrive in un settore libero, si rilegge, e solo dopo si cancella quello di
//! prima: la corrente può mancare in ogni istante, e di una password cambiata non resta la copia vecchia.

use crate::{SECTOR, Store, WORDS, checksum};

/// Un settore, in parole. Lo presta chi chiama: in pila non ci sta.
pub type Room = [u32; SECTOR as usize / 4];
/// Byte di un nome, e di ciò che gli si affida.
pub const KEY: usize = 64;
pub const MOST: usize = SECTOR as usize - 4 * HEAD;
/// Sigla, numero progressivo, lunghezze, nome; la somma di controllo è l'ultima parola.
const HEAD: usize = 32;
const MAGIC: u32 = u32::from_le_bytes(*b"RVT\x01");
const SUM: usize = HEAD - 1;

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Store(E),
    /// Non c'è più posto, o è troppo.
    Full,
    /// La flash non conserva ciò che si scrive.
    Worn,
}

impl<E> From<E> for Error<E> {
    fn from(e: E) -> Self {
        Self::Store(e)
    }
}

fn bytes(words: &[u32]) -> impl Iterator<Item = u8> {
    words.iter().flat_map(|w| w.to_le_bytes())
}

fn pack(words: &mut [u32], from: &[u8]) {
    for (w, b) in words.iter_mut().zip(from.chunks(4)) {
        let mut four = [0; 4];
        four[..b.len()].copy_from_slice(b);
        *w = u32::from_le_bytes(four);
    }
}

/// Numero progressivo del settore in `room`, se è integro e di `key`; e quanti byte contiene.
fn read(room: &Room) -> Option<(u32, usize, usize)> {
    let (key, len) = (room[2] as usize, room[3] as usize);
    let sum = || {
        let mut all = *<&[u32; HEAD]>::try_from(&room[..HEAD]).expect("ci sta");
        all[SUM] = checksum(&room[HEAD..]);
        checksum(&all)
    };
    (room[0] == MAGIC && key <= KEY && len <= MOST && room[SUM] == sum()).then_some((room[1], key, len))
}

fn is(room: &Room, long: usize, key: &str) -> bool {
    long == key.len() && bytes(&room[4..4 + KEY / 4]).take(long).eq(key.bytes())
}

fn load_sector<S: Store>(store: &mut S, sector: u32, room: &mut Room) -> Result<(), S::Error> {
    for (n, page) in (0..).zip(room.as_chunks_mut::<WORDS>().0) {
        store.read(sector * SECTOR + n * 4 * WORDS as u32, page)?;
    }
    Ok(())
}

#[derive(Default)]
struct Found {
    mine: Option<(u32, u32)>,
    top: u32,
    free: Option<u32>,
    spare: u32,
}

/// Il settore dove sta `key`, con il suo numero; il numero più alto di tutti; un settore senza niente che serva, e quanti ce ne
/// sono.
fn search<S: Store>(store: &mut S, key: &str, room: &mut Room) -> Result<Found, S::Error> {
    let Found { mut mine, mut top, mut free, mut spare } = Found::default();
    for sector in 0..store.sectors() {
        load_sector(store, sector, room)?;
        match read(room) {
            None => (free, spare) = (free.or(Some(sector)), spare + 1),
            Some((number, long, _)) => {
                top = top.max(number);
                if is(room, long, key) {
                    // Due copie se la corrente è mancata prima di cancellare la vecchia.
                    let old = match mine {
                        Some((_, n)) if n > number => Some(sector),
                        was => {
                            mine = Some((sector, number));
                            was.map(|w| w.0)
                        }
                    };
                    (free, spare) = (free.or(old), spare + old.is_some() as u32);
                }
            }
        }
    }
    Ok(Found { mine, top, free, spare })
}

/// Ciò che `key` aveva affidato: quanti byte, e stanno in `room` dalla parola [`START`].
pub fn load<S: Store>(store: &mut S, key: &str, room: &mut Room) -> Result<Option<usize>, Error<S::Error>> {
    let Some((sector, _)) = search(store, key, room)?.mine else { return Ok(None) };
    load_sector(store, sector, room)?;
    Ok(read(room).map(|r| r.2))
}

/// Dove cominciano i dati in [`Room`].
pub const START: usize = HEAD;

/// Affida `data` a nome di `key`, al posto di ciò che c'era. Vuoto: dimentica.
pub fn save<S: Store>(store: &mut S, key: &str, data: &[u8], room: &mut Room) -> Result<(), Error<S::Error>> {
    if key.len() > KEY || data.len() > MOST {
        return Err(Error::Full);
    }
    let Found { mine, top, free, spare } = search(store, key, room)?;
    if !data.is_empty() {
        // Chi è nuovo ne lascia uno libero: serve a tutti gli altri per cambiare il loro.
        let sector = free.filter(|_| mine.is_some() || spare > 1).ok_or(Error::Full)?;
        room.fill(0);
        (room[0], room[1], room[2], room[3]) = (MAGIC, top + 1, key.len() as u32, data.len() as u32);
        pack(&mut room[4..4 + KEY / 4], key.as_bytes());
        pack(&mut room[HEAD..], data);
        room[SUM] = checksum(&room[HEAD..]);
        room[SUM] = checksum(&room[..HEAD]);
        let sum = room[SUM];
        store.erase(sector)?;
        for (n, page) in (0..).zip(room.as_chunks::<WORDS>().0) {
            store.write(sector * SECTOR + n * 4 * WORDS as u32, page)?;
        }
        load_sector(store, sector, room)?;
        if room[SUM] != sum || read(room).is_none() {
            return Err(Error::Worn);
        }
    }
    if let Some((old, _)) = mine {
        store.erase(old)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La scrittura può solo abbassare i bit, e la corrente può mancare dopo un po' di parole.
    #[derive(Clone)]
    struct Fake(Vec<u32>, usize);

    impl Store for Fake {
        type Error = ();
        fn sectors(&self) -> u32 {
            self.0.len() as u32 / 1024
        }
        fn read(&mut self, at: u32, page: &mut [u32; WORDS]) -> Result<(), ()> {
            page.copy_from_slice(&self.0[at as usize / 4..][..WORDS]);
            Ok(())
        }
        fn write(&mut self, at: u32, page: &[u32; WORDS]) -> Result<(), ()> {
            for (to, from) in self.0[at as usize / 4..].iter_mut().zip(page) {
                self.1 = self.1.checked_sub(1).ok_or(())?;
                *to &= from;
            }
            Ok(())
        }
        fn erase(&mut self, sector: u32) -> Result<(), ()> {
            for to in &mut self.0[sector as usize * 1024..][..1024] {
                self.1 = self.1.checked_sub(1).ok_or(())?;
                *to = u32::MAX;
            }
            Ok(())
        }
    }

    fn get(store: &mut Fake, key: &str) -> Option<Vec<u8>> {
        let mut room = [0; 1024];
        let n = load(store, key, &mut room).unwrap()?;
        Some(bytes(&room[START..]).take(n).collect())
    }

    fn set(store: &mut Fake, key: &str, data: &[u8]) -> Result<(), Error<()>> {
        save(store, key, data, &mut [0; 1024])
    }

    #[test]
    fn each_app_finds_its_own() {
        let mut f = Fake(vec![0x1234_5678; 4 * 1024], usize::MAX);
        assert_eq!(get(&mut f, "posta"), None);
        set(&mut f, "posta", b"segreto-uno").unwrap();
        set(&mut f, "note", &[7; MOST]).unwrap();
        assert_eq!(get(&mut f, "posta").unwrap(), b"segreto-uno");
        assert_eq!(get(&mut f, "note").unwrap(), [7; MOST]);
        assert_eq!(get(&mut f, "post"), None);
        for n in 0..20u8 {
            set(&mut f, "posta", &[n; 33]).unwrap();
        }
        assert_eq!(get(&mut f, "posta").unwrap(), [19; 33]);
        assert!(!bytes(&f.0).collect::<Vec<_>>().windows(11).any(|w| w == b"segreto-uno"), "della password vecchia non resta niente");
        set(&mut f, "terza", b"3").unwrap();
        assert_eq!(set(&mut f, "quarta", b"4"), Err(Error::Full));
        set(&mut f, "terza", b"33").unwrap();
        assert_eq!(set(&mut f, "note", &[1; MOST + 1]), Err(Error::Full));
        set(&mut f, "note", b"").unwrap();
        assert_eq!(get(&mut f, "note"), None);
        set(&mut f, "quinta", b"5").unwrap();
    }

    #[test]
    fn power_can_fail_at_any_moment() {
        let mut ready = Fake(vec![u32::MAX; 3 * 1024], usize::MAX);
        set(&mut ready, "a", b"prima").unwrap();
        set(&mut ready, "b", b"altra").unwrap();
        for power in (0..3 * 1024).step_by(7) {
            let mut f = Fake(ready.0.clone(), power);
            let done = set(&mut f, "a", b"dopo").is_ok();
            f.1 = usize::MAX;
            let now = get(&mut f, "a").expect("una delle due c'è sempre");
            assert!(now == b"dopo" || now == b"prima" && !done, "{power}");
            assert_eq!(get(&mut f, "b").unwrap(), b"altra");
            // E si va avanti come prima.
            set(&mut f, "a", b"ancora").unwrap();
            assert_eq!(get(&mut f, "a").unwrap(), b"ancora");
        }
    }
}

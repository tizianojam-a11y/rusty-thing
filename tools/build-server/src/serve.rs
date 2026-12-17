//! L'officina in ascolto: il tablet chiama, e chi ha il codice chiede.
//!
//! Un lavoro per volta, perché Claude e il compilatore sono di tutti. Ogni tablet collegato vede a che punto è.

use crate::{
    Error, Workshop,
    claude::Trouble,
    job::{self, Failure},
};
use rusty_link::{Ask, Code, Made, Stage, Tell, Wire};
use std::{
    fs,
    io::{self, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Chi non si fa riconoscere entro questo tempo viene lasciato.
const HELLO: Duration = Duration::from_secs(10);
/// Lettere di una richiesta, e di ciò che il tablet racconta dell'ultima prova.
const WISH: usize = 2000;
/// Tablet collegati insieme.
const GUESTS: usize = 8;

pub fn dice(to: &mut [u8]) {
    getrandom::getrandom(to).expect("il sistema dà numeri a caso");
}

pub struct Desk {
    shop: Workshop,
    code: Code,
    /// Cresce a ogni notizia, e l'ultima.
    now: Mutex<(u64, Tell)>,
    busy: AtomicBool,
    stop: AtomicBool,
    guests: Mutex<usize>,
}

impl Desk {
    pub fn new(shop: Workshop, code: Code) -> Arc<Self> {
        Arc::new(Self { shop, code, now: Mutex::new((0, Tell::Idle)), busy: AtomicBool::new(false), stop: AtomicBool::new(false), guests: Mutex::new(0) })
    }

    fn set(&self, tell: Tell) {
        let mut now = self.now.lock().unwrap();
        *now = (now.0 + 1, tell);
    }

    fn apps(&self) -> Tell {
        Tell::Apps(self.shop.projects().unwrap_or_default())
    }

    /// Comincia un lavoro, se non ce n'è già uno.
    fn wish(self: &Arc<Self>, id: Option<String>, text: String, trail: Option<String>) -> bool {
        if self.busy.swap(true, Ordering::AcqRel) {
            return false;
        }
        self.stop.store(false, Ordering::Release);
        self.set(Tell::Working(Stage::Thinking));
        let me = self.clone();
        thread::spawn(move || {
            let mut text: String = text.chars().take(WISH).collect();
            // Ciò che è successo sul tablet, se è andata male: Claude non c'era.
            if let Some((how, said)) = trail.as_deref().and_then(|t| t.split_once('\n')).filter(|t| t.0 == "fell" || t.0 == "absent") {
                let said: String = said.chars().take(WISH).collect();
                text += &format!("\n\nL'ultima volta, sul tablet, l'app {}. Il suo registro:\n{said}", if how == "fell" { "è caduta" } else { "non è partita" });
            }
            let done = job::work(&me.shop, id.as_deref(), &text, &me.stop, &mut |s| {
                // Lo stesso passo si dice una volta.
                if me.now.lock().unwrap().1 != Tell::Working(s) {
                    me.set(Tell::Working(s));
                }
            });
            me.set(match done {
                Ok(d) => Tell::Done(Made { picture: d.pictures.get(1).and_then(|p| picture(p).ok()).unwrap_or_default(), id: d.id, name: d.name, text: d.text }),
                Err(Failure::Claude(Trouble::Stopped)) => Tell::Idle,
                Err(e) => Tell::Failed(e.to_string()),
            });
            me.busy.store(false, Ordering::Release);
        });
        true
    }

    /// Ascolta per sempre.
    pub fn listen(self: &Arc<Self>, door: TcpListener) {
        for guest in door.incoming().flatten() {
            let me = self.clone();
            {
                let mut n = me.guests.lock().unwrap();
                if *n == GUESTS {
                    continue;
                }
                *n += 1;
            }
            thread::spawn(move || {
                let _ = me.talk(guest);
                *me.guests.lock().unwrap() -= 1;
            });
        }
    }

    fn talk(self: &Arc<Self>, mut guest: TcpStream) -> io::Result<()> {
        guest.set_nodelay(true)?;
        guest.set_read_timeout(Some(Duration::from_millis(50)))?;
        guest.set_write_timeout(Some(Duration::from_secs(30)))?;
        let mut wire = Wire::answer(&self.code, dice);
        let (mut seen, born, mut room) = (None, Instant::now(), vec![0; 16 * 1024]);
        loop {
            match guest.read(&mut room) {
                Ok(0) => return Ok(()),
                Ok(n) => wire.feed(&room[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(e) => return Err(e),
            }
            loop {
                match wire.next::<Ask>() {
                    Ok(Some(ask)) => self.answer(&mut wire, ask),
                    Ok(None) => break,
                    // Chi prova i codici a caso ne prova uno al secondo.
                    Err(_) => return Ok(thread::sleep(Duration::from_secs(1))),
                }
            }
            if wire.is_open() {
                let (version, tell) = self.now.lock().unwrap().clone();
                if seen != Some(version) {
                    if seen.is_none() || matches!(tell, Tell::Done(_)) {
                        wire.send(&self.apps());
                    }
                    wire.send(&tell);
                    seen = Some(version);
                }
            } else if born.elapsed() > HELLO {
                return Ok(());
            }
            if !wire.outbox.is_empty() {
                guest.write_all(&std::mem::take(&mut wire.outbox))?;
            }
        }
    }

    fn answer(self: &Arc<Self>, wire: &mut Wire, ask: Ask) {
        match ask {
            Ask::List => wire.send(&self.apps()),
            Ask::Wish { id, text, trail } => {
                if !self.wish(id, text, trail) {
                    wire.send(&Tell::Busy);
                }
            }
            Ask::Stop => self.stop.store(true, Ordering::Release),
            Ask::Fetch { id } => wire.send(&match self.shop.parcel(&id) {
                Ok(files) => Tell::Parcel { id, files },
                Err(e) => Tell::Failed(e.to_string()),
            }),
        }
    }
}

/// Lo schermo della prova, a metà grandezza, come lo vuole il tablet.
fn picture(path: &Path) -> Result<(u16, u16, Vec<u8>), Error> {
    fn bad<E>(_: E) -> Error {
        Error::Io(io::Error::new(ErrorKind::InvalidData, "immagine"))
    }
    let mut reader = png::Decoder::new(fs::File::open(path)?).read_info().map_err(bad)?;
    let mut data = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut data).map_err(bad)?;
    let (w, h, step) = (info.width as usize, info.height as usize, info.color_type.samples());
    if step < 3 || info.bit_depth != png::BitDepth::Eight {
        return Err(bad(()));
    }
    let mut out = Vec::with_capacity(w * h / 2);
    for (y, x) in (0..h / 2).flat_map(|y| (0..w / 2).map(move |x| (y, x))) {
        // Quattro punti ne fanno uno.
        let sum = |c: usize| [(0, 0), (0, 1), (1, 0), (1, 1)].iter().map(|(dy, dx)| data[((2 * y + dy) * w + 2 * x + dx) * step + c] as u32).sum::<u32>() + 2 >> 2;
        out.extend((((sum(0) >> 3) << 11 | (sum(1) >> 2) << 5 | sum(2) >> 3) as u16).to_le_bytes());
    }
    Ok(((w / 2) as u16, (h / 2) as u16, out))
}

/// Il codice dell'officina: quello di prima, o uno nuovo se non c'è o se lo si chiede.
pub fn code(shop: &Workshop, fresh: bool) -> Result<Code, Error> {
    let file = shop.code_file();
    if let Some(code) = fs::read_to_string(&file).ok().filter(|_| !fresh).and_then(|t| Code::read(&t)) {
        return Ok(code);
    }
    let code = Code::new(dice);
    fs::write(file, code.text())?;
    Ok(code)
}

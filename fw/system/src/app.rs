//! Apre un'app, risponde alle sue chiamate, la chiude.
//!
//! L'app in primo piano ha la macchina (ADR 0011): la ospita il task dello schermo, quindi finché c'è lei la schermata
//! iniziale è ferma per costruzione. Il suo secondo filo lo ospita il task "aiuto", sull'altro core.
//!
//! Che cosa vede, e nient'altro (ADR 0014):
//!
//! | memoria | dove | che cosa |
//! |---|---|---|
//! | framebuffer | PSRAM | i tre quadri dello schermo |
//! | codice e dati, poi memoria libera | PSRAM | una regione sola, che alla fine torna intera |
//! | stanze per comporre | RAM interna | quelle del sistema, che intanto non compone |
//! | pile e memoria veloce | RAM interna | ciò che avanza dalla pila di `main` |
//! | caratteri | PSRAM | quelli di `rusty-type`, una volta sola per tutte, in sola lettura ([`crate::fonts`]) |
//!
//! **Niente di ciò che dice un'app è fidato.** Ogni puntatore si controlla contro [`Memory`] prima di usarlo, e la sua
//! memoria si legge una volta sola, copiandola: intanto l'altro suo filo può cambiarla.

use core::{
    cell::{Cell, RefCell},
    sync::atomic::{AtomicBool, Ordering},
};
use crate::{files, memory, programs::Program, trip::{Baton, Note}};
use critical_section::Mutex;
use esp_hal::dma::Mem2MemEngine;
use log::{info, warn};
use rusty_abi::{self as abi, Error, FRAMES, Finger, Input, Span, Start, call, file};
use rusty_bsp::{
    backlight::Backlight,
    jpeg,
    panel::{self, Panel},
};
use rusty_bundle::{Launch, Quota};
use rusty_gfx::{Blits, Lane, MAX_COPY, Room};
use rusty_hal::{Display, SCREEN_H, SCREEN_W, TouchState};
use rusty_loader::{self as loader, Elf};
use rusty_mem::Regions;
use rusty_net::{ip, service, sockets};
use rusty_rt::{
    self as rt, Task,
    user::{self, Exit, GRAIN, Region, Reply, Rights, Space, System},
};
use rusty_ui::idle::{Idle, Light};

/// Memoria vietata sotto la pila del primo filo: chi la finisce si ferma lì. Sotto quella del secondo c'è il kernel.
const GAP: usize = 1024;
/// Due dita in alto agli angoli, per tanto: l'app si chiude, anche se è bloccata.
const HOLD_US: u64 = 600_000;
const CORNER: u16 = 120;

/// Un pezzo di memoria dell'app.
type Map = heapless::Vec<Region, 12>;

/// La memoria dell'app, come la vede chi controlla i suoi puntatori.
#[derive(Clone)]
struct Memory(Map);

impl Memory {
    /// Zero byte non toccano niente, e vanno bene dovunque: per un pezzo vuoto Rust dà un indirizzo finto (`NonNull::dangling`,
    /// cioè 1), e la posta, che spedisce zero byte per sapere se la rete c'è, riceveva `Pointer`.
    fn holds(&self, at: u32, len: u32, write: bool) -> bool {
        let (at, len) = (at as usize, len as usize);
        if len == 0 {
            return true;
        }
        self.0.iter().any(|r| (!write || r.rights == Rights::ReadWrite) && at >= r.start && len <= r.end - r.start && at - r.start <= r.end - r.start - len)
    }

    fn runs(&self, at: u32) -> bool {
        self.0.iter().any(|r| r.rights == Rights::ReadExecute && (r.start..r.end).contains(&(at as usize)))
    }
}

/// Il secondo filo, da far partire sull'altro core.
#[derive(Clone)]
struct Part {
    space: Space,
    memory: Memory,
    entry: u32,
    sp: usize,
    arg: u32,
    screen: Task,
}

/// Il filo che aspetta di partire, e com'è finito. `BUSY` dall'ordine alla fine.
static PART: Mutex<RefCell<Option<Part>>> = Mutex::new(RefCell::new(None));
static SECOND: Mutex<Cell<Option<Exit>>> = Mutex::new(Cell::new(None));
static BUSY: AtomicBool = AtomicBool::new(false);
/// Le ultime righe che l'app ha scritto nel registro: servono a chi la sta provando.
pub static SAID: Mutex<RefCell<heapless::String<{ abi::TALE }>>> = Mutex::new(RefCell::new(heapless::String::new()));
/// C'è un'app: il touch guarda se l'utente la vuole chiudere.
static OPEN: AtomicBool = AtomicBool::new(false);
/// L'app aperta ha acceso la camera, col permesso: può scattare da tutti e due i fili.
static SNAPS: AtomicBool = AtomicBool::new(false);

/// Ciò che serve solo al primo filo: lo schermo, la luce, le dita.
struct Front<'a> {
    stage: Stage<'a>,
    helper: Task,
    sp: usize,
    /// L'app può usare i file della microSD.
    card: bool,
    /// L'app può parlare con internet.
    net: bool,
    /// Come si chiama, per ritrovare ciò che ha affidato.
    id: &'a str,
    /// Le dita già giù all'apertura non contano finché non si staccano.
    held: bool,
    frames: u32,
    /// Può usare la camera; e dove ne vuole l'anteprima, e se allo specchio.
    camera: bool,
    /// Può ascoltare il microfono.
    mic: bool,
    eye: Option<(usize, usize, bool)>,
    /// Il quadro di video che il PPA sta mettendo nel framebuffer: [`Front::show`] aspetta che finisca.
    video: Option<rusty_bsp::pixels::Showing>,
}

/// Ciò che il sistema presta all'app finché c'è.
pub struct Stage<'a> {
    pub panel: &'a mut Panel,
    pub light: &'a mut Backlight,
    pub idle: &'a mut Idle,
    /// La luce scelta dall'utente.
    pub brightness: u8,
    /// La lingua scelta, come `rusty_ui::strings::Lang::code`.
    pub language: u8,
    /// Come si chiama l'app che apre il file con questo nome.
    pub opener: &'a dyn Fn(&str) -> Option<&'static str>,
    /// Dove l'app scrive a chi passa la mano.
    pub baton: Baton<'a>,
    /// L'anteprima della camera, per le app che hanno il permesso; e come l'utente la vuole vedere.
    pub preview: Option<&'a mut rusty_bsp::camera::Preview>,
    pub look: rusty_camera::Look,
}

/// Chi risponde alle chiamate di un filo.
struct Door<'a, 's, E: Mem2MemEngine> {
    memory: &'a Memory,
    space: &'a Space,
    blits: Blits<'a, E>,
    front: Option<Front<'s>>,
    screen: Task,
    /// La foto che questo filo sta sciogliendo. Si lascia prima che la memoria dell'app torni libera.
    photo: Option<jpeg::Work>,
}

/// Aggiunge una riga a [`SAID`]. Se non c'è posto se ne vanno le più vecchie.
fn say(line: &str) {
    critical_section::with(|cs| {
        let said = &mut *SAID.borrow_ref_mut(cs);
        let room = line.len() + 1;
        if said.len() + room > said.capacity() {
            let cut = said.ceil_char_boundary(said.len() / 2 + room);
            said.drain(..cut.min(said.len()));
        }
        let _ = said.push_str(line).and_then(|()| said.push('\n'));
    });
}

fn over(end: sockets::End) -> Error {
    match end {
        sockets::End::Over => Error::Over,
        sockets::End::NoName => Error::NotFound,
        sockets::End::Refused => Error::Refused,
        sockets::End::Lost => Error::Gone,
    }
}

/// Il prossimo stato delle dita: uno a quadro, così un tocco breve arriva all'app anche se è durato meno di un quadro. Avanza
/// solo per chi lo dà all'app (`next`): se no, mandando un quadro se ne perdeva uno, e coi quadri lenti un tocco intero
/// (2026-12-21).
fn fingers(next: bool) -> TouchState {
    if next { super::take_fingers().0.0 } else { super::seen_fingers() }
}

impl Front<'_> {
    /// Segue il risparmio dello schermo e restituisce le dita che l'app può vedere. Al buio si ferma qui: l'app riparte
    /// quando qualcuno tocca lo schermo. `next`: si passa allo stato dopo.
    fn look(&mut self, mut next: bool) -> TouchState {
        loop {
            let now = rt::now();
            let (touch, light) = self.stage.idle.step(&fingers(next), &service::gamepad(), now);
            self.held &= touch.count > 0;
            // Come nei menu: dal PC la luce scende solo ai picchi della radio.
            let full = super::fed_light(self.stage.brightness, super::strain());
            self.stage.light.set(match light {
                Light::Full => full,
                Light::Dim => full.div_ceil(4),
                Light::Off => 0,
            });
            if light != Light::Off || user::doomed() {
                if let Some((_, _, mirror)) = self.eye {
                    crate::camera::want(Some(rusty_camera::Look { straight: !mirror, ..self.stage.look }));
                }
                // Il riquadro dell'abbinamento sta sopra all'app, e finché c'è i tocchi sono suoi.
                crate::abbina::keep();
                crate::abbina::sync(self.stage.panel);
                if crate::abbina::touch(self.stage.panel, &touch) {
                    return TouchState::default();
                }
                return if self.held { TouchState::default() } else { touch };
            }
            // Al buio la camera si spegne: si guarda solo ciò che si vede.
            crate::camera::want(None);
            next = true;
            rt::park_until(now + 1_000_000);
        }
    }

    fn show(&mut self) -> Result<u32, Error> {
        self.look(false);
        self.video_done();
        // L'anteprima va sopra a ciò che l'app ha disegnato, nel rettangolo che lei lascia libero.
        if let (Some((x, y, _)), Some(preview)) = (self.eye, self.stage.preview.as_deref_mut())
            && matches!(crate::camera::state(), rusty_ui::camera::State::Live { .. })
        {
            let put = preview.put(self.stage.panel.back_buffer(), SCREEN_W, (x, y));
            if !matches!(rt::block_on_until(put, rt::now() + 50_000), Some(Ok(_))) {
                warn!("camera: l'anteprima non arriva all'app");
            }
        }
        // Il primo quadro prende il posto del lampo dell'apertura, che deve lasciare il buffer a schermo.
        if self.frames == 0 {
            crate::lampo::stop(false);
        }
        // Aspetta, lasciando il core, finché il quadro di prima è a schermo.
        if rt::block_on_until(self.stage.panel.shown(), rt::now() + 100_000).is_none() {
            return Err(Error::Device);
        }
        crate::abbina::before_present(self.stage.panel);
        if self.stage.panel.present().is_err() {
            return Err(Error::Device);
        }
        crate::abbina::after_present(self.stage.panel);
        self.frames += 1;
        Ok(self.stage.panel.back_index() as u32)
    }

    /// Aspetta il quadro di video in corso, se c'è. Il PPA ci mette pochi millesimi: se non finisce lo si ferma.
    fn video_done(&mut self) {
        if let Some(showing) = self.video.take()
            && !matches!(rt::block_on_until(showing.end(), rt::now() + 100_000), Some(Ok(())))
        {
            warn!("video: il PPA non ha finito il quadro");
        }
    }

    fn input(&mut self) -> Input {
        let (touch, pad) = (self.look(true), service::gamepad());
        let mut input = Input {
            count: touch.active().len() as u16,
            left: pad.left.into(),
            right: pad.right.into(),
            triggers: pad.triggers.into(),
            buttons: pad.buttons,
            ..Input::default()
        };
        for (to, p) in input.fingers.iter_mut().zip(touch.active()) {
            *to = Finger { id: p.id as u16, x: p.x, y: p.y };
        }
        input
    }
}

impl<E: Mem2MemEngine> Door<'_, '_, E> {
    /// I byte di `at` copiati nel kernel: l'app non può cambiarli mentre si leggono.
    fn read<const N: usize>(&self, at: u32, len: u32) -> Result<([u8; N], usize), Error> {
        if !self.memory.holds(at, len, false) {
            return Err(Error::Pointer);
        }
        let mut copy = [0; N];
        let n = N.min(len as usize);
        // SAFETY: memoria dell'app, controllata qui sopra, e sempre mappata per il kernel. Se l'altro filo la sta scrivendo si
        // leggono byte qualunque, e vanno bene tutti.
        unsafe { (at as *const u8).copy_to_nonoverlapping(copy.as_mut_ptr(), n) };
        Ok((copy, n))
    }

    fn log(&self, at: u32, len: u32) -> Result<u32, Error> {
        let (text, n) = self.read::<256>(at, len)?;
        for line in text[..n].utf8_chunks() {
            info!("app: {}", line.valid());
            say(line.valid());
        }
        Ok(0)
    }

    fn copy(&mut self, to: u32, from: u32, len: u32) -> Result<u32, Error> {
        if (to | from | len) % 64 != 0 || len == 0 || len as usize > MAX_COPY {
            return Err(Error::Value);
        }
        if !self.memory.holds(to, len, true) || !self.memory.holds(from, len, false) {
            return Err(Error::Pointer);
        }
        // SAFETY: memoria dell'app, controllata: a lei tocca non usarla intanto, e se lo fa rovina solo la sua. Resta dell'app
        // finché la copia è in corso: `Blits` finisce prima che la regione torni libera.
        unsafe { self.blits.copy(to as *mut u8, from as *const u8, len as usize) }.map_err(|_| Error::Device)?;
        Ok(0)
    }

    fn thread(&mut self, entry: u32, arg: u32) -> Result<u32, Error> {
        if !self.memory.runs(entry) {
            return Err(Error::Pointer);
        }
        let front = self.front.as_ref().ok_or(Error::Busy)?;
        if BUSY.swap(true, Ordering::AcqRel) {
            return Err(Error::Busy);
        }
        let part = Part { space: *self.space, memory: self.memory.clone(), entry, sp: front.sp, arg, screen: self.screen };
        critical_section::with(|cs| *PART.borrow_ref_mut(cs) = Some(part));
        front.helper.unpark();
        Ok(0)
    }

    fn opener(&self, at: u32, len: u32, to: u32, room: u32) -> Result<u32, Error> {
        let front = self.front.as_ref().ok_or(Error::Busy)?;
        if len as usize > file::PATH {
            return Err(Error::Value);
        }
        if !self.memory.holds(to, room, true) {
            return Err(Error::Pointer);
        }
        let (path, n) = self.read::<{ file::PATH }>(at, len)?;
        let name = core::str::from_utf8(&path[..n]).ok().and_then(front.stage.opener).ok_or(Error::NotFound)?;
        // Se non ci sta, la si taglia tra due lettere.
        let n = name.floor_char_boundary(room as usize);
        // SAFETY: memoria dell'app, controllata qui sopra.
        unsafe { name.as_ptr().copy_to_nonoverlapping(to as *mut u8, n) };
        Ok(n as u32)
    }

    /// L'app passa la mano: da qui può solo finire.
    #[inline(never)]
    fn hand(&mut self, [path, long, state, size, ..]: [u32; 6]) -> Result<(), Error> {
        if !self.front.as_ref().ok_or(Error::Busy)?.card {
            return Err(Error::Denied);
        }
        if long as usize > file::PATH || size as usize > abi::STATE {
            return Err(Error::Value);
        }
        if !self.memory.holds(path, long, false) || !self.memory.holds(state, size, false) {
            return Err(Error::Pointer);
        }
        let stage = &mut self.front.as_mut().ok_or(Error::Busy)?.stage;
        // Vanno dritti al loro posto, in PSRAM: con due copie sulla pila, e sotto la lettura delle schede delle app, la pila
        // di `main` finiva (2026-12-21).
        let (to_path, to_state) = stage.baton.room(long as usize, size as usize);
        // SAFETY: memoria dell'app, controllata qui sopra, e sempre mappata per il kernel. Se l'altro filo la sta scrivendo si
        // leggono byte qualunque, e vanno bene tutti.
        unsafe {
            (path as *const u8).copy_to_nonoverlapping(to_path.as_mut_ptr(), to_path.len());
            (state as *const u8).copy_to_nonoverlapping(to_state.as_mut_ptr(), to_state.len());
        }
        let path = stage.baton.path().ok_or(Error::Name)?;
        if (stage.opener)(path).is_none() {
            return Err(Error::NotFound);
        }
        stage.baton.pass();
        Ok(())
    }

    fn file(&mut self, at: u32, len: u32) -> Result<u32, Error> {
        if !self.front.as_ref().ok_or(Error::Busy)?.card {
            return Err(Error::Denied);
        }
        let (bytes, _) = self.read::<{ size_of::<file::Request>() }>(at, len)?;
        // SAFETY: `Request` è fatta solo di numeri senza buchi, e i byte che mancano sono zero.
        let ask = unsafe { bytes.as_ptr().cast::<file::Request>().read_unaligned() };
        let (start, len) = (ask.data.start, ask.data.len);
        let fill = matches!(ask.op, file::VOLUME | file::NEXT | file::READ);
        if len > file::MOST || fill && (start | len) % 64 != 0 {
            return Err(Error::Value);
        }
        if len > 0 && !self.memory.holds(start, len, fill) {
            return Err(Error::Pointer);
        }
        for path in [ask.path, ask.to] {
            if path.len as usize > file::PATH {
                return Err(Error::Value);
            }
            if path.len > 0 && !self.memory.holds(path.start, path.len, false) {
                return Err(Error::Pointer);
            }
        }
        // SAFETY: memoria dell'app, controllata qui sopra, e resta mappata finché `Hall` non ha aspettato la risposta.
        unsafe { files::begin(&ask, fill) }?;
        Ok(0)
    }

    fn random(&self, at: u32, len: u32) -> Result<u32, Error> {
        let mut dice = [0; 256];
        let dice = dice.get_mut(..len as usize).ok_or(Error::Value)?;
        if !self.memory.holds(at, len, true) {
            return Err(Error::Pointer);
        }
        rusty_bsp::dice::fill(dice);
        // SAFETY: memoria dell'app, controllata qui sopra.
        unsafe { dice.as_ptr().copy_to_nonoverlapping(at as *mut u8, dice.len()) };
        Ok(0)
    }

    /// Solo il primo filo di un'app col permesso può usare le prese.
    fn online(&self) -> Result<(), Error> {
        if self.front.as_ref().ok_or(Error::Busy)?.net { Ok(()) } else { Err(Error::Denied) }
    }

    fn connect(&mut self, at: u32, len: u32, port: u32) -> Result<u32, Error> {
        self.online()?;
        if len as usize > abi::NAME {
            return Err(Error::Value);
        }
        let port = u16::try_from(port).ok().filter(|p| *p != 0).ok_or(Error::Value)?;
        let (name, n) = self.read::<{ abi::NAME }>(at, len)?;
        let name = core::str::from_utf8(&name[..n]).ok().filter(|n| !n.is_empty()).ok_or(Error::Value)?;
        const { assert!(abi::NAME == sockets::NAME && abi::SOCKETS == sockets::MOST) };
        sockets::connect(name, port).ok_or(Error::Busy)
    }

    fn send(&mut self, socket: u32, at: u32, len: u32) -> Result<u32, Error> {
        self.online()?;
        if !self.memory.holds(at, len, false) {
            return Err(Error::Pointer);
        }
        // SAFETY: memoria dell'app, controllata qui sopra, ferma finché questo filo sta qui. Se l'altro filo la sta scrivendo
        // partono byte qualunque, ma suoi.
        let from = unsafe { core::slice::from_raw_parts(at as *const u8, len as usize) };
        sockets::send(socket, from).map(|n| n as u32).map_err(over)
    }

    fn recv(&mut self, socket: u32, at: u32, len: u32) -> Result<u32, Error> {
        self.online()?;
        if !self.memory.holds(at, len, true) {
            return Err(Error::Pointer);
        }
        // SAFETY: come in `send`.
        let to = unsafe { core::slice::from_raw_parts_mut(at as *mut u8, len as usize) };
        sockets::recv(socket, to).map(|n| n as u32).map_err(over)
    }

    fn keep(&mut self, at: u32, len: u32) -> Result<u32, Error> {
        let front = self.front.as_ref().ok_or(Error::Busy)?;
        const { assert!(abi::KEPT == rusty_settings::vault::MOST) };
        if len as usize > abi::KEPT {
            return Err(Error::Full);
        }
        if len > 0 && !self.memory.holds(at, len, false) {
            return Err(Error::Pointer);
        }
        // SAFETY: memoria dell'app, controllata qui sopra; vuota non si guarda.
        let what = if len == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(at as *const u8, len as usize) } };
        memory::keep(front.id, what).map(|()| 0)
    }

    /// Il suono dell'app: la banca si copia nella memoria del suono, il resto entra nella sua coda.
    fn sound(&mut self, operation: u32, a: u32, b: u32) -> Result<u32, Error> {
        use crate::sound::{Ask, ask};
        use rusty_abi::sound as op;
        self.front.as_ref().ok_or(Error::Busy)?;
        match operation {
            op::BANK => {
                if b > op::MOST {
                    return Err(Error::Full);
                }
                if b > 0 && !self.memory.holds(a, b, false) {
                    return Err(Error::Pointer);
                }
                // SAFETY: memoria dell'app, controllata qui sopra; vuota non si guarda.
                let bytes = if b == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(a as *const u8, b as usize) } };
                let t = rt::now();
                let (effects, songs) = crate::sound::load(bytes).map_err(|e| {
                    warn!("{}: la banca dei suoni non va, {e:?}", self.front.as_ref().map_or("", |f| f.id));
                    Error::Format
                })?;
                info!("{}: banca dei suoni, {b} byte, {effects} effetti e {songs} brani in {} us", self.front.as_ref().map_or("", |f| f.id), rt::now() - t);
                Ok((effects | songs << 16) as u32)
            }
            op::EFFECT | op::SYSTEM => {
                let (volume, pan, quarters) = op::unplay(b);
                let play = rusty_audio::Play { volume: volume as f32 / 128.0, pan: pan as f32 / 127.0, transpose: quarters as f32 / 4.0 };
                ask(if operation == op::EFFECT { Ask::Effect(a, play) } else { Ask::Cue(a, play) });
                Ok(0)
            }
            op::MUSIC => {
                ask(Ask::Music((a != op::NONE).then_some(a)));
                Ok(0)
            }
            op::JINGLE => {
                ask(Ask::Jingle(a));
                Ok(0)
            }
            op::INTENSITY => {
                ask(Ask::Intensity(a.min(2) as u8));
                Ok(0)
            }
            op::LISTEN => {
                let front = self.front.as_ref().ok_or(Error::Busy)?;
                if !front.mic {
                    return Err(Error::Denied);
                }
                if (a != 0) != crate::mic::wanted() {
                    info!("{}: {} il microfono", front.id, if a != 0 { "accende" } else { "spegne" });
                }
                crate::mic::want(a != 0);
                Ok(0)
            }
            op::HEARD => {
                if !self.front.as_ref().is_some_and(|f| f.mic) {
                    return Err(Error::Denied);
                }
                let bytes = b.checked_mul(2).ok_or(Error::Pointer)?;
                if b > 0 && !self.memory.holds(a, bytes, true) {
                    return Err(Error::Pointer);
                }
                // SAFETY: memoria dell'app, scrivibile, controllata qui sopra, allineata a 2 (lo controlla `align_to`).
                let out = if b == 0 { &mut [][..] } else { unsafe { core::slice::from_raw_parts_mut(a as *mut u8, bytes as usize) } };
                // SAFETY: due byte qualunque sono un campione valido.
                let (head, out, _) = unsafe { out.align_to_mut::<i16>() };
                if !head.is_empty() {
                    return Err(Error::Pointer);
                }
                let (n, lost) = crate::mic::take(out);
                if lost > 0 {
                    info!("app: microfono, {lost} campioni persi ({} ms) perché l'app non li prendeva", lost as u64 * 1000 / rusty_audio::RATE as u64);
                }
                Ok(n as u32)
            }
            op::LEVEL => Ok(if self.front.as_ref().is_some_and(|f| f.mic) { crate::mic::level() } else { 0 }),
            op::TAPE => {
                let bytes = b.checked_mul(2).ok_or(Error::Pointer)?;
                if b > 0 && !self.memory.holds(a, bytes, false) {
                    return Err(Error::Pointer);
                }
                // SAFETY: memoria dell'app, controllata qui sopra.
                let samples = if b == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(a as *const u8, bytes as usize) } };
                // SAFETY: due byte qualunque sono un campione valido.
                let (head, samples, _) = unsafe { samples.align_to::<i16>() };
                if !head.is_empty() {
                    return Err(Error::Pointer);
                }
                Ok(crate::tape::put(samples) as u32)
            }
            op::TAPE_STEREO => {
                let bytes = b.checked_mul(2).ok_or(Error::Pointer)?;
                if b > 0 && !self.memory.holds(a, bytes, false) {
                    return Err(Error::Pointer);
                }
                // SAFETY: memoria dell'app, controllata qui sopra.
                let values = if b == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(a as *const u8, bytes as usize) } };
                // SAFETY: quattro byte qualunque sono una coppia di campioni valida.
                let (head, pairs, _) = unsafe { values.align_to::<[i16; 2]>() };
                if !head.is_empty() {
                    return Err(Error::Pointer);
                }
                Ok(crate::tape::put_stereo(pairs) as u32 * 2)
            }
            op::TAPE_LEFT => Ok(crate::tape::left()),
            op::TAPE_STOP => {
                crate::tape::stop();
                Ok(0)
            }
            _ => Err(Error::Value),
        }
    }

    fn kept(&mut self, at: u32, len: u32) -> Result<u32, Error> {
        let front = self.front.as_ref().ok_or(Error::Busy)?;
        if !self.memory.holds(at, len, true) {
            return Err(Error::Pointer);
        }
        let mut n = 0;
        memory::kept(front.id, |what| {
            n = what.len().min(len as usize);
            // SAFETY: memoria dell'app, controllata qui sopra.
            unsafe { what.as_ptr().copy_to_nonoverlapping(at as *mut u8, n) };
        })?;
        Ok(n as u32)
    }

    /// Le intestazioni le ha lette l'app: qui contano le misure, che dicono al chip dove scrivere.
    #[inline(never)]
    fn photo(&mut self, at: u32, len: u32) -> Result<(u32, u32), Error> {
        self.photo = None;
        if (at, len) == (0, 0) {
            return Ok((0, 0));
        }
        if len as usize != size_of::<abi::jpeg::Plan>() {
            return Err(Error::Value);
        }
        let (bytes, _) = self.read::<{ size_of::<abi::jpeg::Plan>() }>(at, len)?;
        // SAFETY: `Plan` è fatto solo di numeri senza buchi, e i byte ci sono tutti.
        let plan = unsafe { bytes.as_ptr().cast::<abi::jpeg::Plan>().read_unaligned() };
        if !self.memory.holds(plan.data.start, plan.data.len, false) || !self.memory.holds(plan.bands.start, plan.bands.len, true) {
            return Err(Error::Pointer);
        }
        // SAFETY: memoria dell'app, controllata qui sopra, che resta mappata finché c'è `Door`. Se l'app la usa intanto
        // rovina solo la sua foto.
        let (work, rows, step) = unsafe { jpeg::Work::begin(&plan) }.map_err(|e| match e {
            jpeg::Refusal::Value => Error::Value,
            jpeg::Refusal::Busy => Error::Busy,
        })?;
        self.photo = Some(work);
        Ok((rows, step))
    }

    fn band(&mut self) -> Result<u32, Error> {
        /// Una fascia è al massimo mezzo mega, e il chip ci mette pochi millesimi: oltre, i dati sono finiti prima.
        const LATE_US: u64 = 100_000;
        let work = self.photo.as_mut().ok_or(Error::Busy)?;
        match rt::block_on_until(work.next(), rt::now() + LATE_US) {
            Some(Ok(rows)) => Ok(rows),
            _ => {
                self.photo = None;
                Err(Error::Device)
            }
        }
    }

    /// Accende o spegne la camera, e dice com'è.
    fn camera(&mut self, x: u32, y: u32, mode: u32) -> Result<u32, Error> {
        let front = self.front.as_mut().ok_or(Error::Busy)?;
        if !front.camera {
            return Err(Error::Denied);
        }
        let (w, h) = abi::camera::PREVIEW;
        if mode & abi::camera::ON == 0 {
            front.eye = None;
            SNAPS.store(false, Ordering::Release);
            crate::camera::want(None);
            return Ok(0);
        }
        if x + w > SCREEN_W as u32 || y + h > SCREEN_H as u32 {
            return Err(Error::Value);
        }
        if front.eye.is_none() {
            info!("{}: accende la camera", front.id);
        }
        let mirror = mode & abi::camera::MIRROR != 0;
        front.eye = Some((x as usize, y as usize, mirror));
        SNAPS.store(true, Ordering::Release);
        crate::camera::want(Some(rusty_camera::Look { straight: !mirror, ..front.stage.look }));
        match crate::camera::state() {
            rusty_ui::camera::State::Live { .. } => Ok(abi::camera::LIVE),
            rusty_ui::camera::State::Starting => Ok(0),
            rusty_ui::camera::State::Missing => Err(Error::Gone),
        }
    }

    /// Comprime il prossimo quadro intero nella memoria dell'app.
    fn snap(&mut self, at: u32, len: u32, quality: u32) -> Result<u32, Error> {
        // Anche dal secondo filo, che non ha `front`: vale ciò che ha deciso il primo.
        if !SNAPS.load(Ordering::Acquire) {
            return Err(if self.front.as_ref().is_some_and(|f| !f.camera) { Error::Denied } else { Error::Busy });
        }
        if at % 128 != 0 || len % 128 != 0 || len == 0 || !self.memory.holds(at, len, true) {
            return Err(Error::Pointer);
        }
        if !(1..=100).contains(&quality) {
            return Err(Error::Value);
        }
        // SAFETY: memoria dell'app, controllata qui sopra; l'app aspetta qui finché il chip non ha finito.
        let out = unsafe { core::slice::from_raw_parts_mut(at as *mut u8, len as usize) };
        match crate::camera::snap(out, quality as u8) {
            Ok(n) => Ok(n as u32),
            Err(rusty_bsp::jpeg::Squeeze::Full) => Err(Error::Full),
            Err(rusty_bsp::jpeg::Squeeze::Busy) => Err(Error::Busy),
            Err(rusty_bsp::jpeg::Squeeze::Failed) => Err(Error::Device),
        }
    }

    /// Comincia a mettere a schermo un quadro di video col PPA: [`call::VIDEO`].
    fn video(&mut self, at: u32, len: u32) -> Result<u32, Error> {
        use abi::video::{BT709, FULL, POINTS, Plan, line};
        use rusty_bsp::pixels::{self, Colors, Frame, Refusal};
        if self.front.is_none() {
            return Err(Error::Busy);
        }
        if len as usize != size_of::<Plan>() {
            return Err(Error::Value);
        }
        let (bytes, _) = self.read::<{ size_of::<Plan>() }>(at, len)?;
        // SAFETY: `Plan` è fatto solo di numeri senza buchi, e i byte ci sono tutti.
        let plan = unsafe { bytes.as_ptr().cast::<Plan>().read_unaligned() };
        let Span { start, len: bytes } = plan.data;
        if start % 128 != 0 || bytes % 128 != 0 || bytes == 0 || !self.memory.holds(start, bytes, false) {
            return Err(Error::Pointer);
        }
        let (width, height) = (plan.width as usize, plan.height as usize);
        if line(width, plan.colors) * height > bytes as usize {
            return Err(Error::Value);
        }
        let front = self.front.as_mut().ok_or(Error::Busy)?;
        front.video_done();
        // SAFETY: memoria dell'app, controllata qui sopra, righe di cache intere: si scrive in memoria ciò che la cache
        // ricorda, e basta.
        let data = unsafe { core::slice::from_raw_parts(start as *const u8, bytes as usize) };
        esp_hal::dma::aligned::DmaAlignedRef::new(data).map_err(|_| Error::Pointer)?.writeback();
        let frame = Frame { at: data.as_ptr(), width, height, crop: plan.crop.map(usize::from), points: plan.colors & POINTS != 0 };
        let colors = Colors { bt709: plan.colors & BT709 != 0, full: plan.colors & FULL != 0 };
        let (to, scale) = ((plan.at[0] as usize, plan.at[1] as usize), (plan.scale[0] as usize, plan.scale[1] as usize));
        let screen = front.stage.panel.back_buffer().as_mut_ptr();
        // SAFETY: il quadro resta dell'app finché c'è `Front`, che tiene il risultato e lo butta prima (fermando il PPA);
        // se l'app lo scrive intanto rovina solo la sua immagine. Il framebuffer in cui l'app disegna non va a schermo
        // finché `show` non ha aspettato il PPA, e la CPU non lo legge: lo scrivono solo i DMA.
        let start = unsafe { pixels::enlarge(frame, screen, SCREEN_W, SCREEN_H, to, scale, colors) };
        match rt::block_on_until(start, rt::now() + 100_000) {
            Some(Ok(showing)) => {
                front.video = Some(showing);
                Ok(0)
            }
            Some(Err(Refusal::Size)) => Err(Error::Value),
            Some(Err(Refusal::Off)) | None => Err(Error::Device),
        }
    }

    /// Righe del framebuffer in cui l'app disegna, da rileggere: [`call::UNDER`].
    fn under(&mut self, at: u32, len: u32) -> Result<u32, Error> {
        let front = self.front.as_mut().ok_or(Error::Busy)?;
        front.video_done();
        let screen = front.stage.panel.back_buffer().as_ptr_range();
        let (at, len) = (at as usize, len as usize);
        if at % 128 != 0 || len % 128 != 0 || at < screen.start as usize || at > screen.end as usize || len > screen.end as usize - at {
            return Err(Error::Pointer);
        }
        // SAFETY: righe di cache intere del framebuffer dell'app, controllate qui sopra. Lì scrivono solo i DMA: la cache non ha
        // niente da salvare, e se l'app ci ha scritto a mano perde solo quello.
        rusty_bsp::cache::discard(unsafe { core::slice::from_raw_parts_mut(at as *mut u8, len) });
        Ok(0)
    }

    fn filed(&mut self, at: u32, len: u32) -> Result<u32, Error> {
        let len = len.min(size_of::<file::Answer>() as u32);
        if self.front.is_none() {
            return Err(Error::Busy);
        }
        if at % 8 != 0 || !self.memory.holds(at, len, true) {
            return Err(Error::Pointer);
        }
        let answer = files::answer().ok_or(Error::Busy)?;
        // SAFETY: memoria dell'app, controllata qui sopra; `Answer` è fatta solo di numeri, senza buchi.
        unsafe { (&raw const answer).cast::<u8>().copy_to_nonoverlapping(at as *mut u8, len as usize) };
        Ok(0)
    }

    fn answer(&mut self, number: u32, [a, b, c, d, ..]: [u32; 6]) -> Result<(u32, u32), Error> {
        let one = |r: Result<u32, Error>| r.map(|a| (a, 0));
        match number {
            call::LOG => one(self.log(a, b)),
            call::NOW => {
                let now = rt::now();
                Ok((now as u32, (now >> 32) as u32))
            }
            call::PARK => {
                let mut until = a as u64 | (b as u64) << 32;
                if let Some(front) = &mut self.front {
                    front.look(false);
                    // Lo schermo si abbassa anche se l'app dorme.
                    until = until.min(front.stage.idle.deadline(rt::now()).unwrap_or(u64::MAX));
                }
                if !user::doomed() {
                    rt::park_until(until);
                }
                Ok((0, 0))
            }
            call::UNPARK => {
                match (a, &self.front) {
                    (0, _) => self.screen.unpark(),
                    (1, Some(front)) => front.helper.unpark(),
                    (1, None) => rt::Task::current().unpark(),
                    _ => return Err(Error::Value),
                }
                Ok((0, 0))
            }
            call::THREAD => one(self.thread(a, b)),
            call::INPUT => {
                let len = b.min(size_of::<Input>() as u32);
                if a % 4 != 0 || !self.memory.holds(a, len, true) {
                    return Err(Error::Pointer);
                }
                let input = self.front.as_mut().ok_or(Error::Busy)?.input();
                // SAFETY: memoria dell'app, controllata qui sopra; `Input` è fatta solo di numeri, senza buchi.
                unsafe { (&raw const input).cast::<u8>().copy_to_nonoverlapping(a as *mut u8, len as usize) };
                Ok((0, 0))
            }
            call::COPY => one(self.copy(a, b, c)),
            call::SYNC => {
                self.blits.wait();
                Ok((0, 0))
            }
            call::FILE => one(self.file(a, b)),
            call::FILED => one(self.filed(a, b)),
            call::OPENER => one(self.opener(a, b, c, d)),
            call::RANDOM => one(self.random(a, b)),
            call::CLOCK => {
                if a % 8 != 0 || !self.memory.holds(a, 8, true) {
                    return Err(Error::Pointer);
                }
                let now: i64 = ip::clock().ok_or(Error::NotFound)?;
                // SAFETY: memoria dell'app, controllata e allineata qui sopra.
                unsafe { (a as *mut i64).write(now) };
                Ok((0, 0))
            }
            call::CONNECT => one(self.connect(a, b, c)),
            call::SEND => one(self.send(a, b, c)),
            call::RECV => one(self.recv(a, b, c)),
            call::HANG_UP => {
                self.online()?;
                sockets::close(a);
                Ok((0, 0))
            }
            call::KEEP => one(self.keep(a, b)),
            call::KEPT => one(self.kept(a, b)),
            call::JPEG => self.photo(a, b),
            call::BAND => one(self.band()),
            call::SHOW => one(self.front.as_mut().ok_or(Error::Busy)?.show()),
            call::CAMERA => one(self.camera(a, b, c)),
            call::SNAP => one(self.snap(a, b, c)),
            call::SOUND => one(self.sound(a, b, c)),
            call::VIDEO => one(self.video(a, b)),
            call::UNDER => one(self.under(a, b)),
            _ => Err(Error::Unknown),
        }
    }
}

impl<E: Mem2MemEngine> System for Door<'_, '_, E> {
    fn call(&mut self, number: u32, args: [u32; 6]) -> Reply {
        if number == call::EXIT {
            return Reply::Exit(args[0]);
        }
        if number == call::HAND {
            return match self.hand(args) {
                Ok(()) => Reply::Exit(0),
                Err(e) => Reply::Back(e.code(), 0),
            };
        }
        match self.answer(number, args) {
            Ok((a, b)) => Reply::Back(a, b),
            Err(e) => Reply::Back(e.code(), 0),
        }
    }
}

/// Ospita il secondo filo, se un'app l'ha chiesto. Lo chiama il task "aiuto" quando non ha un quadro da comporre.
pub fn second<E: Mem2MemEngine>(lane: &mut Lane<E>) -> bool {
    let Some(part) = critical_section::with(|cs| PART.borrow_ref_mut(cs).take()) else { return false };
    let mut door = Door { memory: &part.memory, space: &part.space, blits: lane.blits(), front: None, screen: part.screen, photo: None };
    // Il secondo filo di un'app sta sul core della radio, e può lavorare quanto vuole (Rusty-Cat ci disegna 1,6 s di
    // personaggi): gira sotto la radio, che così non resta mai senza tempo. Il sistema riprende la sua priorità dopo.
    let was = rt::set_priority(SECOND_PRIO);
    let exit = user::run(&part.space, part.entry as usize, part.sp, part.arg as usize, &mut door);
    rt::set_priority(was);
    drop(door);
    match exit {
        Ok(Exit::Killed) => {}
        Ok(e) => {
            // È finito lui per primo: con lui finisce l'app.
            critical_section::with(|cs| SECOND.borrow(cs).set(Some(e)));
            user::kill();
        }
        Err(e) => {
            log::error!("app: il secondo filo non parte, {e:?}");
            user::kill();
        }
    }
    BUSY.store(false, Ordering::Release);
    part.screen.unpark();
    true
}

/// Guarda se l'utente vuole chiudere l'app. Lo chiama il task del touch, a ogni lettura: `since` è suo.
pub fn watch_corners(touch: &TouchState, since: &mut Option<u64>) {
    let at = |right: bool| touch.active().iter().any(|p| p.y < CORNER && if right { p.x as usize >= SCREEN_W - CORNER as usize } else { p.x < CORNER });
    if !OPEN.load(Ordering::Acquire) || !at(false) || !at(true) {
        *since = None;
        return;
    }
    let now = rt::now();
    if now - *since.get_or_insert(now) >= HOLD_US {
        *since = None;
        user::kill();
    }
}

/// Perché un'app non parte.
#[derive(Debug)]
pub enum Trouble {
    File,
    /// Vuole un modulo che non c'è.
    Module,
    Memory,
    /// Il chip non protegge come si vuole: il registro dice perché.
    Chip,
}

/// Com'è finita un'app che è partita.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    Well,
    /// L'ha chiusa l'utente.
    Closed,
    Badly,
}

/// Di chi è un pezzo di memoria.
/// Il secondo filo delle app: appena sotto la radio (`PRIO_NET` in `main.rs`).
pub(crate) const SECOND_PRIO: u8 = 9;

const APP: rusty_mem::Owner = 1;
const FILE: rusty_mem::Owner = 2;
#[cfg(not(feature = "usb-boot"))]
const FONTS: rusty_mem::Owner = 3;

/// Un programma già in memoria, pronto a partire.
struct Image {
    /// Il programma, `size` byte, e poi la memoria libera dell'app.
    room: rusty_mem::Span,
    size: usize,
    entry: u32,
    parts: heapless::Vec<(u32, u32, loader::Rights), { loader::MAX_SEGMENTS }>,
    /// Le due pile in PSRAM, quando nella RAM interna non entrano: pila 2, vuoto, pila 1, subito sotto il programma.
    piles: Option<rusty_mem::Span>,
}

/// Dove stanno le app.
pub struct Hall {
    psram: Regions<4, 4096>,
    fast: Span,
    rooms: [u32; 2],
    /// I caratteri delle app.
    fonts: Span,
}

impl Hall {
    /// `psram` e `fast` sono tutta la memoria per le app, per sempre. `rooms` sono quelle dei due core.
    pub fn new(psram: &'static mut [u8], fast: &'static mut [u8], rooms: [*mut Room; 2]) -> Self {
        let span = |m: &mut [u8]| {
            let start = (m.as_ptr() as usize).next_multiple_of(GRAIN);
            let end = (m.as_ptr() as usize + m.len()) & !(GRAIN - 1);
            Span { start: start as u32, len: (end - start) as u32 }
        };
        info!("per le app: {} KB di PSRAM, {} KB di RAM interna", psram.len() / 1024, fast.len() / 1024);
        let regions = Regions::new(psram.as_ptr() as usize, psram.len());
        let shelf = crate::fonts::shelf();
        #[cfg(feature = "usb-boot")]
        let fonts = Span { start: shelf.as_ptr() as u32, len: shelf.len() as u32 };
        #[cfg(not(feature = "usb-boot"))]
        let mut regions = regions;
        #[cfg(not(feature = "usb-boot"))]
        let fonts = {
            let r = regions.take(FONTS, shelf.len(), GRAIN).expect("PSRAM per i caratteri");
            // SAFETY: regione presa adesso, per sempre, dalla memoria data a `Hall`; nessun altro la usa.
            unsafe { core::slice::from_raw_parts_mut(r.start as *mut u8, shelf.len()) }.copy_from_slice(shelf);
            Span { start: r.start as u32, len: shelf.len() as u32 }
        };
        Self { psram: regions, fast: span(fast), rooms: rooms.map(|r| r as u32), fonts }
    }

    /// Apre il programma `file` e torna quando l'app è finita, comunque sia finita. `name` serve al registro.
    pub fn open<E: Mem2MemEngine>(&mut self, name: &str, program: Program, quota: Quota, stage: Stage, note: &Note, lane: &mut Lane<E>, helper: Task) -> Result<End, Trouble> {
        let t = rt::now();
        let image = program.read(|file| self.load(name, file, quota)).unwrap_or(Err(Trouble::File));
        self.start(t, name, image, quota, stage, note, lane, helper)
    }

    #[allow(clippy::too_many_arguments)]
    fn start<E: Mem2MemEngine>(&mut self, t: u64, name: &str, image: Result<Image, Trouble>, quota: Quota, stage: Stage, note: &Note, lane: &mut Lane<E>, helper: Task) -> Result<End, Trouble> {
        let end = image.and_then(|image| self.host(t, name, image, quota, stage, note, lane, helper));
        self.psram.release(APP);
        end
    }

    /// Come [`Hall::open`], col programma nella cartella dell'app sulla microSD.
    /// `print`: l'impronta che il programma deve avere, per quelli che il sistema stesso ha messo sulla microSD.
    pub fn open_card<E: Mem2MemEngine>(&mut self, launch: &Launch, print: Option<&[u8; 32]>, stage: Stage, note: &Note, lane: &mut Lane<E>, helper: Task) -> Result<End, Trouble> {
        let t = rt::now();
        let mut path = heapless::String::<{ file::PATH }>::new();
        for part in [launch.place, "/", launch.file] {
            path.push_str(part).map_err(|_| Trouble::File)?;
        }
        let psram = &mut self.psram;
        let read = files::load(&path, |size| {
            // In cima: sotto resta un buco solo per l'app, che poi si allunga dove stava il file (`grow`).
            let room = psram.take_top(FILE, size.max(1), 128).ok()?;
            // SAFETY: la regione è presa adesso da memoria data a `Hall` per sempre, e si lascia qui sotto, quando non la usa
            // più nessuno.
            Some(unsafe { core::slice::from_raw_parts_mut(room.start as *mut u8, room.len) })
        });
        let end = match read {
            Ok((file, size)) => {
                info!("{}: {} KB letti in {} us", launch.id, size / 1024, rt::now() - t);
                let t = rt::now();
                let image = match print {
                    Some(print) if crate::programs::fingerprint(&file[..size]) != *print => {
                        log::error!("{}: il programma sulla microSD non è quello del sistema", launch.id);
                        Err(Trouble::File)
                    }
                    _ => self.load(launch.id, &file[..size], launch.quota),
                };
                let mut image = image;
                if print.is_some() {
                    info!("{}: impronta controllata in {} us", launch.id, rt::now() - t);
                }
                // Il file non serve più: la sua memoria torna libera prima che l'app parta.
                self.psram.release(FILE);
                if let Ok(image) = &mut image {
                    self.grow(launch.id, image, launch.quota);
                }
                return self.start(t, launch.id, image, launch.quota, stage, note, lane, helper);
            }
            Err(e) => {
                log::error!("{}: il programma non si legge, {e:?}", launch.id);
                Err(Trouble::File)
            }
        };
        self.psram.release(FILE);
        end
    }

    /// Se l'app ha avuto meno memoria di quanta ne chiede, la allunga nel posto lasciato dal file del programma: mentre lo
    /// si leggeva occupava la PSRAM (1,6 MB per YouTube), e l'app ne aveva tanto di meno.
    fn grow(&mut self, name: &str, image: &mut Image, quota: Quota) {
        let (want, have) = (quota.memory as usize * 1024, image.room.len - image.size);
        if have >= want {
            return;
        }
        let start = image.piles.map_or(image.room.start, |p| p.start);
        let more = self.psram.grow(APP, start, want - have);
        if more > 0 {
            // SAFETY: memoria appena aggiunta alla regione dell'app, dove stava il file, che nessuno usa più.
            unsafe { core::slice::from_raw_parts_mut(image.room.end() as *mut u8, more) }.fill(0);
            image.room.len += more;
            info!("{name}: col posto del programma letto, {} KB", (image.room.len - image.size) / 1024);
        }
    }

    /// Prende la memoria dell'app e ci mette il programma. La lascia [`Hall::start`].
    fn load(&mut self, name: &str, file: &[u8], quota: Quota) -> Result<Image, Trouble> {
        let bad = |e: loader::Error| {
            log::error!("{name}: il programma non va, {e:?}");
            Trouble::File
        };
        let elf = Elf::parse(file).map_err(bad)?;
        if let Some(module) = elf.needed().next() {
            log::error!("{name}: manca il modulo {module}");
            return Err(Trouble::Module);
        }
        let size = elf.size() as usize;
        let (pile, pile_2) = (quota.stack as usize * 1024, quota.helper as usize * 1024);
        // Almeno un po' di memoria veloce deve restare: `Start` la promette. Se le pile non ci stanno vanno in PSRAM, che
        // passa dalla cache: le app d'ufficio chiedono 64-80 KB per pila, e con trasmissione, suono e AES la RAM interna
        // libera è sui 55 KB. Stanno in fondo alla memoria dell'app, sotto il programma: sotto la pila 2 c'è memoria che
        // l'app non vede, fra le due un vuoto vietato, e la pila 1 tocca il codice, così le due regioni costano una voce
        // della PMP in meno (col PDF le voci erano finite).
        let align = elf.align() as usize;
        let below = if pile + pile_2 + GAP + GRAIN > self.fast.len as usize {
            info!("{name}: pile da {} e {} KB in PSRAM, la RAM interna libera è {} KB", quota.stack, quota.helper, self.fast.len / 1024);
            (pile_2 + GAP + pile).next_multiple_of(align.max(GRAIN))
        } else {
            0
        };
        // Chi chiede quasi tutta la memoria si accontenta di quella che c'è, se non manca più di un quarto: quanta ne resta
        // dipende anche da quanto è grande il suo programma. Con l'avvio dal PC i programmi stanno in PSRAM, e basta la metà della metà.
        let least = if cfg!(feature = "usb-boot") { 1 } else { 3 };
        let want = quota.memory as usize * 1024;
        let size_all = below + size;
        let whole = match self.psram.take(APP, size_all + want, align) {
            Err(rusty_mem::Error::Full { largest }) if largest >= size_all + want / 4 * least + align => {
                let less = (largest - align) & !(GRAIN - 1);
                info!("{name}: voleva {} KB, ne ha {}", want / 1024, (less - size_all) / 1024);
                self.psram.take(APP, less, align)
            }
            done => done,
        }
        .map_err(|e| {
            log::error!("{name}: memoria, {e:?}");
            Trouble::Memory
        })?;
        let piles = (below > 0).then(|| rusty_mem::Span { start: whole.start, len: below });
        let room = rusty_mem::Span { start: whole.start + below, len: whole.len - below };
        // SAFETY: la regione è di questa app, presa adesso da memoria data a `Hall` per sempre, e nessun altro la usa.
        let memory = unsafe { core::slice::from_raw_parts_mut(room.start as *mut u8, room.len) };
        let (image, heap) = memory.split_at_mut(size);
        let loaded = elf.load(room.start as u32, image, &[]).map_err(bad)?;
        user::publish(image);
        heap.fill(0);
        let entry = loaded.entry().ok_or(Trouble::File)?;
        Ok(Image { room, size, entry, parts: loaded.regions().collect(), piles })
    }

    #[allow(clippy::too_many_arguments)]
    fn host<'s, E: Mem2MemEngine>(&mut self, begin: u64, name: &'s str, image: Image, quota: Quota, stage: Stage<'s>, note: &Note, lane: &mut Lane<E>, helper: Task) -> Result<End, Trouble> {
        let Image { room, size, entry, parts, piles } = image;
        #[cfg(feature = "samples")]
        rt::samples::start();
        let heap = room.start + size;
        let (pile, pile_2) = (quota.stack as usize * 1024, quota.helper as usize * 1024);
        // SAFETY: la memoria veloce è delle app, e adesso non ce n'è nessuna.
        unsafe { core::slice::from_raw_parts_mut(self.fast.start as *mut u8, self.fast.len as usize) }.fill(0);

        // Dal basso: pila 2, vuoto, pila 1, memoria veloce. Con le pile in PSRAM la memoria veloce è tutta la RAM interna.
        let fast_end = (self.fast.start + self.fast.len) as usize;
        let (stack_2, stack, top, fast) = match piles {
            Some(p) => {
                // SAFETY: PSRAM dell'app presa in `load` per queste pile; l'app non è ancora partita.
                unsafe { core::slice::from_raw_parts_mut(p.start as *mut u8, p.len) }.fill(0);
                let top = p.start + p.len;
                (p.start, top - pile, top, self.fast.start as usize)
            }
            None => {
                let stack_2 = self.fast.start as usize;
                let stack = stack_2 + pile_2 + GAP;
                (stack_2, stack, stack + pile, stack + pile)
            }
        };
        let back = stage.panel.back_index();
        let frames = stage.panel.frames();
        // In cima alla memoria libera: `Start`, e ciò che l'app deve trovare.
        let card = heap.next_multiple_of(64);
        let (document, state, tale) = (note.path().as_bytes(), note.state(), note.tale());
        let texts = card + size_of::<Start>();
        let after = (texts + document.len() + state.len() + tale.len()).next_multiple_of(64);
        if after >= room.end() {
            return Err(Trouble::Memory);
        }
        // SAFETY: memoria dell'app, che non è ancora partita; ci stanno, per il controllo qui sopra.
        unsafe {
            document.as_ptr().copy_to_nonoverlapping(texts as *mut u8, document.len());
            state.as_ptr().copy_to_nonoverlapping((texts + document.len()) as *mut u8, state.len());
            tale.as_ptr().copy_to_nonoverlapping((texts + document.len() + state.len()) as *mut u8, tale.len());
        }
        let start = Start {
            version: abi::VERSION,
            heap: Span { start: after as u32, len: (room.end() - after) as u32 },
            fast: Span { start: fast as u32, len: (fast_end - fast) as u32 },
            rooms: self.rooms,
            frames: core::array::from_fn(|i| (frames + i * panel::FB_BYTES) as u32),
            width: SCREEN_W as u32,
            height: SCREEN_H as u32,
            back: back as u32,
            lang: (stage.language != 0) as u32,
            document: Span { start: texts as u32, len: document.len() as u32 },
            state: Span { start: (texts + document.len()) as u32, len: state.len() as u32 },
            tale: Span { start: (texts + document.len() + state.len()) as u32, len: tale.len() as u32 },
            zone: crate::memory::current().zone as u32,
            fonts: crate::fonts::FACES.map(|(at, len)| Span { start: self.fonts.start + at as u32, len: len as u32 }),
            language: stage.language as u32,
        };
        const { assert!(FRAMES == panel::BUFFERS && abi::ROOM == size_of::<Room>()) };
        // SAFETY: in cima alla memoria libera dell'app, allineato a 64.
        unsafe { (card as *mut Start).write(start) };

        let mut map = Map::new();
        let mut add = |start: usize, end: usize, rights| map.push(Region { start, end, rights }).map_err(|_| Trouble::Memory);
        add(frames, (frames + panel::FB_BYTES * FRAMES).next_multiple_of(GRAIN), Rights::ReadWrite)?;
        for (start, end, rights) in parts {
            let rights = match rights {
                loader::Rights::Read => Rights::Read,
                loader::Rights::ReadWrite => Rights::ReadWrite,
                loader::Rights::ReadExecute => Rights::ReadExecute,
            };
            add(start as usize, end as usize, rights)?;
        }
        add(room.start + size, room.end() & !(GRAIN - 1), Rights::ReadWrite)?;
        for r in self.rooms {
            add(r as usize, r as usize + abi::ROOM, Rights::ReadWrite)?;
        }
        add(stack_2, stack_2 + pile_2, Rights::ReadWrite)?;
        if piles.is_some() {
            add(stack, top, Rights::ReadWrite)?;
            add(fast, fast_end, Rights::ReadWrite)?;
        } else {
            add(stack, fast_end, Rights::ReadWrite)?;
        }
        add(self.fonts.start as usize, (self.fonts.start + self.fonts.len) as usize, Rights::Read)?;
        map.sort_unstable_by_key(|r| r.start);
        let memory = Memory(map);
        let space = Space::new(&memory.0).map_err(|e| {
            log::error!("{name}: regioni, {e:?}");
            Trouble::Chip
        })?;

        critical_section::with(|cs| {
            SECOND.borrow(cs).set(None);
            SAID.borrow_ref_mut(cs).clear();
        });
        super::flush_fingers();
        let held = super::fingers_now().count > 0;
        let mut door = Door {
            memory: &memory,
            space: &space,
            blits: lane.blits(),
            front: Some(Front { stage, helper, sp: stack_2 + pile_2, card: quota.card, net: quota.net, id: name, held, frames: 0, camera: quota.camera, mic: quota.mic, eye: None, video: None }),
            screen: Task::current(),
            photo: None,
        };
        OPEN.store(true, Ordering::Release);
        if quota.card {
            files::open();
        }
        let ready = rt::now();
        let exit = user::run(&space, entry as usize, top, card, &mut door);
        let over = rt::now();
        OPEN.store(false, Ordering::Release);
        crate::sound::leave();
        // Il secondo filo finisce prima che la memoria torni libera. Se non era ancora partito non parte più.
        if critical_section::with(|cs| PART.borrow_ref_mut(cs).take()).is_some() {
            BUSY.store(false, Ordering::Release);
        }
        while BUSY.load(Ordering::Acquire) {
            user::kill();
            rt::park_until(rt::now() + 1_000);
        }
        if quota.card {
            files::close();
        }
        if quota.net {
            sockets::close_all();
        }
        if quota.camera {
            SNAPS.store(false, Ordering::Release);
            crate::camera::want(None);
        }
        let shown = door.front.as_ref().map_or(0, |f| f.frames);
        // Aspetta la copia in corso, se c'è.
        drop(door);
        let exit = exit.map_err(|e| {
            log::error!("{name}: non parte, {e:?}");
            Trouble::Chip
        })?;
        let exit = critical_section::with(|cs| SECOND.borrow(cs).take()).unwrap_or(exit);
        // Fin dove sono arrivate le due pile: partono azzerate, e dal fondo si cerca la prima parola scritta. Così ogni app
        // dice nel registro quanta pila le serve davvero, e chi è vicina al limite si vede prima che cada.
        let reach = |bottom: usize, pile: usize| {
            // SAFETY: memoria veloce delle app, mappata per il kernel; i due fili dell'app sono finiti qui sopra.
            let words = unsafe { core::slice::from_raw_parts(bottom as *const u32, pile / 4) };
            pile - words.iter().position(|&w| w != 0).unwrap_or(words.len()) * 4
        };
        let (main_used, second_used) = (reach(stack, pile), reach(stack_2, pile_2));
        #[cfg(feature = "samples")]
        samples_report(name, room.start as u32, size as u32);
        let end = match exit {
            Exit::Done(0) => End::Well,
            Exit::Killed => End::Closed,
            Exit::Done(n) => {
                warn!("{name}: finita con l'errore {n}");
                End::Badly
            }
            Exit::Fault(f) => {
                // Gli indirizzi si contano dall'inizio del programma: così si cercano nel file con `addr2line`.
                let from = |at: u32| at.wrapping_sub(room.start as u32);
                warn!("{name}: {} all'indirizzo {:#x}, istruzione {:#x}, chiamata da {:#x}", f.name(), f.value, from(f.pc), from(f.ra));
                // Sotto una delle due pile c'è memoria vietata: chi la tocca ha finito la pila.
                let at = f.value as usize;
                if (stack - GAP..stack).contains(&at) || (stack_2.saturating_sub(GAP)..stack_2).contains(&at) {
                    warn!("{name}: la pila è finita: va alzata `stack` ({} KB) o `stack.helper` ({} KB) nella scheda dell'app", pile / 1024, pile_2 / 1024);
                }
                say(f.name());
                End::Badly
            }
        };
        info!(
            "{name}: {end:?}; aperta in {} us, {shown} quadri in {} ms, chiusa in {} us; {} voci della PMP su {}; pila usata {} byte su {} e {} su {}",
            ready - begin,
            (over - ready) / 1000,
            rt::now() - over,
            space.used(),
            user::PMP_ROOM,
            main_used,
            pile,
            second_used,
            pile_2
        );
        if main_used > pile / 100 * 85 || second_used > pile_2 / 100 * 85 {
            warn!("{name}: una pila è quasi piena ({main_used} su {pile}, {second_used} su {pile_2}): meglio alzare `stack` o `stack.helper` nella scheda");
        }
        Ok(end)
    }

    /// Byte di PSRAM liberi per le app.
    #[cfg_attr(not(feature = "app-test"), allow(dead_code))]
    pub fn free(&self) -> usize {
        self.psram.free()
    }
}

/// I campioni dell'app appena chiusa: per gruppi di 16 byte di codice, contati dall'inizio del programma come per
/// `addr2line`, e per core; poi le coppie di istruzione e chiamante (`ra`), a gruppi di 64 byte, che dicono chi chiama le
/// funzioni di libreria come `memcpy`. Si stampano tutti i gruppi con almeno [`SEEN`] campioni: con una classifica corta
/// restavano fuori le funzioni lunghe, che non hanno un punto caldo. I nomi li trova `tools/campioni.py`.
#[cfg(feature = "samples")]
fn samples_report(name: &str, start: u32, size: u32) {
    const SEEN: usize = 5;
    let (ring, taken) = rt::samples::stop();
    // Due chiavi per campione: istruzione e core (bit 31 spento), istruzione e chiamante (bit 31 acceso; 15 bit l'uno:
    // programmi fino a 2 MB).
    let mut called = 0;
    for p in ring.chunks_exact_mut(2) {
        let (pc, ra) = ((p[0] & !1).wrapping_sub(start), p[1].wrapping_sub(start));
        called += (ra < size) as usize;
        let (k_pc, k_ra) = ((pc / 16) << 1 | (p[0] & 1), 1 << 31 | (pc / 64 & 0x7FFF) << 15 | (ra / 64) & 0x7FFF);
        p[0] = if pc < size { k_pc } else { u32::MAX };
        p[1] = if pc < size && ra < size { k_ra } else { u32::MAX };
    }
    ring.sort_unstable();
    info!("campioni {name}: {taken} presi, {} tenuti, {called} col chiamante nel programma", ring.len() / 2);
    for group in ring.chunk_by(|a, b| a == b).filter(|g| g.len() >= SEEN && g[0] != u32::MAX) {
        let (k, n) = (group[0], group.len());
        if k >> 31 == 0 {
            info!("campione {name} {:#x} core {} {n}", (k >> 1) * 16, k & 1);
        } else if n >= 4 * SEEN {
            info!("chiamata {name} {:#x} da {:#x} {n}", (k >> 15 & 0x7FFF) * 64, (k & 0x7FFF) * 64);
        } else {
            continue;
        }
        // Piano: il registro via USB, a righe tutte insieme, ne perde.
        rt::sleep(2_000);
    }
}

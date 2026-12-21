//! Il dito guidato dal programma, e lo schermo che si guarda dopo.

// Ogni prova ne usa una parte.
#![allow(dead_code)]

use rusty_sdk::{
    App,
    abi::{Finger, Input},
    files::{self, Buffer, Error, When},
    pc::{self, Reader},
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

pub static READER: OnceLock<Reader> = OnceLock::new();
pub static STAGE: OnceLock<Robot> = OnceLock::new();

/// Ciò che si divide tra l'app e chi la prova.
pub struct Stage {
    pub finger: Option<(i32, i32)>,
    pub frame: Vec<u16>,
    pub shown: Instant,
    pub frames: u32,
    /// La scheda è piena e l'app sta per partire.
    pub ready: bool,
    pub over: bool,
    /// Ciò che l'app ritrova quando parte.
    pub state: Vec<u8>,
    /// Il file per cui la si apre.
    pub document: String,
    /// I tipi di file che un'altra app sa aprire.
    pub opens: &'static [&'static str],
    /// Com'è andata l'app provata, se si riparte dopo una prova.
    pub tale: String,
    /// A chi ha passato la mano, e con quale stato.
    pub handed: Option<(String, Vec<u8>)>,
}

fn filming() -> Option<std::ffi::OsString> {
    std::env::var_os("FILM")
}

#[derive(Clone)]
pub struct Robot(pub Arc<Mutex<Stage>>);

impl pc::Board for Robot {
    fn show(&mut self, frame: &[u16]) -> bool {
        let mut s = self.0.lock().unwrap();
        s.frame.copy_from_slice(frame);
        (s.shown, s.frames) = (Instant::now(), s.frames + 1);
        !s.over
    }
    fn input(&mut self) -> Input {
        let mut i = Input::default();
        if let Some((x, y)) = self.0.lock().unwrap().finger {
            (i.count, i.fingers[0]) = (1, Finger { id: 0, x: x as u16, y: y as u16 });
        }
        i
    }
    fn reader(&mut self) -> Option<Reader> {
        READER.get().cloned()
    }
    fn start(&mut self) -> (String, Vec<u8>) {
        let s = self.0.lock().unwrap();
        (s.document.clone(), s.state.clone())
    }
    fn tale(&mut self) -> String {
        self.0.lock().unwrap().tale.clone()
    }
    fn opener(&mut self, path: &str) -> Option<String> {
        let opens = self.0.lock().unwrap().opens;
        opens.iter().any(|k| path.ends_with(k)).then(|| "Rusty-PDF".into())
    }
    fn hand(&mut self, path: &str, state: &[u8]) {
        self.0.lock().unwrap().handed = Some((path.into(), state.into()));
    }
}

impl Robot {
    pub fn finger(&self, at: Option<(i32, i32)>, ms: u64) {
        self.0.lock().unwrap().finger = at;
        thread::sleep(Duration::from_millis(ms));
    }

    /// Mette la scheda nel lettore e fa partire l'app; torna quando `main` dice che la scheda è pronta.
    pub fn start(reader: Reader, english: bool, main: fn(App)) -> (Self, thread::JoinHandle<u32>) {
        Self::resume(reader, english, main, b"", &[])
    }

    /// Come se l'app ripartisse, con questo stato, e un'altra aprisse i file `opens`.
    pub fn resume(reader: Reader, english: bool, main: fn(App), state: &[u8], opens: &'static [&'static str]) -> (Self, thread::JoinHandle<u32>) {
        Self::launch(reader, english, main, ("", state), opens)
    }

    /// Come se l'app ripartisse dopo averne provata un'altra, che è finita così.
    pub fn after(reader: Reader, main: fn(App), state: &[u8], tale: &str, opens: &'static [&'static str]) -> (Self, thread::JoinHandle<u32>) {
        let (r, app) = Self::launch_with(reader, false, main, ("", state), opens, tale);
        (r, app)
    }

    /// Come se l'app si aprisse per un file.
    pub fn open(reader: Reader, main: fn(App), document: &str) -> (Self, thread::JoinHandle<u32>) {
        Self::launch(reader, false, main, (document, b""), &[])
    }

    /// Come [`Robot::open`], per un file che parte da solo, come un film: non aspetta lo schermo fermo.
    pub fn open_live(reader: Reader, main: fn(App), document: &str) -> (Self, thread::JoinHandle<u32>) {
        Self::launch_full(reader, false, main, (document, b""), &[], "", false)
    }

    fn launch(reader: Reader, english: bool, main: fn(App), start: (&str, &[u8]), opens: &'static [&'static str]) -> (Self, thread::JoinHandle<u32>) {
        Self::launch_with(reader, english, main, start, opens, "")
    }

    /// Come [`Robot::start`], per un'app che non sta mai ferma (un titolo animato): non aspetta lo schermo fermo.
    pub fn start_live(reader: Reader, english: bool, main: fn(App)) -> (Self, thread::JoinHandle<u32>) {
        Self::launch_full(reader, english, main, ("", b""), &[], "", false)
    }

    fn launch_with(reader: Reader, english: bool, main: fn(App), start: (&str, &[u8]), opens: &'static [&'static str], tale: &str) -> (Self, thread::JoinHandle<u32>) {
        Self::launch_full(reader, english, main, start, opens, tale, true)
    }

    fn launch_full(reader: Reader, english: bool, main: fn(App), (document, state): (&str, &[u8]), opens: &'static [&'static str], tale: &str, settle: bool) -> (Self, thread::JoinHandle<u32>) {
        assert!(READER.set(reader).is_ok());
        let stage = Stage { finger: None, frame: vec![0; 1024 * 600], shown: Instant::now(), frames: 0, ready: false, over: false, state: state.into(), document: document.into(), opens, tale: tale.into(), handed: None };
        let robot = Self(Arc::new(Mutex::new(stage)));
        assert!(STAGE.set(robot.clone()).is_ok());
        let board = Box::new(robot.clone());
        let app = thread::spawn(move || pc::run(main, english as u8, board));
        robot.film();
        while !robot.0.lock().unwrap().ready {
            assert!(!app.is_finished(), "la preparazione non è riuscita");
            thread::sleep(Duration::from_millis(20));
        }
        thread::sleep(Duration::from_millis(300));
        if settle {
            robot.still();
        }
        (robot, app)
    }

    /// Con `FILM=cartella` gira un video di ciò che si vede, con un tondo dov'è il dito: trenta quadri al secondo, a `ffmpeg`.
    fn film(&self) {
        let Some(dir) = filming() else { return };
        let name = std::env::current_exe().unwrap().file_stem().unwrap().to_string_lossy().split('-').next().unwrap().to_owned();
        let mut tape = std::process::Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb565le", "-s", "1024x600", "-r", "30", "-i", "-", "-c:v", "libx264", "-crf", "16", "-pix_fmt", "yuv420p"])
            .arg(PathBuf::from(dir).join(name + ".mp4"))
            .stdin(std::process::Stdio::piped())
            .spawn()
            .expect("serve ffmpeg");
        let (robot, mut to) = (self.clone(), tape.stdin.take().unwrap());
        thread::spawn(move || {
            let mut next = Instant::now();
            let mut last = (0, 0, 0);
            loop {
                let (mut frame, finger, ready) = {
                    let s = robot.0.lock().unwrap();
                    (s.frame.clone(), s.finger, s.ready)
                };
                // Il tondo resta un attimo: un tocco dura due quadri.
                last = finger.map_or((last.0, last.1, last.2 - 1), |(x, y)| (x, y, 5));
                if last.2 > 0 {
                    for (dx, dy) in (-18..=18).flat_map(|dy| (-18..=18).map(move |dx| (dx, dy))).filter(|(x, y)| x * x + y * y <= 324) {
                        let (x, y) = (last.0 + dx, last.1 + dy);
                        if (0..1024).contains(&x) && (0..600).contains(&y) {
                            let p = &mut frame[(y * 1024 + x) as usize];
                            *p = if dx * dx + dy * dy > 225 { 0xFFFF } else { (*p >> 1 & 0x7BEF) + 0x7BEF };
                        }
                    }
                }
                let bytes: Vec<u8> = frame.iter().flat_map(|p| p.to_le_bytes()).collect();
                if ready && std::io::Write::write_all(&mut to, &bytes).is_err() {
                    return;
                }
                next += Duration::from_micros(33_333);
                thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        });
    }

    /// Aspetta che lo schermo stia fermo.
    pub fn still(&self) {
        let start = Instant::now();
        // Chi guarda un video ha bisogno di vedere che cosa è successo.
        let calm = if filming().is_some() { 750 } else { 400 };
        while self.0.lock().unwrap().shown.elapsed() < Duration::from_millis(calm) {
            assert!(start.elapsed() < Duration::from_secs(20), "lo schermo non si ferma mai");
            thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn tap(&self, x: i32, y: i32) {
        self.finger(Some((x, y)), 60);
        self.finger(None, 60);
        self.still();
    }

    pub fn hold(&self, x: i32, y: i32) {
        self.finger(Some((x, y)), 700);
        self.finger(None, 60);
        self.still();
    }

    /// Scrive sulla tastiera, che è alle lettere minuscole e occupa il fondo dello schermo.
    pub fn write(&self, text: &str) {
        use rusty_ui::keyboard::{Key, Keyboard, Page};
        let (mut k, mut page) = (Keyboard::new(240), Page::Letters);
        for c in text.chars() {
            let press = |k: &mut Keyboard, key: Key| {
                let r = k.find(key)?;
                let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
                self.finger(Some((x, y)), 40);
                self.finger(None, 40);
                k.touch(rusty_ui::input::Gesture::Down { x, y }, 0, &mut Default::default());
                k.touch(rusty_ui::input::Gesture::Up, 0, &mut Default::default());
                Some(())
            };
            for other in [page, Page::Letters, Page::Symbols, Page::Accents] {
                if other != page {
                    press(&mut k, Key::Go(other)).unwrap();
                    page = other;
                }
                if press(&mut k, Key::Char(c)).is_some() {
                    break;
                }
            }
        }
        if page != Page::Letters {
            let r = k.find(Key::Go(Page::Letters)).unwrap();
            self.finger(Some((r.x + r.w / 2, r.y + r.h / 2)), 40);
            self.finger(None, 40);
        }
        self.still();
    }

    /// Cancella un carattere alla volta.
    pub fn erase(&self, times: usize) {
        for _ in 0..times {
            self.finger(Some((930, 490)), 60);
            self.finger(None, 60);
        }
    }

    /// Trascina in su, e lascia andare in corsa.
    pub fn drag(&self, x: i32, from: i32, to: i32) {
        for n in 0..=20 {
            self.finger(Some((x, from + (to - from) * n / 20)), 10);
        }
        self.finger(None, 60);
        self.still();
    }

    /// Nessun quadro in due secondi e mezzo, anche se l'app guarda la scheda.
    pub fn assert_idle(&self, what: &str) {
        if filming().is_some() {
            return;
        }
        let frames = || self.0.lock().unwrap().frames;
        let before = frames();
        thread::sleep(Duration::from_millis(2500));
        assert_eq!(frames(), before, "{what}: lo schermo fermo non si ridisegna");
    }

    pub fn save(&self, name: &str) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/sim");
        std::fs::create_dir_all(&dir).unwrap();
        let rgb: Vec<u8> = self.0.lock().unwrap().frame.iter().flat_map(|p| [(p >> 11 << 3) as u8, (p >> 5 << 2) as u8, (p << 3) as u8]).collect();
        let file = std::fs::File::create(dir.join(format!("files-{name}.png"))).unwrap();
        let mut e = png::Encoder::new(file, 1024, 600);
        e.set_color(png::ColorType::Rgb);
        e.write_header().unwrap().write_image_data(&rgb).unwrap();
    }
}

/// La scheda è pronta: adesso parte l'app vera.
pub fn ready() {
    STAGE.get().unwrap().0.lock().unwrap().ready = true;
}

pub async fn put(path: &str, data: &[u8]) -> Result<(), Error> {
    let mut draft = files::create(path, data.len() as u64).await?;
    let mut room = Buffer::new(Buffer::MOST);
    for piece in data.chunks(room.len()) {
        room[..piece.len()].copy_from_slice(piece);
        room = draft.write(room, piece.len()).await?;
    }
    draft.save(path, Some(When((46 << 25) | (8 << 21) | (14 << 16) | (18 << 11) | (42 << 5)))).await
}

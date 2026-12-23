//! Le schermate di `rusty-ui` sul simulatore, con una rete Wi-Fi finta al posto della radio.
//!
//! Password che contengono "errata" vengono rifiutate, le altre accettate.

use crate::save_png;
use rusty_hal::{SCREEN_H, SCREEN_W, TouchPoint, TouchState};
use rusty_ui::{
    Align, BAND, BANDS, Bands, Buffers, Painter, Rect,
    font::{BODY, SMALL, TITLE},
    input::Pointer,
    keyboard::Key,
    home::{HomeScreen, SYSTEM, View},
    settings,
    strings::Lang,
    theme::{Color, DARK, LIGHT, Theme},
    widgets::{Slider, Toggle},
    wifi::{Action, Failure, Network, Status},
};
use rusty_time::DateTime;
use std::path::Path;
use std::time::Instant;

const SCAN_US: u64 = 1_500_000;
const CONNECT_US: u64 = 2_000_000;

const NEARBY: &[(&[u8], i8, bool)] = &[
    ("Casa Rossi".as_bytes(), -48, true),
    ("FASTWEB-7F3A21".as_bytes(), -61, true),
    ("Caffè della Città".as_bytes(), -64, false),
    ("Vodafone-Ospiti".as_bytes(), -66, true),
    ("Il Wi-Fi del vicino al quarto p.".as_bytes(), -70, true),
    (b"Stampante\xFF\xFE", -72, false),
    ("WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW".as_bytes(), -74, true),
    ("TIM-18840275".as_bytes(), -79, true),
    ("iPhone di Giulia 📱".as_bytes(), -81, true),
    ("DIRECT-A4-HP OfficeJet".as_bytes(), -84, true),
    ("Ufficio_5G".as_bytes(), -88, true),
];

/// Compone in `fb` le fasce chieste, come farà la scheda.
fn compose(fb: &mut [u16], bands: Bands, theme: &Theme, paint: impl Fn(&mut Painter)) {
    for b in bands.iter() {
        let band = &mut fb[b * BAND * SCREEN_W..][..BAND * SCREEN_W];
        paint(&mut Painter::new(band, SCREEN_W, (b * BAND) as i32, theme));
    }
}

pub struct SettingsDemo {
    screen: HomeScreen,
    /// La finestra ha un solo buffer.
    buffers: Buffers<1>,
    status: Status,
    /// Quando finisce ciò che la rete finta sta facendo, e come.
    until: Option<(u64, Status)>,
    /// Stato a cui tornare dopo una ricerca.
    before: Status,
}

impl SettingsDemo {
    pub fn new(lang: Lang) -> Self {
        let mut screen = HomeScreen::new(lang, 80);
        assert_eq!(screen.set_items(&SYSTEM), 0);
        screen.settings.wifi.set_networks(&nearby(None));
        screen.settings.set_info(settings::Info { version: "0.0.1", processor: "ESP32-P4", revision: (3, 2), mhz: 400, flash: 16, psram: 32 });
        Self { screen, buffers: Buffers::new(), status: Status::Idle, until: None, before: Status::Idle }
    }

    pub fn invalidate(&mut self) {
        self.screen.invalidate();
    }

    /// Un quadro. Restituisce quante fasce sono state ricomposte.
    pub fn frame(&mut self, touch: &TouchState, now: u64, fb: &mut [u16]) -> usize {
        self.step(touch, now);
        let bands = self.buffers.plan(self.screen.take_dirty(), 0);
        compose(fb, bands, &DARK, |p| self.screen.paint(p));
        bands.len()
    }

    /// La schermata e la rete finta, senza disegnare.
    fn step(&mut self, touch: &TouchState, now: u64) {
        if let Some(settings::Action::Wifi(action)) = self.screen.handle(touch, now) {
            match action {
                Action::Rescan => {
                    self.before = self.status;
                    self.status = Status::Scanning;
                    self.until = Some((now + SCAN_US, self.before));
                }
                Action::Connect { password, .. } => {
                    let wrong = password.windows(6).any(|w| w == b"errata");
                    let end = if wrong { Status::Failed { reason: Failure::WrongPassword } } else { Status::Connected { ip: [192, 168, 1, 42] } };
                    self.status = Status::Connecting;
                    self.until = Some((now + CONNECT_US, end));
                }
                Action::Disconnect | Action::Forget { .. } => {
                    self.status = Status::Idle;
                    self.until = None;
                }
                Action::Close => {}
            }
        }
        if let Some((at, end)) = self.until
            && now >= at
        {
            self.status = end;
            self.until = None;
        }
        self.screen.settings.wifi.set_status(self.status);
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros() as i64);
        self.screen.set_clock(Some(DateTime::central_europe(unix)));
    }
}

fn nearby(connected: Option<usize>) -> Vec<Network<'static>> {
    let net = |(i, &(name, signal, secured)): (usize, &(&'static [u8], i8, bool))| Network { name, signal, secured, connected: connected == Some(i) };
    NEARBY.iter().enumerate().map(net).collect()
}

/// I widget che servono alle prossime schermate, per guardarli prima che esistano.
pub struct Gallery {
    pointer: Pointer,
    buffers: Buffers<1>,
    dirty: Bands,
    brightness: Slider,
    contrast: Slider,
    night: Toggle,
    sound: Toggle,
}

impl Gallery {
    pub fn new() -> Self {
        Self {
            pointer: Pointer::new(),
            buffers: Buffers::new(),
            dirty: Bands::ALL,
            brightness: Slider::new(Rect::new(344, 120, 616, 64), 80, 100),
            contrast: Slider::new(Rect::new(344, 208, 616, 64), 0, 100),
            night: Toggle::new(Rect::new(344, 296, 616, 64), true),
            sound: Toggle::new(Rect::new(344, 384, 616, 64), false),
        }
    }

    pub fn invalidate(&mut self) {
        self.dirty = Bands::ALL;
    }

    pub fn frame(&mut self, touch: &TouchState, fb: &mut [u16], theme: &Theme) -> usize {
        for g in self.pointer.update(touch, false).into_iter().flatten() {
            self.brightness.touch(g, &mut self.dirty);
            self.contrast.touch(g, &mut self.dirty);
            self.night.touch(g, &mut self.dirty);
            self.sound.touch(g, &mut self.dirty);
        }
        let bands = self.buffers.plan(self.dirty.take(), 0);
        compose(fb, bands, theme, |p| self.paint(p));
        bands.len()
    }

    fn paint(&self, p: &mut Painter) {
        p.fill(Rect::new(0, 0, SCREEN_W as i32, SCREEN_H as i32), Color::Screen);
        p.label(&TITLE, Rect::new(32, 16, 600, 64), Align::Left, "Schermo".chars(), Color::Text, Color::Screen);
        p.round(Rect::new(24, 96, 976, 376), rusty_ui::R16, Color::Panel, Color::Screen);
        for (i, name) in ["Luminosità", "Contrasto", "Tema scuro", "Suono dei tasti"].iter().enumerate() {
            let r = Rect::new(56, 120 + 88 * i as i32, 280, 64);
            p.label(&BODY, r, Align::Left, name.chars(), Color::Text, Color::Panel);
        }
        self.brightness.paint(p, Color::Panel);
        self.contrast.paint(p, Color::Panel);
        self.night.paint(p, Color::Panel);
        self.sound.paint(p, Color::Panel);
        let note = "Niente di ciò che si vede qui è ancora collegato alla scheda: 20 € – “prova” • l’unità…";
        p.label(&SMALL, Rect::new(56, 496, 900, 64), Align::Left, note.chars(), Color::Dim, Color::Screen);
    }
}

/// Un dito guidato dal programma, per le immagini e le misure senza finestra.
struct Script {
    demo: SettingsDemo,
    now: u64,
    fb: Vec<u16>,
}

impl Script {
    fn step(&mut self, at: Option<(i32, i32)>) {
        let mut t = TouchState::default();
        if let Some((x, y)) = at {
            t.points[0] = TouchPoint { id: 0, x: x as u16, y: y as u16 };
            t.count = 1;
        }
        self.now += 16_667;
        self.demo.frame(&t, self.now, &mut self.fb);
    }

    fn tap(&mut self, x: i32, y: i32) {
        self.step(Some((x, y)));
        self.step(None);
    }

    /// Va dritto a una pagina delle impostazioni.
    fn page(&mut self, page: settings::Page) {
        if self.demo.screen.view() == View::Space {
            self.tap(788, 300);
            self.settle();
        }
        self.demo.screen.settings.open(page, &TouchState::default());
        self.step(None);
    }

    fn settle(&mut self) {
        while self.demo.screen.animating() {
            self.step(None);
        }
    }

    /// Un giro della schermata iniziale, un'immagine grezza per quadro: `film.rgb`, 1024 × 600, 60 al secondo.
    fn film(&mut self, out: &Path) -> Result<(), String> {
        let mut film = Vec::new();
        let mut shoot = |s: &mut Self, at: Option<(i32, i32)>| {
            s.step(at);
            for px in &s.fb {
                let (r, g, b) = (px >> 11, px >> 5 & 63, px & 31);
                film.extend([(r << 3 | r >> 2) as u8, (g << 2 | g >> 4) as u8, (b << 3 | b >> 2) as u8]);
            }
        };
        let wait = |n: usize| std::iter::repeat_n(None, n);
        let swipe = |x: i32, from: i32, to: i32, n: i32| (0..=n).map(move |i| Some((x, from + (to - from) * i / n)));
        let tap = |x: i32, y: i32| [Some((x, y)); 4].into_iter();
        let mut script: Vec<Option<(i32, i32)>> = wait(40).collect();
        for _ in 0..4 {
            script.extend(swipe(200, 430, 290, 12).chain(wait(55)));
        }
        script.extend(swipe(830, 430, 300, 12).chain(wait(50)));
        script.extend(swipe(200, 100, 560, 7).chain(wait(80)));
        script.extend(tap(788, 300).chain(wait(60)).chain(tap(48, 48)).chain(wait(60)));
        for at in script {
            shoot(self, at);
        }
        let path = out.join("film.rgb");
        std::fs::write(&path, film).map_err(|e| format!("{}: {e}", path.display()))?;
        self.settle();
        Ok(())
    }

    fn hold(&mut self, x: i32, y: i32) {
        self.step(Some((x, y)));
        self.now += 600_000;
        self.step(Some((x, y)));
        self.step(None);
    }

    fn key(&self, key: Key) -> (i32, i32) {
        let r = self.demo.screen.settings.wifi.keyboard().find(key).expect("tasto assente dalla pagina");
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    fn press(&mut self, key: Key) {
        let (x, y) = self.key(key);
        self.tap(x, y);
    }

    fn wait(&mut self, us: u64) {
        self.now += us;
        self.step(None);
    }

    fn save(&self, dir: &Path, name: &str) -> Result<(), String> {
        let path = dir.join(format!("ui-{name}.png"));
        save_png(&path, &self.fb, SCREEN_W, SCREEN_H).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("scritto {}", path.display());
        Ok(())
    }
}

/// La pagina della memoria, con una scheda inventata che ha un volume di ogni tipo.
fn storage_pages(s: &mut Script, out: &Path) -> Result<(), String> {
    use rusty_fs::Format;
    use rusty_ui::storage::{Card, Health, Label, State, Volume};
    let volume = |name: &str, format, gb: u64, health| Some(Volume { name: Label::new(name.chars()), format, size: gb << 30, health });
    let one = Card { size: 59 << 30, volumes: [volume("RUSTY", Format::ExFat, 59, Health::Good { free: Some(38_200 << 20) }), None, None, None], more: 0, home: false };
    let many = [
        volume("FOTO ESTATE", Format::ExFat, 32, Health::Good { free: Some(4_900 << 20) }),
        volume("BOOT", Format::Fat32, 1, Health::Good { free: Some(812 << 20) }),
        volume("", Format::Ntfs, 20, Health::Unreadable),
        volume("", Format::ExFat, 6, Health::Broken),
    ];
    s.page(settings::Page::Storage);
    for (name, state) in [
        ("storage-missing", State::Missing),
        ("storage", State::In(one)),
        ("storage-home", State::In(Card { home: true, ..one })),
        ("storage-many", State::In(Card { volumes: many, ..one })),
        ("storage-out", State::Out),
    ] {
        s.demo.screen.settings.set_storage(state);
        s.step(None);
        s.save(out, name)?;
    }
    s.demo.screen.settings.set_storage(State::In(one));
    s.tap(664, 144);
    s.save(out, "storage-erase")?;
    s.tap(268, 380);
    Ok(())
}

/// Una riga dell'elenco, contando dall'alto.
const fn row(i: i32) -> (i32, i32) {
    (600, 88 + 72 * i + 36)
}

/// Percorre la schermata da sola, salva un'immagine per ogni momento e misura il disegno.
pub fn run_headless(out: &Path) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut s = Script { demo: SettingsDemo::new(Lang::It), now: 0, fb: vec![0; SCREEN_W * SCREEN_H] };
    s.step(None);
    s.settle();
    s.save(out, "home")?;
    s.film(out)?;
    s.hold(236, 300);
    s.save(out, "home-folder")?;
    s.tap(48, 48);
    s.tap(236, 300);
    s.settle();
    s.save(out, "menu")?;
    s.tap(48, 48);
    s.settle();
    for name in ["bluetooth", "screen", "language", "system"] {
        s.tap(833, 457);
        s.settle();
        s.save(out, name)?;
        if name == "system" {
            s.tap(760, 544);
            s.save(out, "system-restart")?;
        }
        s.tap(48, 48);
        s.settle();
        s.save(out, &format!("home-{name}"))?;
    }
    s.page(settings::Page::Wifi);
    s.save(out, "list")?;
    s.step(Some(row(3)));
    s.save(out, "row-pressed")?;
    s.step(None);
    s.save(out, "password-empty")?;
    for c in "Il0O1l".chars() {
        if c.is_uppercase() {
            s.press(Key::Shift);
        }
        s.press(Key::Char(c.to_ascii_lowercase()));
    }
    s.save(out, "password-hidden")?;
    s.press(Key::Go(rusty_ui::keyboard::Page::Symbols));
    for c in "!@#_errata"[..4].chars() {
        s.press(Key::Char(c));
    }
    s.save(out, "symbols")?;
    s.tap(960, 128);
    s.press(Key::Go(rusty_ui::keyboard::Page::Letters));
    let g = s.key(Key::Char('g'));
    s.step(Some(g));
    s.save(out, "keyboard")?;
    s.step(None);
    s.press(Key::Go(rusty_ui::keyboard::Page::Accents));
    s.press(Key::Shift);
    s.save(out, "accents")?;
    s.press(Key::Go(rusty_ui::keyboard::Page::Letters));
    for c in "errata".chars() {
        s.press(Key::Char(c));
    }
    s.press(Key::Enter);
    s.save(out, "connecting")?;
    s.wait(CONNECT_US);
    s.save(out, "wrong-password")?;
    s.press(Key::Backspace);
    s.press(Key::Char('o'));
    s.press(Key::Enter);
    s.wait(CONNECT_US);
    s.save(out, "connected")?;
    s.tap(200, 544);
    s.save(out, "scanning")?;
    s.wait(SCAN_US);
    // La rete aperta: il tocco basta.
    s.tap(row(2).0, row(2).1);
    s.save(out, "connecting-open")?;
    s.wait(CONNECT_US);
    for y in (100..500).rev().step_by(40) {
        s.step(Some((600, y)));
    }
    s.step(None);
    s.save(out, "scrolled")?;
    // Il cursore tenuto in fondo, poi la lingua.
    s.page(settings::Page::Camera);
    s.save(out, "camera-starting")?;
    s.demo.screen.settings.set_camera(rusty_ui::camera::State::Live { exposure: 400, gain: 23, light: 3560 });
    s.step(Some((900, 152)));
    s.save(out, "camera")?;
    s.step(None);
    // Il suono: prima la cassa, poi le cuffie col microfono che sente.
    s.page(settings::Page::Sound);
    s.demo.screen.settings.set_sound(rusty_ui::sound::State { level: 900, ..rusty_ui::sound::State::START });
    s.step(None);
    s.save(out, "sound")?;
    let mut name = [0; 24];
    name[..7].copy_from_slice(b"EarPods");
    let phones = rusty_ui::sound::Phones { name, name_len: 7, output: true, volume: Some(87), mic: true, gain: Some((91, 290)) };
    s.demo.screen.settings.set_sound(rusty_ui::sound::State { phones: Some(phones), level: 12000, ..rusty_ui::sound::State::START });
    s.step(None);
    s.save(out, "sound-phones")?;
    storage_pages(&mut s, out)?;
    s.page(settings::Page::Screen);
    for x in (340..800).rev().step_by(20) {
        s.step(Some((x, 144)));
    }
    s.save(out, "screen-dim")?;
    s.step(None);
    s.page(settings::Page::Language);
    s.tap(500, 256);
    s.page(settings::Page::System);
    s.save(out, "system-english")?;
    s.page(settings::Page::Wifi);
    s.save(out, "english")?;

    let mut gallery = Gallery::new();
    for (theme, name) in [(&DARK, "widgets"), (&LIGHT, "widgets-light")] {
        gallery.invalidate();
        gallery.frame(&TouchState::default(), &mut s.fb, theme);
        s.save(out, name)?;
    }
    compose(&mut s.fb, Bands::ALL, &LIGHT, |p| s.demo.screen.paint(p));
    s.save(out, "light")?;
    measure();
    Ok(())
}

fn measure() {
    const TURNS: u32 = 500;
    let mut s = Script { demo: SettingsDemo::new(Lang::It), now: 0, fb: vec![0; SCREEN_W * SCREEN_H] };
    let full = |s: &mut Script, what: &str| {
        let t = Instant::now();
        for _ in 0..TURNS {
            compose(&mut s.fb, Bands::ALL, &DARK, |p| s.demo.screen.paint(p));
        }
        println!("{what:<32} {BANDS:>2} fasce  {:>6.1} us", t.elapsed().as_secs_f64() * 1e6 / TURNS as f64);
    };
    s.step(None);
    s.settle();
    full(&mut s, "tutto lo schermo, orbite");
    s.tap(833, 457);
    s.settle();
    s.page(settings::Page::System);
    full(&mut s, "tutto lo schermo, sistema");
    s.page(settings::Page::Wifi);
    full(&mut s, "tutto lo schermo, elenco");
    s.tap(row(0).0, row(0).1);
    full(&mut s, "tutto lo schermo, tastiera");

    // Un tasto: il quadro in cui si accende e quello in cui scrive la lettera.
    let (x, y) = s.key(Key::Char('g'));
    let mut finger = TouchState::default();
    finger.points[0] = TouchPoint { id: 0, x: x as u16, y: y as u16 };
    finger.count = 1;
    let (mut time, mut bands) = ([0.0; 2], [0; 2]);
    for _ in 0..TURNS {
        for (i, touch) in [finger, TouchState::default()].iter().enumerate() {
            s.now += 16_667;
            let t = Instant::now();
            bands[i] = s.demo.frame(touch, s.now, &mut s.fb);
            time[i] += t.elapsed().as_secs_f64() * 1e6 / TURNS as f64;
        }
        s.press(Key::Backspace);
    }
    println!("{:<32} {:>2} fasce  {:>6.1} us", "tasto premuto", bands[0], time[0]);
    println!("{:<32} {:>2} fasce  {:>6.1} us", "tasto lasciato, lettera scritta", bands[1], time[1]);
    let t = Instant::now();
    for _ in 0..TURNS {
        s.now += 16_667;
        assert_eq!(s.demo.frame(&TouchState::default(), s.now, &mut s.fb), 0);
    }
    println!("{:<32}  0 fasce  {:>6.2} us", "schermata ferma", t.elapsed().as_secs_f64() * 1e6 / TURNS as f64);
}

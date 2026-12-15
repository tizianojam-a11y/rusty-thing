//! La schermata Wi-Fi usata come farà la scheda: tocchi, fasce, tre buffer video.

use rusty_hal::{SCREEN_H, SCREEN_W, TouchPoint, TouchState};
use rusty_ui::{
    BAND, Bands, Buffers, Painter,
    keyboard::{Key, Page},
    strings::Lang,
    theme::DARK,
    wifi::{Action, Failure, MAX_NETWORKS, Network, Status, WifiScreen},
};

const FRAME_US: u64 = 16_667;

fn finger(id: u8, x: i32, y: i32) -> TouchState {
    let mut t = TouchState::default();
    t.points[0] = TouchPoint { id, x: x as u16, y: y as u16 };
    t.count = 1;
    t
}

fn net(name: &[u8], signal: i8, secured: bool) -> Network<'_> {
    Network { name, signal, secured, connected: false }
}

/// Dieci reti, già nell'ordine in cui si vedono: più di quante ne entrano nello schermo.
fn ten() -> Vec<Network<'static>> {
    const NAMES: [&[u8]; 10] =
        [b"alfa", b"bravo", b"charlie", b"delta", b"echo", b"foxtrot", b"golf", b"hotel", b"\xFF\xC3india\x00", b"WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW"];
    NAMES.iter().enumerate().map(|(i, n)| net(n, -40 - 5 * i as i8, i % 3 != 2)).collect()
}

fn full(s: &WifiScreen) -> Vec<u16> {
    let mut px = vec![0xDEAD; SCREEN_W * SCREEN_H];
    s.paint(&mut Painter::new(&mut px, SCREEN_W, 0, &DARK));
    px
}

fn compose(s: &WifiScreen, fb: &mut [u16], bands: impl Iterator<Item = usize>) {
    for b in bands {
        let band = &mut fb[b * BAND * SCREEN_W..][..BAND * SCREEN_W];
        s.paint(&mut Painter::new(band, SCREEN_W, (b * BAND) as i32, &DARK));
    }
}

/// Una schermata con il suo orologio. Restituisce le azioni come testo, password comprese.
struct Rig {
    s: WifiScreen,
    now: u64,
}

impl Rig {
    fn new() -> Self {
        let mut s = WifiScreen::new(Lang::It);
        s.set_networks(&ten());
        Self { s, now: 0 }
    }

    fn step(&mut self, t: TouchState) -> Option<String> {
        self.now += FRAME_US;
        self.s.handle(&t, self.now).map(|a| match a {
            Action::Connect { name, password } => {
                format!("connect {} {}", String::from_utf8_lossy(name), String::from_utf8_lossy(password))
            }
            Action::Forget { name } => format!("forget {}", String::from_utf8_lossy(name)),
            other => format!("{other:?}"),
        })
    }

    fn tap(&mut self, x: i32, y: i32) -> Option<String> {
        self.step(finger(0, x, y)).or(self.step(TouchState::default()))
    }

    fn key(&mut self, key: Key) -> Option<String> {
        let r = self.s.keyboard().find(key).unwrap_or_else(|| panic!("{key:?} non è nella pagina"));
        self.tap(r.x + r.w / 2, r.y + r.h / 2)
    }

    /// Scrive un carattere come farebbe una persona: cerca la pagina, se serve preme maiuscole.
    fn write(&mut self, c: char) {
        for page in [Page::Letters, Page::Symbols] {
            if self.s.keyboard().find(Key::Go(page)).is_some() {
                self.key(Key::Go(page));
            }
            if self.s.keyboard().find(Key::Char(c)).is_some() {
                self.key(Key::Char(c));
                return;
            }
            if c.is_ascii_uppercase() && self.s.keyboard().find(Key::Char(c.to_ascii_lowercase())).is_some() {
                self.key(Key::Shift);
                self.key(Key::Char(c.to_ascii_lowercase()));
                return;
            }
        }
        panic!("{c:?} non si può scrivere");
    }
}

const fn row(i: i32) -> (i32, i32) {
    (600, 88 + 72 * i + 36)
}

#[test]
fn every_printable_ascii_character_can_be_typed() {
    let all: Vec<char> = (' '..='~').collect();
    for part in all.chunks(50) {
        let mut r = Rig::new();
        r.tap(row(0).0, row(0).1);
        part.iter().for_each(|&c| r.write(c));
        let want: String = part.iter().collect();
        assert_eq!(r.key(Key::Enter), Some(format!("connect alfa {want}")));
    }
}

#[test]
fn fast_typing_with_two_thumbs_loses_nothing() {
    let mut r = Rig::new();
    r.tap(row(0).0, row(0).1);
    // Ogni dito si appoggia prima che il precedente si stacchi.
    let mut held: Option<TouchPoint> = None;
    for (i, c) in "password".chars().enumerate() {
        let k = r.s.keyboard().find(Key::Char(c)).unwrap();
        let mut both = finger(i as u8 % 2, k.x + 40, k.y + 40);
        if let Some(old) = held {
            both.points[1] = old;
            both.count = 2;
        }
        let alone = TouchState { count: 1, ..both };
        assert_eq!((r.step(both), r.step(alone)), (None, None));
        held = Some(both.points[0]);
    }
    r.step(TouchState::default());
    assert_eq!(r.key(Key::Enter).as_deref(), Some("connect alfa password"));
}

#[test]
fn a_drag_scrolls_and_a_tap_chooses() {
    let mut r = Rig::new();
    let before = full(&r.s);
    for y in [500, 480, 460, 440] {
        assert_eq!(r.step(finger(0, 600, y)), None);
    }
    assert_eq!(r.step(TouchState::default()), None);
    assert!(r.s.animating(), "un lancio continua da solo");
    let mut frames = 0;
    while r.s.animating() {
        r.step(TouchState::default());
        frames += 1;
        assert!(frames < 300, "l'inerzia non finisce");
    }
    assert!(before != full(&r.s));
    r.s.take_dirty();
    r.step(TouchState::default());
    assert!(r.s.take_dirty().is_empty(), "ferma, ma ridisegna");
    for y in (200..500).rev().step_by(20) {
        r.step(finger(0, 600, y));
    }
    r.step(TouchState::default());
    assert!(!r.s.animating(), "contro il fondo l'elenco si ferma");
    // In fondo all'elenco la penultima riga è "WWW...", che chiede la password.
    assert!(r.tap(600, 500).is_none());
    assert!(r.s.keyboard().find(Key::Char('q')).is_some());
    // Un tremolio sotto la soglia resta un tocco.
    let mut r = Rig::new();
    let (x, y) = row(2);
    r.step(finger(0, x, y));
    r.step(finger(0, x + 4, y - 9));
    assert_eq!(r.step(TouchState::default()).as_deref(), Some("connect charlie "));
}

#[test]
fn wrong_password_can_be_corrected_then_it_connects() {
    let mut r = Rig::new();
    r.tap(row(1).0, row(1).1);
    "passwore".chars().for_each(|c| r.write(c));
    assert_eq!(r.key(Key::Enter).as_deref(), Some("connect bravo passwore"));
    // Mentre si collega i tasti non scrivono e non si chiede due volte.
    assert_eq!(r.key(Key::Enter), None);
    r.key(Key::Char('x'));
    r.s.set_status(Status::Connecting);
    r.s.set_status(Status::Failed { reason: Failure::WrongPassword });
    r.key(Key::Backspace);
    r.key(Key::Char('d'));
    assert_eq!(r.key(Key::Enter).as_deref(), Some("connect bravo password"));
    r.s.set_status(Status::Connecting);
    r.s.set_status(Status::Connected { ip: [10, 0, 0, 7] });
    // Di nuovo l'elenco, con la rete in cima e il suo pulsante "Dimentica".
    assert_eq!(r.tap(200, 340).as_deref(), Some("forget bravo"));
    assert_eq!(r.tap(row(0).0, row(0).1), None, "la rete in uso non si ricollega");
    assert_eq!(r.tap(200, 270).as_deref(), Some("Disconnect"));
    assert_eq!(r.tap(200, 540).as_deref(), Some("Rescan"));
    r.s.set_status(Status::Scanning);
    assert_eq!(r.tap(200, 540), None);
}

#[test]
fn leaving_during_a_connection_gives_it_up() {
    let mut r = Rig::new();
    r.tap(row(0).0, row(0).1);
    assert_eq!(r.tap(48, 48), None);
    r.tap(row(0).0, row(0).1);
    "12345678".chars().for_each(|c| r.write(c));
    r.key(Key::Enter);
    assert_eq!(r.tap(48, 48).as_deref(), Some("Disconnect"));
}

/// Cerca la password in tutta la memoria della schermata.
fn remembers(s: &WifiScreen, secret: &[u8]) -> bool {
    // SAFETY: `s` è valido per la sua dimensione e nessuno lo modifica; i byte di riempimento, di
    // valore qualsiasi, al massimo rendono più severa la prova.
    let bytes = unsafe { core::slice::from_raw_parts((s as *const WifiScreen).cast::<u8>(), size_of::<WifiScreen>()) };
    bytes.windows(secret.len()).any(|w| w == secret)
}

#[test]
fn the_password_is_erased_when_it_is_no_longer_needed() {
    let typed = || {
        let mut r = Rig::new();
        r.tap(row(0).0, row(0).1);
        "segretissima".chars().for_each(|c| r.write(c));
        assert!(remembers(&r.s, b"segretissima"));
        r
    };
    let mut r = typed();
    r.tap(48, 48);
    assert!(!remembers(&r.s, b"egr"), "dopo Indietro");
    let mut r = typed();
    r.key(Key::Enter);
    r.s.set_status(Status::Connected { ip: [1, 2, 3, 4] });
    assert!(!remembers(&r.s, b"egr"), "dopo la connessione");
    let mut r = typed();
    for _ in 0..12 {
        r.key(Key::Backspace);
    }
    assert!(!remembers(&r.s, b"egr"), "cancellata a mano");
    let secret = Action::Connect { name: b"rete", password: b"segretissima" };
    assert_eq!(format!("{secret:?}"), "Connect { .. }");
}

#[test]
fn networks_are_merged_sorted_and_limited() {
    let mut r = Rig::new();
    let names: Vec<String> = (0..60).map(|i| format!("rete {i:02}")).collect();
    let mut nets: Vec<_> = names.iter().enumerate().map(|(i, n)| net(n.as_bytes(), -90 + i as i8 % 30, false)).collect();
    nets.push(net(b"", -10, false));
    nets.push(net(b"casa", -80, false));
    nets.push(net(b"casa", -50, false));
    nets.push(Network { connected: true, ..net(b"debole ma in uso", -95, false) });
    r.s.set_networks(&nets);
    assert!(nets.len() > MAX_NETWORKS);
    // In cima quella in uso (non si ricollega), poi la più forte: "casa", una volta sola.
    assert_eq!(r.tap(row(0).0, row(0).1), None);
    assert_eq!(r.tap(row(1).0, row(1).1).as_deref(), Some("connect casa "));
    r.s.take_dirty();
    r.s.set_networks(&nets);
    assert!(r.s.take_dirty().is_empty(), "stesse reti, niente da ridisegnare");
    let long = [0xE2u8; 300];
    r.s.set_networks(&[net(&long, i8::MIN, true), net(&long, i8::MAX, true)]);
    full(&r.s);
    r.s.set_networks(&[]);
    full(&r.s);
}

/// Generatore minimo (xorshift): le prove devono ripetersi uguali.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % n
    }
}

/// Un utente a caso: tocchi, trascinamenti, scritture, cambi di stato, reti e lingua.
struct Monkey {
    rng: Rng,
    at: Option<(i32, i32)>,
    speed: i32,
    /// Quadri in cui non tocca nulla: l'inerzia deve poter finire.
    rest: u32,
}

impl Monkey {
    fn act(&mut self, r: &mut Rig) {
        let rng = &mut self.rng;
        match rng.below(60) {
            0 => r.s.set_status(Status::Idle),
            1 => r.s.set_status(Status::Scanning),
            2 => r.s.set_status(Status::Connecting),
            3 | 4 => r.s.set_status(Status::Connected { ip: [192, 168, 1, rng.below(256) as u8] }),
            5 => r.s.set_status(Status::Failed { reason: [Failure::WrongPassword, Failure::NoAnswer][rng.below(2) as usize] }),
            6 => {
                let mut nets = ten();
                nets.truncate(rng.below(11) as usize);
                for n in &mut nets {
                    n.signal = -(rng.below(60) as i8) - 40;
                    n.connected = rng.below(8) == 0;
                }
                r.s.set_networks(&nets);
            }
            7 if rng.below(8) == 0 => r.s.set_lang([Lang::It, Lang::En][rng.below(2) as usize]),
            _ => {}
        }
        self.at = match self.at {
            Some(_) if rng.below(if self.speed == 0 { 4 } else { 12 }) == 0 => {
                self.rest = if rng.below(4) == 0 { 40 } else { 1 };
                None
            }
            Some((x, y)) => Some(((x + rng.below(9) as i32 - 4).clamp(0, 1023), (y + self.speed).clamp(0, 599))),
            None if self.rest > 0 => {
                self.rest -= 1;
                None
            }
            None => {
                self.speed = if rng.below(3) == 0 { (rng.below(80) as i32 - 40) / (1 << rng.below(5)) } else { 0 };
                // Punti utili più spesso degli altri: pulsanti, Connetti, indietro, occhio, cancella.
                let spots = [(48, 48), (960, 128), (900, 556), (200, 272), (200, 344), (200, 544), (936, 484), (88, 484), (600, 124)];
                Some(match rng.below(3) {
                    0 => spots[rng.below(spots.len() as u64) as usize],
                    _ => (rng.below(1024) as i32, rng.below(600) as i32),
                })
            }
        };
        r.step(self.at.map_or(TouchState::default(), |(x, y)| finger(0, x, y)));
    }
}

#[test]
fn dirty_bands_never_miss_a_pixel_with_three_buffers() {
    let (mut steps, mut painted, mut quiet) = (0, 0, 0);
    for seed in 1..=6 {
        let mut r = Rig::new();
        let mut monkey = Monkey { rng: Rng((seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)), at: None, speed: 0, rest: 0 };
        let mut fbs = vec![vec![0xBEEF; SCREEN_W * SCREEN_H]; 3];
        let mut buffers = Buffers::<3>::new();
        let (mut back, mut front) = (0, 0);
        for step in 0..1200 {
            monkey.act(&mut r);
            let bands = buffers.plan(r.s.take_dirty(), back);
            if bands.is_empty() {
                quiet += 1;
            } else {
                // Anche l'ordine è a caso, come con due core: prima le dispari.
                compose(&r.s, &mut fbs[back], bands.iter().filter(|b| b % 2 == 1));
                compose(&r.s, &mut fbs[back], bands.iter().filter(|b| b % 2 == 0));
                (front, back) = (back, (back + 1) % 3);
            }
            painted += bands.len();
            steps += 1;
            let want = full(&r.s);
            if let Some(i) = (0..want.len()).find(|&i| want[i] != fbs[front][i]) {
                panic!("seme {seed}, passo {step}: pixel ({}, {}) vecchio", i % SCREEN_W, i / SCREEN_W);
            }
        }
    }
    println!("{steps} passi, {quiet} senza disegno, in media {} fasce", painted / steps);
    assert!(quiet > steps / 4 && painted / steps < 40);
}

#[test]
fn any_touch_at_any_time_is_harmless() {
    let mut rng = Rng(42);
    let mut r = Rig::new();
    let mut px = vec![0; SCREEN_W * BAND];
    for i in 0..200_000 {
        let mut t = TouchState { count: rng.below(8) as u8, ..TouchState::default() };
        for p in &mut t.points {
            let edge = [0, 1023, 1024, u16::MAX][rng.below(4) as usize];
            let (x, y) = (rng.below(1024) as u16, rng.below(600) as u16);
            let odd = rng.below(9);
            *p = TouchPoint { id: rng.below(4) as u8, x: if odd == 0 { edge } else { x }, y: if odd == 1 { edge } else { y } };
        }
        // Il tempo può anche fermarsi, saltare o tornare indietro.
        let now = [r.now, r.now + rng.below(900_000), u64::MAX / 2, 0][if i % 50 == 0 { rng.below(4) as usize } else { 1 }];
        r.now = now.min(u64::MAX / 4);
        r.s.handle(&t, now);
        if i % 997 == 0 {
            r.s.set_status([Status::Idle, Status::Connected { ip: [255; 4] }, Status::Connecting][rng.below(3) as usize]);
        }
        if i % 20 == 0 {
            let b = rng.below(75) as usize;
            r.s.paint(&mut Painter::new(&mut px, SCREEN_W, (b * BAND) as i32, &DARK));
        }
    }
}

#[test]
fn a_whole_screen_equals_its_bands() {
    let mut r = Rig::new();
    let check = |r: &Rig, what: &str| {
        let mut fb = vec![0; SCREEN_W * SCREEN_H];
        compose(&r.s, &mut fb, Bands::ALL.iter());
        assert!(fb == full(&r.s), "{what}");
    };
    check(&r, "elenco");
    r.tap(row(0).0, row(0).1);
    "Il0 pass".chars().for_each(|c| r.write(c));
    check(&r, "tastiera");
    for c in "0123456789012345678901234567890123456789012345678901234567890123".chars() {
        r.write(c);
    }
    r.tap(960, 128);
    check(&r, "password più lunga del campo");
    r.key(Key::Enter);
    r.s.set_status(Status::Connected { ip: [192, 168, 100, 200] });
    check(&r, "connesso");
}

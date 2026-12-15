//! La pagina delle impostazioni usata come farà la scheda.

use rusty_hal::{SCREEN_H, SCREEN_W, TouchPoint, TouchState};
use rusty_ui::{
    BAND, Buffers, Painter,
    bluetooth::{Device, Link},
    settings::{Action, MIN_BRIGHTNESS, SettingsScreen},
    strings::{Lang, Text},
    theme::DARK,
    wifi::{self, Network, Status},
};

fn finger(x: i32, y: i32) -> TouchState {
    let mut t = TouchState::default();
    t.points[0] = TouchPoint { id: 0, x: x as u16, y: y as u16 };
    t.count = 1;
    t
}

const NOBODY: TouchState = TouchState { points: [TouchPoint { id: 0, x: 0, y: 0 }; rusty_hal::MAX_TOUCHES], count: 0 };
const OPEN_WIFI: (i32, i32) = (200, 144);
const BACK: (i32, i32) = (48, 48);
const OPEN_BLUETOOTH: (i32, i32) = (200, 256);
const LIGHT_Y: i32 = 368;
const ITALIAN: (i32, i32) = (460, 480);
const ENGLISH: (i32, i32) = (676, 480);

struct Rig {
    s: SettingsScreen,
    now: u64,
}

impl Rig {
    fn new() -> Self {
        let mut s = SettingsScreen::new(Lang::It, 80);
        let net = |name, signal| Network { name, signal, secured: true, connected: false };
        s.wifi.set_networks(&[net(b"Casa", -40), net(b"Bar", -70)]);
        Self { s, now: 0 }
    }

    fn step(&mut self, t: TouchState) -> Option<String> {
        self.now += 16_667;
        self.s.handle(&t, self.now).map(|a| format!("{a:?}"))
    }

    fn tap(&mut self, (x, y): (i32, i32)) -> Option<String> {
        self.step(finger(x, y)).or(self.step(NOBODY))
    }

    fn pixels(&self) -> Vec<u16> {
        let mut px = vec![0xDEAD; SCREEN_W * SCREEN_H];
        self.s.paint(&mut Painter::new(&mut px, SCREEN_W, 0, &DARK));
        px
    }
}

#[test]
fn the_light_never_goes_out_and_reaches_full() {
    let mut r = Rig::new();
    let mut seen = vec![r.s.brightness()];
    for x in (0..1024).chain((0..1024).rev()) {
        // Il dito può anche uscire dalla riga: la presa resta.
        let at = if seen.len() == 1 { finger(600, LIGHT_Y) } else { finger(x, LIGHT_Y + x / 8) };
        if let Some(a) = r.s.handle(&at, r.now) {
            let Action::Brightness(b) = a else { panic!("{a:?}") };
            seen.push(b);
        }
        assert_eq!(*seen.last().unwrap(), r.s.brightness());
    }
    assert_eq!((seen.iter().min(), seen.iter().max()), (Some(&MIN_BRIGHTNESS), Some(&100)));
    assert!((MIN_BRIGHTNESS..=100).all(|b| seen.contains(&b)), "ogni valore si può scegliere");
    // Valori salvati fuori scala, per esempio da una versione futura.
    for (saved, shown) in [(0, MIN_BRIGHTNESS), (37, 37), (100, 100), (255, 100)] {
        r.s.set(Lang::It, saved);
        assert_eq!(r.s.brightness(), shown);
    }
}

#[test]
fn a_language_is_reported_once_and_changes_every_screen() {
    let mut r = Rig::new();
    let (home, _) = (r.pixels(), r.tap(OPEN_WIFI));
    let wifi = r.pixels();
    r.tap(BACK);
    assert!(home == r.pixels(), "indietro riporta alla stessa pagina");
    assert_eq!(r.tap(ITALIAN), None, "è già quella");
    assert_eq!(r.tap(ENGLISH).as_deref(), Some("Language(En)"));
    assert_eq!(r.tap(ENGLISH), None);
    assert!(home != r.pixels());
    r.tap(OPEN_WIFI);
    assert!(wifi != r.pixels(), "anche il Wi-Fi cambia lingua");
}

#[test]
fn network_news_costs_one_row_at_home_and_nothing_when_repeated() {
    let mut r = Rig::new();
    r.s.take_dirty();
    r.s.wifi.set_status(Status::Connecting);
    let dirty = r.s.take_dirty();
    assert!((1..=13).contains(&dirty.len()), "{} fasce", dirty.len());
    r.s.wifi.set_status(Status::Connecting);
    r.step(NOBODY);
    assert!(r.s.take_dirty().is_empty());
    assert!(!r.s.animating());
}

#[test]
fn fingers_left_from_the_other_page_do_nothing() {
    let mut r = Rig::new();
    let two = |a: (i32, i32), b: (i32, i32)| {
        let mut t = finger(a.0, a.1);
        t.points[1] = TouchPoint { id: 1, x: b.0 as u16, y: b.1 as u16 };
        t.count = 2;
        t
    };
    let only_second = |b: (i32, i32)| {
        let mut t = finger(b.0, b.1);
        t.points[0].id = 1;
        t
    };
    // Il secondo dito sta dove comparirà la prima rete: aprire il Wi-Fi non deve sceglierla.
    let row = (600, 120);
    r.step(finger(OPEN_WIFI.0, OPEN_WIFI.1));
    r.step(two(OPEN_WIFI, row));
    for t in [only_second(row), only_second(row), NOBODY] {
        assert_eq!(r.step(t), None);
    }
    let list = r.pixels();
    r.tap(BACK);
    r.tap(OPEN_WIFI);
    assert!(list == r.pixels(), "si era aperta la password");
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

#[test]
fn dirty_bands_never_miss_a_pixel_across_pages() {
    for seed in 1..=4u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut r = Rig::new();
        let mut fbs = vec![vec![0xBEEF; SCREEN_W * SCREEN_H]; 3];
        let mut buffers = Buffers::<3>::new();
        let (mut back, mut front, mut at) = (0, 0, None::<(i32, i32)>);
        for step in 0..1200 {
            match rng.below(40) {
                0 => r.s.wifi.set_status(Status::Idle),
                1 => r.s.wifi.set_status(Status::Connecting),
                2 => r.s.wifi.set_status(Status::Connected { ip: [10, 0, 0, rng.below(256) as u8] }),
                3 => r.s.wifi.set_status(Status::Failed { reason: wifi::Failure::NoAnswer }),
                4..8 => {
                    let pool = [(&b"Tastiera"[..], Some(Text::Keyboard)), (b"", None), (b"Orologio con un nome lunghiss", None), (b"", Some(Text::Watch))];
                    let mut list = Vec::new();
                    for _ in 0..rng.below(20) {
                        let (name, kind) = pool[rng.below(4) as usize];
                        list.push(Device { id: rng.below(9), name, kind, signal: -40 - rng.below(50) as i8 });
                    }
                    r.s.bluetooth.set_devices(&list, rng.below(8) == 0);
                }
                8 => r.s.bluetooth.set_link([Link::Off, Link::Waiting, Link::Connecting, Link::Connected, Link::Failed(Text::PadSilent)][rng.below(5) as usize], rng.below(9)),
                9..20 => {
                    let mut v = || rng.below(65536) as u16;
                    r.s.bluetooth.set_pad(rusty_hal::Pad { left: (v() as i16, v() as i16), right: (v() as i16, 0), triggers: (v() % 1024, 1023), buttons: v() as u32 });
                }
                _ => {}
            }
            let spots = [OPEN_WIFI, OPEN_BLUETOOTH, (500, 300), BACK, BACK, (500, LIGHT_Y), ITALIAN, ENGLISH, (600, 120)];
            at = match at {
                Some(_) if rng.below(4) == 0 => None,
                Some((x, y)) => Some(((x + rng.below(41) as i32 - 20).clamp(0, 1023), y)),
                None => Some(spots[rng.below(spots.len() as u64) as usize]),
            };
            r.step(at.map_or(NOBODY, |(x, y)| finger(x, y)));
            let bands = buffers.plan(r.s.take_dirty(), back);
            for b in bands.iter() {
                let band = &mut fbs[back][b * BAND * SCREEN_W..][..BAND * SCREEN_W];
                r.s.paint(&mut Painter::new(band, SCREEN_W, (b * BAND) as i32, &DARK));
            }
            if !bands.is_empty() {
                (front, back) = (back, (back + 1) % 3);
            }
            let want = r.pixels();
            if let Some(i) = (0..want.len()).find(|&i| want[i] != fbs[front][i]) {
                panic!("seme {seed}, passo {step}: pixel ({}, {}) vecchio", i % SCREEN_W, i / SCREEN_W);
            }
        }
    }
}

#[test]
fn the_finger_that_skips_the_opening_presses_nothing() {
    let mut r = Rig::new();
    r.s.enter(&finger(ENGLISH.0, ENGLISH.1));
    assert_eq!(r.step(finger(ENGLISH.0, ENGLISH.1)).or(r.step(NOBODY)), None);
    assert!(r.tap(ENGLISH).is_some());
}

#[test]
fn bluetooth_searches_only_while_its_page_is_open() {
    let mut r = Rig::new();
    let home = r.pixels();
    assert_eq!(r.tap(OPEN_BLUETOOTH).as_deref(), Some("SearchBluetooth(true)"));
    let device = |name, kind, signal| Device { id: 5, name, kind, signal };
    let some = [device(b"K780", Some(Text::Keyboard), -50), device(b"", None, -60), device(b"", Some(Text::Watch), -70)];
    let empty = r.pixels();
    r.s.bluetooth.set_devices(&some, false);
    assert!(empty != r.pixels());
    r.s.take_dirty();
    // Le stesse notizie non costano nulla; un segnale che cambia costa una riga.
    r.s.bluetooth.set_devices(&some, false);
    assert!(r.s.take_dirty().is_empty());
    r.s.bluetooth.set_devices(&[device(b"K780", Some(Text::Keyboard), -90), some[1], some[2]], false);
    assert!((1..=10).contains(&r.s.take_dirty().len()));
    // Toccare una riga non fa niente, per ora.
    assert_eq!(r.tap((600, 120)), None);
    assert_eq!(r.tap(BACK).as_deref(), Some("SearchBluetooth(false)"));
    assert!(home == r.pixels());
    // Se la radio non risponde si può riprovare.
    r.tap(OPEN_BLUETOOTH);
    assert_eq!(r.tap((200, 544)), None);
    r.s.bluetooth.set_devices(&[], true);
    assert_eq!(r.tap((200, 544)).as_deref(), Some("SearchBluetooth(true)"));
}

#[test]
fn a_gamepad_connects_with_a_tap() {
    let mut r = Rig::new();
    r.tap(OPEN_BLUETOOTH);
    let device = |id, kind| Device { id, name: b"Xbox", kind, signal: -50 };
    r.s.bluetooth.set_devices(&[device(1, Some(Text::Keyboard)), device(2, Some(Text::Gamepad))], false);
    let (row, bottom) = ((600, 200), (200, 544));
    assert_eq!(r.tap(bottom), None);
    assert_eq!(r.tap(row).as_deref(), Some("ConnectGamepad(2)"));
    r.s.bluetooth.set_link(Link::Connected, 2);
    assert_eq!(r.tap(row), None, "uno alla volta");
    let still = r.pixels();
    r.s.take_dirty();
    r.s.bluetooth.set_pad(rusty_hal::Pad { buttons: rusty_hal::button::A, ..Default::default() });
    assert!((1..=13).contains(&r.s.take_dirty().len()) && still != r.pixels());
    assert_eq!(r.tap(bottom).as_deref(), Some("ForgetGamepad"));
}

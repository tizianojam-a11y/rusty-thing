//! Le pagine delle impostazioni usate come farà la scheda.

use rusty_fs::Format;
use rusty_hal::{SCREEN_H, SCREEN_W, TouchPoint, TouchState};
use rusty_ui::{
    BAND, Buffers, Painter,
    bluetooth::{Device, Link},
    settings::{Action, MIN_BRIGHTNESS, NEVER, Page, SCREEN_OFF, SettingsScreen},
    storage::{self, Health, Label},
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
const PAGES: [Page; 9] = [Page::Menu, Page::Wifi, Page::Bluetooth, Page::Screen, Page::Language, Page::System, Page::Camera, Page::Storage, Page::Clock];
const BACK: (i32, i32) = (48, 48);
const LIGHT_Y: i32 = 144;
const ITALIAN: (i32, i32) = (500, 144);
const ENGLISH: (i32, i32) = (500, 256);
const RESTART: (i32, i32) = (760, 544);
const REMOVE: (i32, i32) = (880, 144);
const FORMAT: (i32, i32) = (664, 144);
const KEEP: (i32, i32) = (268, 380);
const ERASE: (i32, i32) = (756, 380);

/// Una microSD con un volume per ogni stato di salute dato.
fn card(volumes: &[Health]) -> storage::State {
    let mut card = storage::Card { size: 7600 << 20, volumes: [None; storage::SHOWN], more: 0, home: false };
    for (to, &health) in card.volumes.iter_mut().zip(volumes) {
        *to = Some(storage::Volume { name: Label::new(if health == Health::Broken { "" } else { "🚀 dell'estate" }.chars()), format: Format::ExFat, size: 7 << 30, health });
    }
    storage::State::In(card)
}

/// Una voce del menu, contando per righe.
const fn tile(i: i32) -> (i32, i32) {
    (264 + 496 * (i % 2), 118 + 62 * (i / 2))
}

/// Il pulsante di una durata.
const fn off_after(i: usize) -> (i32, i32) {
    (416 + 120 * i as i32, 256)
}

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

    fn open(&mut self, page: Page) {
        self.s.open(page, &NOBODY);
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
    r.open(Page::Screen);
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
        r.s.set(Lang::It, saved, NEVER);
        assert_eq!(r.s.brightness(), shown);
    }
}

#[test]
fn a_language_is_reported_once_and_changes_every_page() {
    let mut r = Rig::new();
    let all = |r: &mut Rig| PAGES.map(|page| {
        r.open(page);
        r.pixels()
    });
    let italian = all(&mut r);
    r.open(Page::Language);
    assert_eq!(r.tap(ITALIAN), None, "è già quella");
    assert_eq!(r.tap(ENGLISH).as_deref(), Some("Language(En)"));
    assert_eq!(r.tap(ENGLISH), None);
    for ((it, en), page) in italian.iter().zip(all(&mut r)).zip(PAGES) {
        assert!(*it != en, "{page:?} resta in italiano");
    }
}

#[test]
fn back_returns_where_one_came_from() {
    let mut r = Rig::new();
    r.open(Page::Menu);
    let menu = r.pixels();
    // Nell'ordine del menu: Schermo, Wi-Fi, Bluetooth, Lingua, Sistema, Camera, Memoria, Data e ora, Trasmissione.
    for (i, page) in [Page::Screen, Page::Wifi, Page::Bluetooth, Page::Language, Page::System, Page::Camera, Page::Storage, Page::Clock, Page::Cast].into_iter().enumerate() {
        let search = |on| (page == Page::Bluetooth).then(|| format!("SearchBluetooth({on})"));
        assert_eq!(r.tap(tile(i as i32)), search(true));
        let inside = r.pixels();
        assert!(menu != inside, "{page:?}");
        assert_eq!(r.tap(BACK), search(false), "{page:?}: si resta nelle impostazioni");
        assert!(menu == r.pixels(), "{page:?}");
        // Aperta dritta è la stessa pagina, ma indietro esce.
        r.open(page);
        assert!(inside == r.pixels());
        assert_eq!(r.tap(BACK), search(false).or(Some("Close".into())));
        r.open(Page::Menu);
    }
    // Il suono, decima voce: si apre, e indietro torna al menu.
    r.open(Page::Menu);
    assert_eq!(r.tap(tile(10)), None);
    assert!(menu != r.pixels(), "suono");
    assert_eq!(r.tap(BACK), None);
    assert!(menu == r.pixels(), "suono");
    // Ciò che è da costruire si vede, ma non si preme.
    for i in [9, 11, 12, 13, 14] {
        assert_eq!(r.tap(tile(i)), None);
        assert!(menu == r.pixels(), "voce {i}");
    }
    assert_eq!(r.tap(BACK).as_deref(), Some("Close"));
}

#[test]
fn the_menu_follows_the_radios_and_ignores_the_sticks() {
    let mut r = Rig::new();
    r.open(Page::Menu);
    r.s.take_dirty();
    r.s.wifi.set_status(Status::Connecting);
    assert!((1..=9).contains(&r.s.take_dirty().len()));
    r.s.bluetooth.set_link(Link::Connected, 1);
    assert!((1..=9).contains(&r.s.take_dirty().len()));
    r.s.bluetooth.set_pad(rusty_hal::Pad { left: (9_000, 0), ..Default::default() });
    assert!(r.s.take_dirty().is_empty() && !r.s.animating());
}

#[test]
fn every_duration_can_be_chosen_once() {
    let mut r = Rig::new();
    r.s.set(Lang::It, 80, 60);
    r.open(Page::Screen);
    for (i, seconds) in SCREEN_OFF.into_iter().enumerate().rev() {
        let said = r.tap(off_after(i));
        assert_eq!(said, (seconds != r.s.screen_off() || said.is_some()).then(|| format!("ScreenOff({seconds})")));
        assert_eq!((r.s.screen_off(), r.tap(off_after(i))), (seconds, None));
    }
    // Un valore che non c'è fra quelli: si torna a quello di partenza.
    r.s.set(Lang::It, 80, 7);
    assert_eq!(r.s.screen_off(), 120);
}

#[test]
fn restarting_takes_two_taps_in_a_row() {
    let mut r = Rig::new();
    r.open(Page::System);
    let calm = r.pixels();
    assert_eq!(r.tap(RESTART), None);
    assert!(calm != r.pixels(), "lo chiede");
    // Toccare altrove, o uscire, è un ripensamento.
    assert_eq!(r.tap((500, 300)), None);
    assert!(calm == r.pixels());
    r.tap(RESTART);
    r.open(Page::System);
    assert!(calm == r.pixels());
    r.tap(RESTART);
    assert_eq!(r.tap(RESTART).as_deref(), Some("Restart"));
    assert_eq!(r.tap(RESTART), None, "sta già ripartendo");
}

#[test]
fn the_camera_page_moves_only_what_changes() {
    use rusty_camera::Look;
    use rusty_ui::camera::{PREVIEW, State};
    let mut r = Rig::new();
    r.open(Page::Menu);
    r.s.take_dirty();
    let live = |exposure| State::Live { exposure, gain: 10, light: 4150 };
    // Altrove la camera è spenta, e le sue notizie non costano niente.
    assert_eq!(r.s.preview(), None);
    r.s.set_camera(live(100));
    assert!(r.s.take_dirty().is_empty());
    r.s.set_camera(State::Starting);
    r.open(Page::Camera);
    assert_eq!(r.s.preview(), Some(PREVIEW));
    r.s.take_dirty();
    r.s.set_camera(live(100));
    assert!(!r.s.take_dirty().is_empty());
    // Da accesa cambia solo la riga dei numeri, sotto l'immagine.
    r.s.set_camera(live(200));
    let d = r.s.take_dirty();
    assert!((1..=6).contains(&d.len()) && d.iter().all(|b| (b * BAND) as i32 >= PREVIEW.bottom()));
    r.s.set_camera(live(200));
    assert!(r.s.take_dirty().is_empty() && !r.s.animating());

    // Ogni cursore arriva ai due estremi, e "Ripristina" torna da dove si era partiti.
    for i in 0..4 {
        let y = 92 + 88 * i + 60;
        r.step(finger(850, y));
        for x in [690, 1015] {
            r.step(finger(x, y));
            let l = r.s.look();
            assert_eq!([l.light, l.contrast, l.color, l.warmth][i as usize], if x < 800 { -10 } else { 10 });
        }
        r.step(NOBODY);
    }
    assert!(r.tap((960, 476)).unwrap().contains("straight: true"));
    assert!(r.tap((846, 546)).unwrap().starts_with("Camera(Look"));
    assert_eq!(r.s.look(), Look::default());
    let all = Look { light: -3, contrast: 4, color: 10, warmth: -10, straight: true };
    r.s.set_look(all);
    assert_eq!(r.s.look(), all);
}

#[test]
fn a_card_is_removed_with_one_tap_and_can_be_used_again() {
    let mut r = Rig::new();
    r.open(Page::Storage);
    assert!(r.s.shows_storage());
    // Senza scheda il pulsante non c'è.
    for state in [storage::State::Looking, storage::State::Missing, storage::State::Faulty] {
        r.s.set_storage(state);
        assert_eq!(r.tap(REMOVE), None);
    }
    r.s.set_storage(card(&[Health::Good { free: Some(1 << 30) }, Health::Unreadable, Health::Broken]));
    let full = r.pixels();
    assert_eq!(r.tap(REMOVE).as_deref(), Some("Storage(Remove)"));
    r.s.set_storage(storage::State::Out);
    assert!(full != r.pixels());
    assert_eq!(r.tap(REMOVE).as_deref(), Some("Storage(Use)"));
    // Il dito è già giù mentre il pulsante cambia mestiere: non deve premere quello nuovo.
    r.step(finger(REMOVE.0, REMOVE.1));
    r.s.set_storage(card(&[]));
    assert_eq!(r.step(NOBODY), None);
    // La stessa notizia non costa niente, e altrove costa al massimo la sua voce del menu.
    r.s.take_dirty();
    r.s.set_storage(card(&[]));
    assert!(r.s.take_dirty().is_empty() && !r.s.animating());
    r.open(Page::Screen);
    r.s.take_dirty();
    r.s.set_storage(storage::State::Missing);
    assert!(r.s.take_dirty().is_empty() && !r.s.shows_storage());
    r.open(Page::Menu);
    r.s.take_dirty();
    r.s.set_storage(storage::State::Out);
    assert!((1..=9).contains(&r.s.take_dirty().len()));
}

#[test]
fn a_card_is_erased_only_after_a_clear_yes() {
    let mut r = Rig::new();
    r.open(Page::Storage);
    let full = card(&[Health::Good { free: Some(1 << 30) }]);
    // Senza una scheda letta non si può nemmeno chiedere.
    for state in [storage::State::Looking, storage::State::Missing, storage::State::Faulty, storage::State::Out, storage::State::Formatting, storage::State::Unfinished] {
        r.s.set_storage(state);
        let before = r.pixels();
        assert!([FORMAT, KEEP, ERASE].iter().all(|&at| r.tap(at).is_none()));
        assert!(before == r.pixels());
    }
    r.s.set_storage(full);
    let plain = r.pixels();
    assert_eq!(r.tap(ERASE), None, "prima della domanda lì non c'è niente");
    // Chiedere non cancella, e insistere nello stesso punto nemmeno.
    for _ in 0..5 {
        assert_eq!(r.tap(FORMAT), None);
    }
    let asked = r.pixels();
    assert!(plain != asked);
    assert_eq!(r.tap(REMOVE), None, "con la domanda aperta si risponde a quella");
    assert_eq!(r.tap(KEEP), None);
    assert!(plain == r.pixels());
    // Uscire, o un'altra scheda, è un no.
    r.tap(FORMAT);
    r.open(Page::Storage);
    assert!(plain == r.pixels());
    r.tap(FORMAT);
    r.s.set_storage(card(&[]));
    assert_eq!(r.tap(ERASE), None);
    r.s.set_storage(full);
    assert!(plain == r.pixels());
    // La stessa notizia ripetuta invece non toglie la domanda da sotto il dito.
    r.tap(FORMAT);
    r.s.set_storage(full);
    assert_eq!(r.tap(ERASE).as_deref(), Some("Storage(Format)"));
    assert_eq!(r.tap(ERASE), None, "una volta sola");
    r.s.set_storage(storage::State::Unfinished);
    assert_eq!(r.tap(REMOVE).as_deref(), Some("Storage(Use)"));
}

#[test]
fn news_costs_one_row_on_the_system_page_and_nothing_elsewhere() {
    let mut r = Rig::new();
    for page in [Page::Screen, Page::Language] {
        r.open(page);
        r.s.take_dirty();
        r.s.wifi.set_status(if page == Page::Screen { Status::Idle } else { Status::Connecting });
        r.s.set_minutes(page as u32 + 1);
        assert!(r.s.take_dirty().is_empty(), "{page:?}");
    }
    r.open(Page::System);
    r.s.take_dirty();
    r.s.wifi.set_status(Status::Connected { ip: [10, 0, 0, 7] });
    assert!((1..=9).contains(&r.s.take_dirty().len()));
    r.s.set_minutes(1500);
    assert!((1..=9).contains(&r.s.take_dirty().len()));
    r.s.set_minutes(1500);
    r.s.wifi.set_status(Status::Connected { ip: [10, 0, 0, 7] });
    assert!(r.s.take_dirty().is_empty() && !r.s.animating());
}

#[test]
fn fingers_left_from_the_other_page_do_nothing() {
    let two = |b: (i32, i32)| {
        let mut t = finger(200, 300);
        t.points[1] = TouchPoint { id: 1, x: b.0 as u16, y: b.1 as u16 };
        t.count = 2;
        t
    };
    // Il secondo dito sta dove comparirà qualcosa da toccare.
    for (page, at) in [(Page::Wifi, (600, 120)), (Page::Screen, off_after(0)), (Page::Language, ENGLISH), (Page::System, RESTART), (Page::Camera, (846, 546))] {
        let mut r = Rig::new();
        r.s.open(page, &two(at));
        let still = r.pixels();
        let mut left = finger(at.0, at.1);
        left.points[0].id = 1;
        for t in [two(at), left, left, NOBODY] {
            assert_eq!(r.step(t), None);
        }
        assert!(still == r.pixels(), "{page:?}");
    }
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
        for step in 0..1200u32 {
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
                20 => r.s.set_storage(match rng.below(8) {
                    6 => storage::State::Formatting,
                    7 => storage::State::Unfinished,
                    0 => storage::State::Missing,
                    1 => storage::State::Out,
                    2 => storage::State::Looking,
                    _ => card(&[Health::Good { free: Some(rng.below(7 << 30)) }, Health::Broken, Health::Unreadable, Health::Good { free: None }][..rng.below(5) as usize]),
                }),
                9..20 => {
                    let mut v = || rng.below(65536) as u16;
                    r.s.bluetooth.set_pad(rusty_hal::Pad { left: (v() as i16, v() as i16), right: (v() as i16, 0), triggers: (v() % 1024, 1023), buttons: v() as u32 });
                }
                _ => {}
            }
            if rng.below(40) == 0 {
                r.open(PAGES[rng.below(PAGES.len() as u64) as usize]);
            }
            r.s.set_minutes(step / 9 * 400);
            let spots = [(500, 300), BACK, tile(0), tile(1), tile(2), tile(3), tile(4), tile(6), tile(7), REMOVE, FORMAT, FORMAT, KEEP, ERASE, (500, LIGHT_Y), ITALIAN, ENGLISH, (600, 120), off_after(1), off_after(4), RESTART];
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
    r.s.open(Page::Language, &finger(ENGLISH.0, ENGLISH.1));
    assert_eq!(r.step(finger(ENGLISH.0, ENGLISH.1)).or(r.step(NOBODY)), None);
    assert!(r.tap(ENGLISH).is_some());
}

#[test]
fn bluetooth_searches_only_while_its_page_is_open() {
    let mut r = Rig::new();
    // Che la ricerca cominci lo dice la schermata iniziale, aprendola.
    r.open(Page::Bluetooth);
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
    // Se la radio non risponde si può riprovare.
    r.open(Page::Bluetooth);
    assert_eq!(r.tap((200, 544)), None);
    r.s.bluetooth.set_devices(&[], true);
    assert_eq!(r.tap((200, 544)).as_deref(), Some("SearchBluetooth(true)"));
}

#[test]
fn a_gamepad_connects_with_a_tap() {
    let mut r = Rig::new();
    r.open(Page::Bluetooth);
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

/// La pagina com'è, in `target/sim/settings-<nome>.ppm`, da guardare.
fn photo(r: &Rig, name: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/sim");
    std::fs::create_dir_all(&dir).unwrap();
    let mut out = format!("P6 {SCREEN_W} {SCREEN_H} 255\n").into_bytes();
    for p in r.pixels() {
        out.extend([(p >> 11 << 3) as u8, (p >> 5 << 2) as u8, (p << 3) as u8]);
    }
    std::fs::write(dir.join(format!("settings-{name}.ppm")), out).unwrap();
}

#[test]
fn the_clock_page_asks_again_and_chooses_the_zone() {
    use rusty_time::Zone;
    // Giovedì 17 dicembre 2026, 13:05 UTC; internet ha risposto alle 12:40.
    const NOW: i64 = 1_797_512_700 * 1_000_000;
    let mut r = Rig::new();
    r.s.set_zone(Zone::Central);
    r.open(Page::Clock);
    r.s.set_time(None, None);
    photo(&r, "clock-none");
    // Senza rete il tasto non fa niente.
    assert_eq!(r.tap((264, 512)), None);
    r.s.wifi.set_status(Status::Connected { ip: [192, 168, 1, 20] });
    r.s.set_time(Some(NOW), Some(NOW - 25 * 60 * 1_000_000));
    r.s.take_dirty();
    photo(&r, "clock");
    assert_eq!(r.tap((264, 512)).as_deref(), Some("AskTime"));
    assert!(r.s.animating() && !r.s.take_dirty().is_empty());
    // Inglese e occidentale: l'ora scende di uno.
    assert_eq!(r.tap((760, 246)).as_deref(), Some("Zone(Western)"));
    assert_eq!(r.s.zone(), Zone::Western);
    r.s.set_time(Some(NOW + 1_000_000), Some(NOW));
    assert!(!r.s.animating());
    r.tap(BACK);
    assert_eq!(r.s.zone(), Zone::Western, "il menu ricorda la scelta");
    r.s.set_zone(Zone::Central);
    r.open(Page::Clock);
    photo(&r, "clock-asked");
}

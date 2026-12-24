//! Rusty-thing: il sistema che gira sulla scheda.
//!
//! Cinque task, che dormono finché non c'è qualcosa da fare:
//! - "schermo" (core 0) e "aiuto" (core 1) ricompongono solo le fasce cambiate, al ritmo del pannello;
//! - "touch" legge il dito quando il chip lo chiama;
//! - "camera" la tiene accesa solo mentre si guarda;
//! - "rete" (core 1) tiene il Wi-Fi e cerca i dispositivi Bluetooth: con lo schermo si parlano per comandi e stato, senza aspettarsi.

#![no_std]
#![no_main]

mod abbina;
mod app;
mod camera;
mod catalog;
mod falls;
mod files;
mod fonts;
#[cfg(feature = "usb-boot")]
mod keep;
mod lampo;
mod memory;
mod mic;
mod tape;
mod programs;
mod sound;
mod storage;
mod trip;
mod volume;
#[cfg(feature = "cast")]
mod cast;
#[cfg(feature = "cuffie")]
mod cuffie;
#[cfg(feature = "h264-test")]
mod cast_test;
#[cfg(feature = "aes-test")]
mod aes_test;

use core::mem::MaybeUninit;
use critical_section::Mutex;
use esp_backtrace::Backtrace;
use esp_hal::{
    clock::cpu_clock,
    efuse::chip_revision,
    gpio::{Level, Output, OutputConfig},
    i2s::master::{Channels, DataFormat, I2s, TdmConfig, TdmUnitConfig},
    main,
    rtc_cntl::Rtc,
    sdmmc::{Config, SdHostController, SlotConfig},
    system::{Cpu, CpuControl, software_reset},
    time::{Duration, Rate},
};
use log::info;
use rusty_bundle::Launch;
use rusty_bsp::{
    backlight::Backlight,
    camera as eye,
    fate::{self, Keeper},
    gt911::Gt911,
    i2c, panel,
    pixels::{Shrink, Stamp},
    usb_log,
};
use rusty_camera::Look;
use rusty_gfx::{self as gfx, Lane, LaneMemory, Room};
use rusty_hal::{Display, TouchState};
use rusty_hosted::{
    hci::{self, Class},
    peer::{Address, Bond, Fault, Link as Pairing},
    wifi::Security,
};
use programs::Program;
use rusty_kernel::watch::Boot;
use rusty_net::{
    ip,
    service::{self, Command, Credentials, Phase, Storage},
};
use rusty_rt::{self as rt, Stack, Task};
use rusty_sd::Sd;
use rusty_ui::{
    Buffers, Painter,
    bluetooth::{Device, Link, MAX_DEVICES},
    camera::State,
    home::{HomeScreen, SYSTEM},
    idle::{Idle, Light},
    settings::{self, Info, SettingsScreen},
    splash::Splash,
    strings::{Lang, Text},
    theme::DARK,
    wifi::{Action, Failure, MAX_NETWORKS, Network, Status},
};
use static_cell::{ConstStaticCell, StaticCell};

esp_bootloader_esp_idf::esp_app_desc!();

/// Passo del pannello: 59,06 quadri al secondo.
const FRAME_US: u64 = 16_934;
/// Da quando si chiede il riavvio: il tempo di salutare la rete.
const RESTART_US: u64 = 1_200_000;

/// Priorità dei task: ciò che si vede e si tocca prima di tutto, il log per ultimo.
const PRIO_SCREEN: u8 = 20;
const PRIO_TOUCH: u8 = 21;
/// Da un quadro all'altro ha 12 ms per ridare un buffer al sensore, e ne usa pochi milionesimi.
const PRIO_CAMERA: u8 = 22;
/// La trasmissione: per ogni quadro prepara i registri del codificatore e poi dorme, pochi milionesimi. Sotto lo schermo
/// la teneva fuori un gioco per più di 200 ms (misurato), e il quadro si perdeva.
#[cfg(feature = "cast")]
const PRIO_CAST: u8 = 23;
/// Il suono: un blocco ogni 5 ms, che non deve mai arrivare tardi; costa pochi per mille di un core (misurato nel log).
const PRIO_SOUND: u8 = 24;
/// Le cuffie USB: un pacchetto ogni millisecondo (o microquadro), pochi milionesimi l'uno; sopra il suono, che riempie
/// il loro tubo con 15 ms di anticipo.
#[cfg(feature = "cuffie")]
const PRIO_PHONES: u8 = 25;
/// Sopra a tutti: deve girare anche quando un altro non si ferma più. Le bastano pochi milionesimi al secondo.
const PRIO_GUARD: u8 = 30;
/// La radio: poco lavoro, ma con le sue scadenze (il gamepad cade se per qualche secondo non sente risposta).
const PRIO_NET: u8 = 10;
const _: () = assert!(app::SECOND_PRIO < PRIO_NET && app::SECOND_PRIO > PRIO_STORE);
/// Sul core 1, che fuori dai quadri è quasi sempre libero: sull'altro leggerebbe solo quando l'app dorme.
const PRIO_STORE: u8 = 4;
const PRIO_MEMORY: u8 = 3;
const PRIO_LOG: u8 = 2;

static ROOM0: ConstStaticCell<Room> = ConstStaticCell::new(Room::new());
static ROOM1: ConstStaticCell<Room> = ConstStaticCell::new(Room::new());
static MEM0: ConstStaticCell<LaneMemory> = ConstStaticCell::new(LaneMemory::new());
static MEM1: ConstStaticCell<LaneMemory> = ConstStaticCell::new(LaneMemory::new());
// Quanto serve a ognuna lo calcola `tools/stacks.py` dal programma compilato: da rilanciare a ogni aggiunta.
static BOOT1: ConstStaticCell<esp_hal::system::Stack<4096>> = ConstStaticCell::new(esp_hal::system::Stack::new());
// Pile misurate con tools/stacks.py (2026-12-19), più 1 KB per le interruzioni e un margine: la RAM interna che avanza
// è delle app, che ne vogliono due pile ciascuna.
static HELPER: ConstStaticCell<Stack<6144>> = ConstStaticCell::new(Stack::new());
static TOUCH: ConstStaticCell<Stack<3072>> = ConstStaticCell::new(Stack::new());
static CAMERA: ConstStaticCell<Stack<{ 6 * 1024 }>> = ConstStaticCell::new(Stack::new());
static NET: ConstStaticCell<Stack<{ 12 * 1024 }>> = ConstStaticCell::new(Stack::new());
static MEMORY: ConstStaticCell<Stack<{ 4 * 1024 }>> = ConstStaticCell::new(Stack::new());
static STORE: ConstStaticCell<Stack<{ 16 * 1024 }>> = ConstStaticCell::new(Stack::new());
static GUARD: ConstStaticCell<Stack<3072>> = ConstStaticCell::new(Stack::new());
static LOG: ConstStaticCell<Stack<2048>> = ConstStaticCell::new(Stack::new());
/// Il suono: calcola un blocco ogni 5 ms; con le cuffie tools/stacks.py ne conta 2,3 KB (con una ricorsione che non
/// sa misurare), più 1 per le interruzioni. Con 3 KB sulla scheda ne restavano liberi 196 byte: ora 4.
static SOUND: ConstStaticCell<Stack<4096>> = ConstStaticCell::new(Stack::new());
static STORAGE: ConstStaticCell<Storage> = ConstStaticCell::new(Storage::new());
static SCREEN: ConstStaticCell<HomeScreen> = ConstStaticCell::new(HomeScreen::new(Lang::It, 80));

/// I programmi delle app del sistema, per `id` della loro scheda. Li compila `build.rs`.
static PROGRAMS: &[(&str, Program)] = &[
    ("rusty.games.troopers", program!("troopers")),
    ("rusty.games.cat", program!("rusty-cat")),
    ("rusty.games.rustis", program!("rustis")),
    ("rusty.sd.files", program!("files")),
    ("rusty.foto.photo", program!("foto")),
    ("rusty.foto.video", program!("video")),
    ("rusty.foto.rec", program!("rec")),
    // Nelle prove ci sono già programmi con dentro le stesse cose, e tutti insieme nella flash non ci stanno.
    #[cfg(not(any(feature = "app-test", feature = "carico", reel)))]
    ("rusty.office.mail", big_program!("mail")),
    #[cfg(not(any(feature = "app-test", feature = "carico", reel)))]
    ("rusty.office.pdf", big_program!("pdf")),
    #[cfg(not(any(feature = "app-test", feature = "carico", reel)))]
    ("rusty.office.word", big_program!("word")),
    #[cfg(not(any(feature = "app-test", feature = "carico", reel)))]
    ("rusty.office.xcel", big_program!("xcel")),
    #[cfg(not(any(feature = "app-test", feature = "carico", reel)))]
    ("rusty.office.prez", big_program!("prez")),
    #[cfg(not(any(feature = "app-test", feature = "carico", reel)))]
    ("rusty.youtube.tube", big_program!("tube")),
    #[cfg(not(any(feature = "app-test", feature = "carico", reel)))]
    ("rusty.house.house", big_program!("house")),
];
static PROGRAM_IDS: [&str; PROGRAMS.len()] = {
    let mut ids = [""; PROGRAMS.len()];
    let mut i = 0;
    while i < ids.len() {
        ids[i] = PROGRAMS[i].0;
        i += 1;
    }
    ids
};

/// Quanto tiene per sé la pila di `main`, cioè del task dello schermo. Il resto della RAM interna è delle app.
const MAIN_STACK: usize = 16 * 1024;

/// Gli stati delle dita, e quando il chip li ha segnalati: in coda, perché un tocco breve si appoggia e si stacca anche
/// tra due quadri, e chi legge solo l'ultimo stato non lo vede mai (2026-12-17: "si lasciano beccare una volta su 2").
static FINGERS: Mutex<core::cell::RefCell<fingers::Queue>> = Mutex::new(core::cell::RefCell::new(fingers::Queue::new()));

mod fingers {
    use rusty_hal::TouchState;

    const ROOM: usize = 8;

    pub struct Queue {
        q: [(TouchState, u64); ROOM],
        len: usize,
    }

    /// Le stesse dita: è solo uno spostamento.
    fn same(a: &TouchState, b: &TouchState) -> bool {
        a.count == b.count && a.active().iter().zip(b.active()).all(|(p, q)| p.id == q.id)
    }

    impl Queue {
        pub const fn new() -> Self {
            let nobody = TouchState { points: [rusty_hal::TouchPoint { id: 0, x: 0, y: 0 }; rusty_hal::MAX_TOUCHES], count: 0 };
            Self { q: [(nobody, 0); ROOM], len: 1 }
        }

        /// Uno stato nuovo. Uno spostamento prende il posto di quello prima, se nessuno l'ha ancora letto: in coda
        /// restano gli appoggi e i distacchi.
        pub fn put(&mut self, state: TouchState, at: u64) {
            if self.len > 1 && same(&self.q[self.len - 1].0, &state) {
                self.q[self.len - 1] = (state, at);
                return;
            }
            if self.len == ROOM {
                self.q.copy_within(1.., 0);
                self.len -= 1;
            }
            self.q[self.len] = (state, at);
            self.len += 1;
        }

        /// Il più vecchio non ancora letto, e se ce ne sono altri dopo; l'ultimo resta, perché è com'è adesso.
        pub fn take(&mut self) -> ((TouchState, u64), bool) {
            if self.len > 1 {
                self.q.copy_within(1..self.len, 0);
                self.len -= 1;
            }
            (self.q[0], self.len > 1)
        }

        /// L'ultimo letto con [`Queue::take`]; se quello dopo l'ha già coperto, com'era.
        pub fn seen(&self) -> TouchState {
            self.q[0].0
        }

        /// Com'è adesso, senza leggerlo.
        pub fn last(&self) -> (TouchState, u64) {
            self.q[self.len - 1]
        }

        /// Dimentica la coda: chi arriva adesso vede solo com'è adesso.
        pub fn flush(&mut self) {
            self.q[0] = self.last();
            self.len = 1;
        }
    }
}

/// Mette in coda uno stato delle dita.
fn put_fingers(state: TouchState, at: u64) {
    critical_section::with(|cs| FINGERS.borrow_ref_mut(cs).put(state, at));
}

/// Le dita di adesso, senza toccare la coda.
fn fingers_now() -> TouchState {
    critical_section::with(|cs| FINGERS.borrow_ref(cs).last()).0
}

/// Il prossimo stato da leggere, e se ce n'è ancora.
fn take_fingers() -> ((TouchState, u64), bool) {
    critical_section::with(|cs| FINGERS.borrow_ref_mut(cs).take())
}

/// Lo stato già letto per ultimo: la coda non avanza.
fn seen_fingers() -> TouchState {
    critical_section::with(|cs| FINGERS.borrow_ref(cs).seen())
}

/// Chi comincia a leggere adesso non deve vedere tocchi vecchi, fatti per un'altra schermata.
fn flush_fingers() {
    critical_section::with(|cs| FINGERS.borrow_ref_mut(cs).flush())
}

/// Legge le dita quando il chip lo chiede, e sveglia lo schermo se qualcosa è cambiato.
fn touch_task(mut touch: Gt911, screen: Task) -> ! {
    let mut last = TouchState::default();
    let mut corners = None;
    loop {
        // La scadenza è una rete di sicurezza: un avviso perso non deve lasciare un tasto premuto.
        let patience = if last.count > 0 { 50_000 } else { 1_000_000 };
        rt::block_on_until(touch.ready(), rt::now() + patience);
        let at = rt::now();
        let state = rt::block_on(touch.read()).unwrap_or_default();
        app::watch_corners(&state, &mut corners);
        if state != last {
            last = state;
            // Durante la prova comanda solo il dito finto: uno vero falserebbe le misure.
            if cfg!(any(feature = "touch-test", feature = "camera-test", feature = "app-test", feature = "lampo-test", feature = "film-test")) {
                continue;
            }
            put_fingers(state, at);
            screen.unpark();
        }
    }
}

/// Un dito finto: gira le orbite, apre le app delle impostazioni, trascina la luminosità da un capo all'altro,
/// lascia spegnere lo schermo e lo riaccende, cambia lingua, rimette i valori che c'erano e riavvia.
#[cfg(feature = "touch-test")]
fn robot(screen: Task) -> ! {
    let put = |at: Option<(u16, u16)>| {
        let mut t = TouchState::default();
        if let Some((x, y)) = at {
            t.points[0] = rusty_hal::TouchPoint { id: 0, x, y };
            t.count = 1;
        }
        put_fingers(t, rt::now());
        screen.unpark();
        // Il passo del touch vero: circa 100 letture al secondo.
        rt::sleep(10_000);
    };
    let tap = |x, y| {
        (0..5).for_each(|_| put(Some((x, y))));
        put(None);
        rt::sleep(700_000);
    };
    use esp_hal::{rtc_cntl::SocResetReason, system::reset_reason};
    if matches!(reset_reason(), Some(SocResetReason::CoreSw | SocResetReason::Cpu0Sw)) {
        info!("robot: è ripartita da sola, il giro è finito");
        loop {
            rt::park();
        }
    }
    rt::sleep(12_000_000);
    let before = memory::current();
    info!("robot: luminosità {}, lingua {}", before.brightness, before.language);
    // Le orbite: a sinistra fino in fondo e ritorno, piano e di colpo; poi a destra.
    let swipe = |x: u16, from: i32, to: i32, steps: i32| {
        for i in 0..=steps {
            put(Some((x, (from + (to - from) * i / steps) as u16)));
        }
        put(None);
        rt::sleep(700_000);
    };
    for _ in 0..5 {
        swipe(200, 430, 280, 30);
    }
    swipe(200, 100, 560, 8);
    swipe(200, 100, 560, 8);
    swipe(830, 430, 280, 30);
    swipe(830, 280, 430, 30);
    info!("robot: orbite girate");
    // Il menu interno, e ritorno: da sinistra.
    tap(236, 300);
    tap(264, 124);
    tap(48, 48);
    tap(48, 48);
    // Ogni app delle impostazioni, dalla seconda in giù: il tocco sul corpo vicino la apre.
    tap(833, 457);
    rt::sleep(15_000_000);
    let near = service::nearby();
    info!("robot: bluetooth {:?}, dispositivi {}, con nome {}", near.state, near.devices.len(), near.devices.iter().filter(|d| !d.name().is_empty()).count());
    tap(48, 48);
    info!("robot: chiusa la pagina, bluetooth {:?}", service::nearby().state);
    tap(833, 457);
    for x in (360..880).chain((360..880).rev()).step_by(4) {
        put(Some((x, 144)));
    }
    put(None);
    rt::sleep(1_000_000);
    info!("robot: in fondo a sinistra la luminosità è {}", memory::current().brightness);
    for x in 372..=860 {
        put(Some((x, 144)));
        rt::sleep(20_000);
        if memory::current().brightness >= before.brightness {
            break;
        }
    }
    put(None);
    // Mezzo minuto, e lo si lascia spegnere. Il tocco che lo riaccende sta sul pulsante "1 min": non deve valere.
    tap(416, 256);
    rt::sleep(1_000_000);
    info!("robot: si spegne dopo {} s", memory::current().screen_off);
    rt::sleep(45_000_000);
    tap(536, 256);
    info!("robot: riacceso, e si spegne ancora dopo {} s", memory::current().screen_off);
    memory::change(|s| s.screen_off = before.screen_off);
    tap(48, 48);
    tap(833, 457);
    tap(500, 256);
    info!("robot: dopo \"English\" la lingua è {}", memory::current().language);
    tap(500, 144);
    info!("robot: dopo \"Italiano\" la lingua è {}", memory::current().language);
    rt::sleep(1_000_000);
    let after = memory::current();
    tap(48, 48);
    tap(833, 457);
    info!("robot: alla fine luminosità {}, lingua {}, spegnimento {}", after.brightness, after.language, after.screen_off);
    tap(760, 544);
    tap(760, 544);
    loop {
        rt::park();
    }
}

/// Ciò che serve per ospitare le app, una dopo l'altra.
struct Hosts<'a, E: esp_hal::dma::Mem2MemEngine> {
    hall: &'a mut app::Hall,
    trip: &'a mut trip::Trip,
    panel: &'a mut panel::Panel,
    light: &'a mut Backlight,
    idle: &'a mut Idle,
    lane: &'a mut Lane<E>,
    helper: Task,
    preview: &'a mut eye::Preview,
}

impl<E: esp_hal::dma::Mem2MemEngine> Hosts<'_, E> {
    /// Apre un'app, e quelle a cui passa la mano, finché non si torna alla schermata iniziale. Dice l'ultima che si è vista, e
    /// se si è chiusa per un errore.
    fn travel(&mut self, first: Launch<'static>, programs: &[(&str, Program)], screen: &mut HomeScreen) -> (&'static str, bool) {
        self.trip.start(first);
        loop {
            let (brightness, language) = (screen.settings.brightness(), screen.settings.lang().code());
            let may_try = self.trip.may_try();
            let (launch, note, baton) = self.trip.now();
            let opener = |path: &str| if may_try && catalog::is_app(path) { Some("") } else { screen.opener(path).map(|o| o.1) };
            let look = screen.settings.look();
            let stage = app::Stage { panel: &mut *self.panel, light: &mut *self.light, idle: &mut *self.idle, brightness, language, opener: &opener, baton, preview: Some(&mut *self.preview), look };
            sound::effect(&rusty_audio::sounds::OPEN);
            #[cfg(feature = "film-test")]
            ON_AIR.fetch_add((launch.id != "reel") as u32, core::sync::atomic::Ordering::Relaxed);
            let end = match programs.iter().find(|p| launch.place.is_empty() && p.0 == launch.id) {
                // I programmi grandi, con l'avvio dal PC, si leggono dalla microSD (`programs::card`).
                Some((_, program)) => match program.on_card() {
                    Some((folder, file, print)) => {
                        let from = Launch { place: &folder, file, ..launch };
                        self.hall.open_card(&from, Some(&print), stage, note, self.lane, self.helper)
                    }
                    None => self.hall.open(launch.id, *program, launch.quota, stage, note, self.lane, self.helper),
                },
                None => self.hall.open_card(&launch, None, stage, note, self.lane, self.helper),
            };
            if let (Ok(app::End::Well), Some(place)) = (&end, self.trip.wants_trial()) {
                let found = installed(screen, place);
                self.trip.try_out(found);
                continue;
            }
            sound::effect(match end {
                Ok(app::End::Well | app::End::Closed) => &rusty_audio::sounds::CLOSE,
                _ => &rusty_audio::sounds::ERROR,
            });
            let how = match end {
                Ok(app::End::Well) => rusty_abi::tale::WELL,
                Ok(app::End::Closed) => rusty_abi::tale::CLOSED,
                Ok(app::End::Badly) => rusty_abi::tale::FELL,
                Err(_) => rusty_abi::tale::ABSENT,
            };
            let said = critical_section::with(|cs| app::SAID.borrow_ref(cs).clone());
            if self.trip.tried(how, &said) {
                continue;
            }
            match end {
                Ok(app::End::Well) if self.trip.next(|path| screen.opener(path).map(|o| o.0)) => {}
                // Chi chiude con due dita vuole la schermata iniziale, da qualunque app.
                end => return (launch.id, !matches!(end, Ok(app::End::Well | app::End::Closed))),
            }
        }
    }
}

/// Se il task della microSD ha copiato lì i programmi grandi, la loro PSRAM, subito sopra quella delle app, diventa delle app
/// (`programs::card`). Lo si aspetta poco: la copia lunga c'è solo la prima volta di ogni versione.
#[cfg(feature = "usb-boot")]
fn big_programs_to_apps(psram: &'static mut [u8]) -> &'static mut [u8] {
    use programs::card;
    unsafe extern "C" {
        static _apps_start: u8;
        static _apps_card_end: u8;
    }
    let late = rt::now() + 4_000_000;
    while card::copy_state() == card::WAITING && rt::now() < late {
        rt::park_until(rt::now() + 10_000);
    }
    let volume = card::copy_state();
    let (start, end) = (&raw const _apps_start as usize, &raw const _apps_card_end as usize);
    let top = psram.as_ptr() as usize + psram.len();
    if volume == card::WAITING || volume == card::FAILED || end <= start {
        if volume == card::WAITING {
            log::warn!("programmi grandi: la microSD non ha finito in tempo, restano in PSRAM");
        }
        return psram;
    }
    // La memoria delle app finisce dove cominciano i programmi, allineata a 128: quello che c'è in mezzo è un buco vuoto.
    if top > start || start - top >= 128 {
        log::warn!("programmi grandi: la memoria delle app finisce a {top:#x}, i programmi cominciano a {start:#x}");
        return psram;
    }
    card::moved_to(volume);
    // SAFETY: da `top` a `end` c'erano solo i programmi grandi, che d'ora in poi nessuno legge più da qui (`Program::read`), e
    // la PSRAM è tutta mappata nello stesso modo. Prima di darla alle app, il DMA deve saperla PSRAM.
    unsafe {
        esp_hal::psram::grow_heap(end);
        let grown = core::slice::from_raw_parts_mut(psram.as_mut_ptr(), end - psram.as_ptr() as usize);
        info!("programmi grandi: {} KB di PSRAM in più per le app", (end - top) / 1024);
        grown
    }
}

/// L'app di questa cartella. Se non c'è ancora si aspetta che la microSD venga riguardata: chi la vuole provare può averla appena scritta.
fn installed(screen: &mut HomeScreen, place: &str) -> Option<Launch<'static>> {
    storage::watch(false, true);
    let late = rt::now() + 3_000_000;
    let found = loop {
        catalog::take(screen);
        match screen.installed(place) {
            None if rt::now() < late => rt::park_until(rt::now() + 10_000),
            found => break found,
        }
    };
    storage::watch(false, false);
    found
}

/// Aspetta che l'app della prova compaia tra quelle installate, o sparisca.
#[cfg(feature = "app-test")]
fn until(screen: &mut HomeScreen, there: bool) {
    let t = rt::now();
    storage::watch(false, true);
    while screen.opener("a.prova").is_some() != there && rt::now() < t + 10_000_000 {
        rt::park_until(rt::now() + 10_000);
        catalog::take(screen);
    }
    storage::watch(false, false);
    info!("prova: app installata {} dopo {} ms", screen.opener("a.prova").is_some(), (rt::now() - t) / 1000);
}

/// Un dito finto apre un'app dalla schermata iniziale, la lascia andare e la chiude con due dita agli angoli; due volte.
/// Poi apre Sfoglia, entra nella prima voce e scorre. Non tiene mai premuto: sui file della scheda non si può fare niente.
#[cfg(feature = "app-test")]
fn robot(screen: Task) -> ! {
    let mut corners = None;
    let mut put = |fingers: &[(u16, u16)]| {
        let mut t = TouchState { count: fingers.len() as u8, ..TouchState::default() };
        for (p, &(x, y)) in t.points.iter_mut().zip(fingers) {
            (p.x, p.y) = (x, y);
        }
        app::watch_corners(&t, &mut corners);
        put_fingers(t, rt::now());
        screen.unpark();
        rt::sleep(10_000);
    };
    // Prima le prove che partono da sole, in `main`.
    rt::sleep(80_000_000);
    for turn in 0..2 {
        let mut tap = |x, y| {
            (0..5).for_each(|_| put(&[(x, y)]));
            put(&[]);
            rt::sleep(700_000);
        };
        // Il secondo mondo, solo la prima volta; poi la sua seconda app.
        if turn == 0 {
            tap(191, 457);
            info!("robot: apre dall'orbita");
            tap(833, 457);
        } else {
            info!("robot: riapre, adesso è nel fuoco");
            tap(788, 300);
        }
        rt::sleep(3_000_000);
        info!("robot: due dita agli angoli");
        (0..90).for_each(|_| put(&[(20, 20), (1000, 20)]));
        put(&[]);
        rt::sleep(1_500_000);
    }
    // L'ultimo mondo è quattro posti più in là, e Sfoglia è già nel suo fuoco.
    let mut tap = |x, y| {
        (0..5).for_each(|_| put(&[(x, y)]));
        put(&[]);
        rt::sleep(700_000);
    };
    (0..4).for_each(|_| tap(191, 457));
    info!("robot: apre Sfoglia");
    tap(788, 300);
    rt::sleep(2_000_000);
    tap(820, 30);
    rt::sleep(3_000_000);
    (0..40).for_each(|n| put(&[(820, 500 - 10 * n)]));
    put(&[]);
    rt::sleep(10_000_000);
    info!("robot: due dita agli angoli");
    (0..90).for_each(|_| put(&[(20, 20), (1000, 20)]));
    put(&[]);
    rt::sleep(1_500_000);
    info!("robot: finito");
    loop {
        rt::park();
    }
}

/// Un dito finto nella pagina della camera: ogni cursore da un capo all'altro, ripristino, chiusura e
/// riapertura. Nel log solo numeri.
/// Un dito finto per il lampo: apre e chiude tre volte Rusty-Cat, l'app più pesante, e una volta Rustis e Rusty-troopers.
/// Nel log restano le misure del lampo.
#[cfg(all(feature = "lampo-test", not(any(feature = "tube-test", feature = "house-test", feature = "gira-test"))))]
fn robot(screen: Task) -> ! {
    let put = |at: Option<(i32, i32)>| {
        let mut t = TouchState::default();
        if let Some((x, y)) = at {
            t.points[0] = rusty_hal::TouchPoint { id: 0, x: x as u16, y: y as u16 };
            t.count = 1;
        }
        put_fingers(t, rt::now());
        screen.unpark();
        rt::sleep(10_000);
    };
    rt::sleep(12_000_000);
    // Dopo i giochi, una volta ogni altra app: le app che si chiudono da sole lo dicono nel log.
    let ids = [
        "rusty.games.cat",
        "rusty.games.rustis",
        "rusty.games.troopers",
        "rusty.sd.files",
        "rusty.foto.photo",
        "rusty.foto.video",
        "rusty.foto.rec",
        "rusty.office.mail",
        "rusty.office.pdf",
        "rusty.office.word",
        "rusty.office.xcel",
        "rusty.office.prez",
        "rusty.youtube.tube",
        "rusty.house.house",
    ];
    for id in ids {
        critical_section::with(|cs| AIM.borrow(cs).set(Some((id, None))));
        screen.unpark();
        rt::sleep(1_500_000);
        let Some((_, Some(at))) = critical_section::with(|cs| AIM.borrow(cs).take()) else {
            info!("robot: {id} non si trova");
            continue;
        };
        info!("robot: apre {id}");
        (0..5).for_each(|_| put(Some(at)));
        put(None);
        rt::sleep(if id == "rusty.games.cat" { 9_000_000 } else { 6_000_000 });
        rusty_rt::user::kill();
        rt::sleep(3_000_000);
    }
    info!("robot: finito");
    loop {
        rt::park();
    }
}

/// Un dito finto usa YouTube: apre l'app, va su "Cerca", scrive "barbascura" coi tasti della tastiera a schermo, apre il
/// primo video, lo guarda per un minuto col lettore, lo chiude, torna alla griglia, la scorre ed esce. Non tocca i tasti che salvano sulla microSD. I tempi li scrive l'app nel log.
#[cfg(feature = "tube-test")]
fn robot(screen: Task) -> ! {
    use rusty_ui::keyboard::{Key, Keyboard};
    let put = |at: Option<(i32, i32)>| {
        let mut t = TouchState::default();
        if let Some((x, y)) = at {
            t.points[0] = rusty_hal::TouchPoint { id: 0, x: x as u16, y: y as u16 };
            t.count = 1;
        }
        put_fingers(t, rt::now());
        screen.unpark();
        rt::sleep(10_000);
    };
    // Un tocco breve: giù per tre passi, poi su.
    let tap = |x: i32, y: i32| {
        (0..3).for_each(|_| put(Some((x, y))));
        put(None);
        rt::sleep(250_000);
    };
    rt::sleep(14_000_000);
    let id = "rusty.youtube.tube";
    critical_section::with(|cs| AIM.borrow(cs).set(Some((id, None))));
    screen.unpark();
    rt::sleep(1_500_000);
    let Some((_, Some(at))) = critical_section::with(|cs| AIM.borrow(cs).take()) else {
        info!("robot: YouTube non si trova");
        loop {
            rt::park();
        }
    };
    info!("robot: apre YouTube");
    (0..5).for_each(|_| put(Some(at)));
    put(None);
    rt::sleep(3_000_000);
    // "Cerca" nel binario: la tastiera si apre da sola.
    info!("robot: Cerca");
    tap(96, 128);
    rt::sleep(1_000_000);
    let keys = Keyboard::new(600 - Keyboard::HEIGHT);
    for c in "barbascura".chars() {
        if let Some(r) = keys.find(Key::Char(c)) {
            tap(r.x + r.w / 2, r.y + r.h / 2);
        }
    }
    info!("robot: invio");
    if let Some(r) = keys.find(Key::Enter) {
        tap(r.x + r.w / 2, r.y + r.h / 2);
    }
    rt::sleep(12_000_000);
    info!("robot: apre il primo video");
    tap(328, 156);
    rt::sleep(8_000_000);
    // "Guarda": `tube::face::button(1)`.
    info!("robot: Guarda");
    tap(870, 224);
    rt::sleep(60_000_000);
    info!("robot: chiude il video");
    tap(512, 300);
    rt::sleep(4_000_000);
    info!("robot: scorre la griglia");
    tap(96, 128);
    rt::sleep(1_000_000);
    for y in (150..=450).rev().step_by(20) {
        put(Some((600, y)));
    }
    put(None);
    rt::sleep(6_000_000);
    info!("robot: esce");
    tap(96, 542);
    rt::sleep(3_000_000);
    info!("robot: finito");
    loop {
        rt::park();
    }
}

/// Un dito finto gira un video: apre Video, tocca il tasto rosso, aspetta 15 s, lo ritocca; poi dall'ultimo scatto va alla
/// galleria e apre il primo, il più recente, lo guarda tutto ed esce; due volte, poi chiude l'app. I punti sono quelli di
/// `apps/src/foto` (`capture::SHUTTER`, `LAST` e `BACK`, `gallery::tile(0)` e `CAMERA`, `viewer::PLAY`); i numeri li scrive
/// l'app nel log.
#[cfg(feature = "gira-test")]
fn robot(screen: Task) -> ! {
    let put = |at: Option<(i32, i32)>| {
        let mut t = TouchState::default();
        if let Some((x, y)) = at {
            t.points[0] = rusty_hal::TouchPoint { id: 0, x: x as u16, y: y as u16 };
            t.count = 1;
        }
        put_fingers(t, rt::now());
        screen.unpark();
        rt::sleep(10_000);
    };
    let tap = |x: i32, y: i32| {
        (0..3).for_each(|_| put(Some((x, y))));
        put(None);
        rt::sleep(250_000);
    };
    const SHUTTER: (i32, i32) = (929, 294);
    const LAST: (i32, i32) = (95, 294);
    const FIRST: (i32, i32) = (140, 170);
    const PLAY: (i32, i32) = (512, 300);
    const BACK: (i32, i32) = (52, 52);
    const CAMERA: (i32, i32) = (972, 52);
    rt::sleep(14_000_000);
    let id = "rusty.foto.video";
    critical_section::with(|cs| AIM.borrow(cs).set(Some((id, None))));
    screen.unpark();
    rt::sleep(1_500_000);
    let Some((_, Some(at))) = critical_section::with(|cs| AIM.borrow(cs).take()) else {
        info!("robot: Video non si trova");
        loop {
            rt::park();
        }
    };
    info!("robot: apre Video");
    (0..5).for_each(|_| put(Some(at)));
    put(None);
    // Due volte: la prima subito dopo l'avvio, quando la microSD scrive piano (docs/bench/bench.md), la seconda dopo.
    for turn in 1..=2 {
        // La camera si accende in un paio di secondi.
        rt::sleep(6_000_000);
        info!("robot: gira, volta {turn}");
        tap(SHUTTER.0, SHUTTER.1);
        rt::sleep(15_000_000);
        info!("robot: ferma");
        tap(SHUTTER.0, SHUTTER.1);
        rt::sleep(6_000_000);
        info!("robot: galleria");
        tap(LAST.0, LAST.1);
        rt::sleep(3_000_000);
        info!("robot: apre il video");
        tap(FIRST.0, FIRST.1);
        rt::sleep(2_000_000);
        info!("robot: play");
        tap(PLAY.0, PLAY.1);
        rt::sleep(18_000_000);
        // A video finito i comandi sono in vista: un tocco esce, e il lettore dice i quadri mostrati.
        info!("robot: esce dal video");
        tap(BACK.0, BACK.1);
        rt::sleep(2_000_000);
        info!("robot: torna alla camera");
        tap(CAMERA.0, CAMERA.1);
    }
    rt::sleep(4_000_000);
    // Dalla camera, indietro: l'app si chiude e il sistema dice quanto ha scritto la microSD.
    info!("robot: chiude l'app");
    tap(BACK.0, BACK.1);
    rt::sleep(3_000_000);
    info!("robot: finito");
    loop {
        rt::park();
    }
}

/// Quante volte `reel` ha fatto aprire un'app, per il dito finto.
#[cfg(feature = "film-test")]
static ON_AIR: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Un dito finto guarda ciò che `reel` fa aprire, ogni file due volte: la prima venti secondi senza toccare; la seconda tre,
/// poi sei coi comandi in vista, una pausa, un salto indietro con la barra, e il tasto per uscire.
#[cfg(feature = "film-test")]
fn robot(screen: Task) -> ! {
    let put = |at: Option<(i32, i32)>| {
        let mut t = TouchState::default();
        if let Some((x, y)) = at {
            t.points[0] = rusty_hal::TouchPoint { id: 0, x: x as u16, y: y as u16 };
            t.count = 1;
        }
        put_fingers(t, rt::now());
        screen.unpark();
        rt::sleep(10_000);
    };
    let tap = |x: i32, y: i32| {
        (0..4).for_each(|_| put(Some((x, y))));
        put(None);
        rt::sleep(400_000);
    };
    // Il primo tocco esce, o fa vedere i comandi se erano nascosti: allora esce il secondo.
    let leave = |turn: u32| {
        info!("robot: esce");
        tap(52, 52);
        rt::sleep(1_500_000);
        if ON_AIR.load(core::sync::atomic::Ordering::Relaxed) == turn {
            tap(52, 52);
        }
    };
    let mut turn = 0;
    loop {
        if ON_AIR.load(core::sync::atomic::Ordering::Relaxed) == turn {
            rt::sleep(20_000);
            continue;
        }
        turn += 1;
        if turn % 2 == 1 {
            rt::sleep(20_000_000);
            leave(turn);
            continue;
        }
        rt::sleep(3_500_000);
        info!("robot: comandi in vista");
        tap(700, 200);
        for _ in 0..6 {
            (0..20).for_each(|k| put(Some((700 + 10 * k, 200))));
            put(None);
            rt::sleep(800_000);
        }
        info!("robot: pausa, e riparte");
        tap(512, 300);
        rt::sleep(1_000_000);
        tap(512, 300);
        rt::sleep(1_000_000);
        info!("robot: salto");
        (0..30).for_each(|k| put(Some((500 - 8 * k, 556))));
        put(None);
        rt::sleep(5_000_000);
        leave(turn);
    }
}

/// Un dito finto usa Home Assistant contro la casa finta di `tools/fakehouse.py`: entra, apre un'area, accende una luce, ne trascina la luminosità, scorre i sensori, e alla
/// fine scollega il tablet, che resta senza accessi. I tempi li scrive l'app nel log.
#[cfg(feature = "house-test")]
fn robot(screen: Task) -> ! {
    use rusty_ui::keyboard::{Key, Keyboard, Page};
    let put = |at: Option<(i32, i32)>| {
        let mut t = TouchState::default();
        if let Some((x, y)) = at {
            t.points[0] = rusty_hal::TouchPoint { id: 0, x: x as u16, y: y as u16 };
            t.count = 1;
        }
        put_fingers(t, rt::now());
        screen.unpark();
        rt::sleep(10_000);
    };
    let tap = |x: i32, y: i32| {
        (0..3).for_each(|_| put(Some((x, y))));
        put(None);
        rt::sleep(150_000);
    };
    rt::sleep(16_000_000);
    let id = "rusty.house.house";
    critical_section::with(|cs| AIM.borrow(cs).set(Some((id, None))));
    screen.unpark();
    rt::sleep(1_500_000);
    let Some((_, Some(at))) = critical_section::with(|cs| AIM.borrow(cs).take()) else {
        info!("robot: Home Assistant non si trova");
        loop {
            rt::park();
        }
    };
    info!("robot: apre Home Assistant");
    (0..5).for_each(|_| put(Some(at)));
    put(None);
    rt::sleep(3_000_000);
    // I tre campi stanno in alto; la tastiera ricorda la pagina, e il dito la segue.
    let mut keys = Keyboard::new(600 - Keyboard::HEIGHT);
    let mut write = |text: &str| {
        for c in text.chars() {
            if keys.find(Key::Char(c)).is_none() {
                let to = if keys.find(Key::Go(Page::Symbols)).is_some() { Page::Symbols } else { Page::Letters };
                if let Some(r) = keys.find(Key::Go(to)) {
                    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
                    let mut d = rusty_ui::Bands::NONE;
                    keys.touch(rusty_ui::input::Gesture::Down { x, y }, 0, &mut d);
                    keys.touch(rusty_ui::input::Gesture::Up, 0, &mut d);
                    tap(x, y);
                }
            }
            if let Some(r) = keys.find(Key::Char(c)) {
                tap(r.x + r.w / 2, r.y + r.h / 2);
            }
        }
    };
    write("10.0.0.1:8123");
    tap(512, 116);
    write("casa");
    tap(800, 116);
    write("prova");
    info!("robot: Collega");
    tap(888, 196);
    rt::sleep(12_000_000);
    info!("robot: apre la prima area");
    tap(420, 122);
    rt::sleep(1_500_000);
    info!("robot: accende e spegne la prima luce, tre volte");
    for _ in 0..6 {
        tap(270, 122);
        rt::sleep(1_200_000);
    }
    info!("robot: apre la luce, trascina la luminosità");
    tap(420, 122);
    rt::sleep(1_000_000);
    for x in (320..620).step_by(6) {
        put(Some((x, 276)));
    }
    put(None);
    rt::sleep(3_000_000);
    tap(264, 40);
    rt::sleep(1_000_000);
    info!("robot: scorre i sensori");
    tap(96, 198);
    rt::sleep(1_500_000);
    // "Sensori": il sesto tipo della casa finta.
    tap(940, 218);
    rt::sleep(1_500_000);
    for _ in 0..4 {
        for y in (130..=560).rev().step_by(10) {
            put(Some((600, y)));
        }
        put(None);
        rt::sleep(300_000);
    }
    rt::sleep(8_000_000);
    info!("robot: scollega");
    tap(96, 408);
    rt::sleep(1_000_000);
    tap(440, 450);
    tap(440, 450);
    rt::sleep(4_000_000);
    info!("robot: esce");
    tap(948, 34);
    rt::sleep(3_000_000);
    info!("robot: finito");
    loop {
        rt::park();
    }
}

/// L'app che il dito finto del lampo vuole nel fuoco, e dove toccarla quando c'è.
#[cfg(feature = "lampo-test")]
static AIM: critical_section::Mutex<core::cell::Cell<Option<(&'static str, Option<(i32, i32)>)>>> =
    critical_section::Mutex::new(core::cell::Cell::new(None));

#[cfg(feature = "camera-test")]
fn robot(screen: Task) -> ! {
    let put = |at: Option<(i32, i32)>| {
        let mut t = TouchState::default();
        if let Some((x, y)) = at {
            t.points[0] = rusty_hal::TouchPoint { id: 0, x: x as u16, y: y as u16 };
            t.count = 1;
        }
        put_fingers(t, rt::now());
        screen.unpark();
        rt::sleep(10_000);
    };
    let tap = |x, y| {
        (0..5).for_each(|_| put(Some((x, y))));
        put(None);
        rt::sleep(700_000);
    };
    let before = memory::current().look;
    rt::sleep(9_000_000);
    tap(236, 300);
    // Con la prova della microSD la camera resta accesa e nessuno tocca niente: è la prova lunga.
    if cfg!(feature = "sd-test") {
        tap(760, 266);
        loop {
            rt::park();
        }
    }
    for turn in 0..2 {
        info!("robot: apre la camera, {turn}");
        tap(760, 266);
        rt::sleep(22_000_000);
        if turn == 0 {
            info!("robot: muove i cursori");
            for y in [152, 240, 328, 416] {
                for x in (846..1000).chain((700..1000).rev()).chain(700..=846).step_by(4) {
                    put(Some((x, y)));
                }
                put(None);
                rt::sleep(300_000);
            }
            rt::sleep(1_000_000);
            info!("robot: regolazioni {:?}", Look::from_bytes(memory::current().look));
            tap(846, 546);
        }
        tap(48, 48);
        rt::sleep(12_000_000);
    }
    memory::change(|s| s.look = before);
    info!("robot: finito");
    loop {
        rt::park();
    }
}

struct Page<'a>(&'a HomeScreen);

impl gfx::Picture for Page<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        self.0.paint(&mut Painter::new(rows, width, y as i32, &DARK));
    }
}

struct Opening<'a>(&'a Splash);

impl gfx::Picture for Opening<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        self.0.paint(&mut Painter::new(rows, width, y as i32, &DARK));
    }
}

/// Si sveglia ogni mezzo millesimo, mai in fase con gli altri, e ogni dieci secondi dice i ritardi del
/// suo core. Gli indirizzi si traducono con `addr2line` sul firmware.
#[cfg(feature = "latency-test")]
fn latency(core: usize) {
    let mut step = 0;
    loop {
        let start = rt::now();
        while rt::now() < start + 10_000_000 {
            step = (step + 37) % 101;
            rt::sleep(450 + step);
        }
        let (steps, worst) = rt::late::take(core);
        info!("ritardi core {core}: entro 1 2 4 8 16 32 64 us e oltre {steps:?}");
        for (ns, pc, ra) in worst {
            info!("  colpa core {core} {ns} ns {pc:#x} {ra:#x}");
        }
    }
}

/// Porta nella schermata ciò che la rete ha pubblicato.
fn refresh(screen: &mut SettingsScreen) {
    service::view(|v| {
        let online = matches!(v.phase, Phase::Online { .. });
        let empty = Network { name: &[], signal: 0, secured: false, connected: false };
        let mut list = [empty; MAX_NETWORKS];
        for (to, n) in list.iter_mut().zip(&v.networks) {
            *to = Network { name: n.name(), signal: n.signal, secured: n.security != Security::Open, connected: online && n.name() == v.joined() };
        }
        screen.wifi.set_networks(&list[..v.networks.len().min(MAX_NETWORKS)]);
        screen.wifi.set_status(match v.phase {
            Phase::Joining => Status::Connecting,
            Phase::Online { address } => Status::Connected { ip: address },
            Phase::Starting => Status::Scanning,
            _ if v.scanning => Status::Scanning,
            Phase::Idle => Status::Idle,
            Phase::Failed(why) => Status::Failed {
                reason: match why {
                    service::Failure::WrongPassword => Failure::WrongPassword,
                    service::Failure::NotFound => Failure::NotFound,
                    service::Failure::NoAnswer | service::Failure::NoAddress => Failure::NoAnswer,
                    service::Failure::Refused => Failure::Other,
                },
            },
        });
    });
}

/// Porta nella schermata i dispositivi Bluetooth vicini.
fn refresh_nearby(screen: &mut SettingsScreen) {
    let near = service::nearby();
    // Che cosa c'è intorno, senza nomi né indirizzi: quelli non vanno nel log.
    let known = |c: Class| near.devices.iter().filter(|d| d.class == c).count();
    info!("bluetooth: {:?}, dispositivi {}, gamepad {}, tastiere e mouse {}", near.state, near.devices.len(), known(Class::Gamepad), known(Class::Keyboard) + known(Class::Mouse) + known(Class::Input));
    let mut list = [Device { id: 0, name: &[], kind: None, signal: 0 }; MAX_DEVICES];
    for (to, d) in list.iter_mut().zip(&near.devices) {
        let kind = match d.class {
            Class::Unknown => None,
            Class::Keyboard => Some(Text::Keyboard),
            Class::Mouse => Some(Text::Mouse),
            Class::Gamepad => Some(Text::Gamepad),
            Class::Input => Some(Text::InputDevice),
            Class::Audio => Some(Text::Audio),
            Class::Watch => Some(Text::Watch),
            Class::Phone => Some(Text::Phone),
            Class::Computer => Some(Text::Computer),
        };
        *to = Device { id: pack(Address { bytes: d.address, random: d.random }), name: d.name(), kind, signal: d.signal };
    }
    screen.bluetooth.set_devices(&list[..near.devices.len().min(MAX_DEVICES)], near.state == hci::State::Broken);
    let (link, peer) = near.gamepad;
    let link = match link {
        Pairing::Off => Link::Off,
        Pairing::Waiting => Link::Waiting,
        Pairing::Connecting => Link::Connecting,
        Pairing::Connected => Link::Connected,
        Pairing::Failed(why) => Link::Failed(match why {
            Fault::NoAnswer => Text::PadSilent,
            Fault::Pairing(_) => Text::PairingFailed,
            Fault::NotAPad | Fault::Lost(_) => Text::OtherFailure,
        }),
    };
    screen.bluetooth.set_link(link, pack(peer));
}

/// Un indirizzo Bluetooth in un numero solo, e ritorno.
fn pack(a: Address) -> u64 {
    a.bytes.iter().rev().fold(a.random as u64, |n, &b| n << 8 | b as u64)
}

fn unpack(id: u64) -> Address {
    let b = id.to_le_bytes();
    Address { bytes: [b[0], b[1], b[2], b[3], b[4], b[5]], random: b[6] != 0 }
}

/// Che cosa si trasmette in rete, dalla scelta nelle impostazioni: 0 audio e video, 1 solo il video, 2 solo l'audio, 3
/// niente.
fn allow_cast(choice: u8) {
    #[cfg(feature = "cast")]
    {
        use rusty_net::cast::{AUDIO, VIDEO};
        rusty_net::cast::allow([VIDEO | AUDIO, VIDEO, AUDIO, 0][choice.min(3) as usize]);
        log::info!("trasmissione: {}", ["audio e video", "solo video", "solo audio", "spenta"][choice.min(3) as usize]);
    }
    #[cfg(not(feature = "cast"))]
    let _ = choice;
}

/// Esegue ciò che l'utente ha chiesto. La luce segue da sola la schermata, a ogni quadro.
fn obey(action: settings::Action) {
    let action = match action {
        settings::Action::Brightness(b) => return memory::change(|s| s.brightness = b),
        settings::Action::Storage(action) => return storage::obey(action),
        settings::Action::Camera(look) => return memory::change(|s| s.look = look.to_bytes()),
        settings::Action::Sound(a) => {
            return match a {
                rusty_ui::sound::Action::Speaker(v) => volume::set_speaker(v),
                rusty_ui::sound::Action::Mute(on) => volume::set_muted(on),
                rusty_ui::sound::Action::TabletMic(step) => volume::set_mic(step),
                rusty_ui::sound::Action::Clicks(on) => volume::set_clicks(on),
                rusty_ui::sound::Action::PhonesVolume(v) => volume::ask_phones_volume(v),
                rusty_ui::sound::Action::PhonesMic(v) => volume::ask_phones_gain(v),
            };
        }
        settings::Action::ScreenOff(s) => return memory::change(|all| all.screen_off = s),
        settings::Action::Zone(z) => return memory::change(|s| s.zone = z as u8),
        settings::Action::Cast(c) => {
            allow_cast(c);
            return memory::change(|s| s.cast = c);
        }
        settings::Action::AskTime => return ip::ask_time(),
        // Prima si saluta la rete: il punto d'accesso non deve credere che ci siamo ancora.
        settings::Action::Restart => return send(Some(Command::Leave)),
        settings::Action::Language(l) => return memory::change(|s| s.language = l.code()),
        settings::Action::ConnectGamepad(id) => return send(Some(Command::ConnectGamepad(unpack(id)))),
        settings::Action::ForgetGamepad => return send(Some(Command::ForgetGamepad)),
        settings::Action::SearchBluetooth(on) => return send(Some(Command::SearchBluetooth(on))),
        // La schermata iniziale se la tiene per sé.
        settings::Action::Close | settings::Action::Launch(_) => return,
        settings::Action::Wifi(action) => action,
    };
    send(match action {
        Action::Close => return,
        Action::Rescan => Some(Command::Scan),
        Action::Connect { name, password } => Credentials::new(name, password).map(Command::Join),
        Action::Disconnect => Some(Command::Leave),
        Action::Forget { .. } => {
            memory::change(|s| s.network = None);
            Some(Command::Leave)
        }
    });
}

fn send(command: Option<Command>) {
    if !command.is_some_and(service::command) {
        log::warn!("comando alla rete non accettato");
    }
}

/// Oltre, un task che gira senza mai fermarsi è bloccato. Un'app che ha bisogno di calcolare più a lungo dovrà
/// dirlo (passo A4 del piano): per ora qui ci sono solo task del sistema.
const STUCK_US: u64 = 8_000_000;
/// Oltre, riavvia il chip da solo: nessuno è più in grado di farlo.
const MUTE_US: u64 = 12_000_000;
/// Chi resta in piedi tanto è guarito.
const HEALTHY_US: u64 = 60_000_000;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    fate::fall(info, Backtrace::capture().frames().iter().map(|f| f.program_counter()))
}

/// Controlla che tutti vadano avanti, e nutre il watchdog del chip.
fn guard(mut keeper: Keeper) -> ! {
    let mut watch = rt::watch(STUCK_US);
    let start = rt::now();
    let mut well = false;
    loop {
        keeper.feed();
        if let Some(name) = rt::stuck(&mut watch) {
            panic!("il task '{name}' gira da {} secondi senza mai fermarsi", STUCK_US / 1_000_000);
        }
        if !well && rt::now() - start > HEALTHY_US {
            well = true;
            fate::healthy();
        }
        rt::sleep(1_000_000);
    }
}

/// Un guasto fatto apposta, 20 secondi dopo l'avvio, o quanti ne dice `FAULT_AFTER` quando si compila.
#[cfg(feature = "fault")]
fn misbehave() -> ! {
    rt::sleep(option_env!("FAULT_AFTER").and_then(|s| s.parse().ok()).unwrap_or(20) * 1_000_000);
    info!("guasto: comincia");
    if cfg!(feature = "overflow-test") {
        #[inline(never)]
        #[allow(unconditional_recursion)]
        fn deeper(n: u32) -> u32 {
            let here = core::hint::black_box([n; 16]);
            deeper(n + 1) + here[n as usize % 16]
        }
        info!("guasto: {}", deeper(0));
    }
    if cfg!(any(feature = "lock-test", feature = "mute-test")) {
        critical_section::with(|_| loop {
            core::hint::spin_loop();
        })
    }
    if cfg!(feature = "hang-test") {
        loop {
            core::hint::spin_loop();
        }
    }
    panic!("errore fatto apposta");
}

/// Accendendosi, il chip radio chiede un picco di corrente. Con la luce all'80% una porta USB debole non regge, e il tablet
/// si spegne per un istante e riparte (misurato: 0,97 s dopo l'avvio, registri LP azzerati come all'accensione). Perciò la
/// luce resta bassa finché la radio non è partita, e poi sale durante l'apertura.
const CALM: core::ops::Range<u64> = 1_500_000..2_500_000;

/// La luce più alta quando la corrente arriva da un PC e la radio si accende o cerca le reti: con l'80% è caduta a 0,97 s
/// (accensione) e a 2,36 s (ricerca).
const PC_LIGHT: u8 = 35;
/// E mentre si entra in una rete: è il momento in cui la radio chiede di più.
const JOIN_LIGHT: u8 = 12;

/// Quanto chiede la radio adesso. Fuori dai picchi la luce è quella scelta anche dal PC: con la luce al 100% la posta si è
/// collegata a Gmail dal tablet attaccato al PC (17/12), e prima i menu restavano al 35% per niente.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Strain {
    Calm,
    /// Si accende, o cerca le reti.
    Busy,
    Joining,
}

fn strain() -> Strain {
    service::view(|v| match v.phase {
        // Fra un tentativo e l'altro la radio è ferma: se la rete salvata non c'è si riprova per sempre, e la luce
        // resterebbe bassa per sempre.
        _ if v.straining => Strain::Joining,
        Phase::Starting => Strain::Busy,
        _ if v.scanning => Strain::Busy,
        _ => Strain::Calm,
    })
}

/// La luce da dare, se quella voluta è `want`: con un alimentatore sempre quella, dal PC più bassa solo ai picchi della radio.
fn fed_light(want: u8, strain: Strain) -> u8 {
    if !rusty_bsp::pc::feeds_us() {
        return want;
    }
    match strain {
        Strain::Calm => want,
        Strain::Busy => want.min(PC_LIGHT),
        Strain::Joining => want.min(JOIN_LIGHT),
    }
}

/// La luce da dare `age` microsecondi dopo l'avvio, se quella voluta è `want`: la radio si sta accendendo.
fn calm_light(want: u8, age: u64) -> u8 {
    let risen = age.clamp(CALM.start, CALM.end) - CALM.start;
    fed_light(want, Strain::Busy).min(5 + (95 * risen / (CALM.end - CALM.start)) as u8)
}

#[main]
fn main() -> ! {
    let p = rusty_bsp::init();
    usb_log::init(p.USB_DEVICE, p.GPIO25, p.GPIO24);
    info!("rusty-thing, avvio per {:?}", esp_hal::system::reset_reason());
    let past = fate::begin();
    if past.fell {
        log::error!("ripartita dopo un errore, {} di fila, avvio {:?}: {}", past.falls, past.boot, fate::Reason);
    }
    if past.boot == Boot::Stop {
        // Cade anche con solo lo schermo: riprovare senza sosta scalda e basta. La luce è spenta.
        loop {
            esp_hal::interrupt::wait_for_interrupt();
        }
    }
    let careful = past.boot == Boot::Careful;
    let keeper = Keeper::new(Rtc::new(p.RTC_TIMER).rwdt, Duration::from_micros(MUTE_US));
    // L'orologio di `rt` non riparte da zero a ogni avvio.
    let born = rt::now();
    #[cfg(feature = "usb-boot")]
    programs::map();
    #[cfg(not(feature = "usb-boot"))]
    let journal = memory::open(p.FLASH);
    let mut light = Backlight::new(p.RMT, p.RMT_CH0, p.GPIO23);
    let (mut panel, mut psram) = panel::init(p.MIPI_DSI, p.VDMA_CH0, p.PSRAM, p.GPIO0);
    let bus = i2c::bus(p.I2C0, p.GPIO7, p.GPIO8);
    let touch = Gt911::new(bus, p.GPIO21, p.GPIO22);
    let shrink = Shrink::new(p.PPA, p.DMA2D_TX_CH2, p.DMA2D_RX_CH2);
    let stamp = Stamp::new(p.DMA2D_TX_CH1, p.DMA2D_RX_CH1, &shrink);
    rusty_bsp::jpeg::install(p.JPEG, p.DMA2D_TX_CH0, p.DMA2D_RX_CH0);
    let (camera, mut preview) = eye::new(bus, p.VDMA_CH1, shrink, stamp, &mut psram);
    // Il motore AES del chip (sigillo AES-GCM della trasmissione, fw/net/src/seal.rs): parte qui e non si ferma più.
    // Chi sigilla manda le operazioni alla sua coda; il canale 2 del DMA AXI è libero (0 e 1 sono delle corsie).
    #[cfg(any(feature = "cast", feature = "aes-test"))]
    {
        static AES: StaticCell<esp_hal::aes::dma::AesDmaBackend<'static>> = StaticCell::new();
        let aes = AES.init(esp_hal::aes::dma::AesDmaBackend::new(p.AES, p.DMA_AXI_CH2));
        // Senza interruzione: niente lavoro dell'AES sulla pila di un task interrotto, e il driver resta pronto.
        aes.set_polled(true);
        // Lasciare il motore iscritto per sempre: il motore è statico, la coda non lo perde mai.
        core::mem::forget(aes.start());
    }

    let mut lane = Lane::new(ROOM0.take(), MEM0.take(), p.DMA_AXI_CH0).expect("DMA del core 0");
    let mut other = Lane::new(ROOM1.take(), MEM1.take(), p.DMA_AXI_CH1).expect("DMA del core 1");

    let rooms = [lane.room() as *mut Room, other.room()];
    rt::start(PRIO_SCREEN);
    let fast = rt::spare(MAIN_STACK);
    let mut cpu = CpuControl::new(p.CPU_CTRL);
    let _core1 = cpu.start_app_core(BOOT1.take(), || rt::run_second_core()).expect("secondo core");
    rt::spawn("log", PRIO_LOG, Cpu::ProCpu, LOG.take(), || rt::block_on(usb_log::pump()));
    rt::spawn("guardia", PRIO_GUARD, Cpu::ProCpu, GUARD.take(), move || guard(keeper));
    let helper = rt::spawn("aiuto", PRIO_SCREEN, Cpu::AppCpu, HELPER.take(), || gfx::worker(other, app::second));
    service::notify(Task::current());
    let storage = STORAGE.take();
    let space = psram.split_off_mut(..storage::SPACE).expect("PSRAM finita");
    #[cfg(feature = "samples")]
    {
        // Un multiplo di 128 byte: chi viene dopo resta allineato alla riga di cache, come il suono vuole.
        let room = psram.split_off_mut(..256 * 1024).expect("PSRAM finita");
        assert!(room.as_ptr().align_offset(4) == 0);
        // SAFETY: PSRAM appena tolta dal resto, allineata alle parole, data per sempre al profilatore.
        rt::samples::give(unsafe { core::slice::from_raw_parts_mut(room.as_mut_ptr().cast::<core::sync::atomic::AtomicU32>(), room.len() / 4) });
    }
    let halves = psram.split_off_mut(..2 * catalog::HALF).and_then(|m| m.try_into().ok()).expect("PSRAM finita");
    let halves = catalog::Halves::new(halves);
    lampo::spawn(psram.split_off_mut(..lampo::LIT_BYTES).expect("PSRAM finita"));
    let trip = trip::Trip::new(psram.split_off_mut(..trip::ROOM).expect("PSRAM finita"));
    let wires = psram.split_off_mut(..rusty_net::sockets::MEMORY).expect("PSRAM finita");
    let vault = psram.split_off_mut(..memory::ROOM.next_multiple_of(128)).expect("PSRAM finita");
    abbina::give(psram.split_off_mut(..abbina::MEMORY.next_multiple_of(128)).expect("PSRAM finita"));
    #[cfg(feature = "h264-test")]
    let cast_memory = psram.split_off_mut(..cast_test::ROOM.next_multiple_of(128)).expect("PSRAM finita");
    #[cfg(feature = "aes-test")]
    let aes_memory = psram.split_off_mut(..aes_test::MEMORY).expect("PSRAM finita");
    #[cfg(feature = "cast")]
    let encoder_memory = {
        rusty_net::cast::give_memory(psram.split_off_mut(..rusty_net::cast::MEMORY.next_multiple_of(128)).expect("PSRAM finita"));
        psram.split_off_mut(..cast::ROOM.next_multiple_of(128)).expect("PSRAM finita")
    };
    let sound_memory = psram.split_off_mut(..sound::MEMORY.next_multiple_of(128)).expect("PSRAM finita");
    #[cfg(feature = "scarica")]
    let dump_room = psram.split_off_mut(..rusty_abi::file::MOST as usize).expect("PSRAM finita");
    #[cfg(feature = "cuffie")]
    cuffie::give_memory(psram.split_off_mut(..cuffie::MEMORY).expect("PSRAM finita"));
    #[cfg(feature = "cassa-test")]
    let loop_memory = psram.split_off_mut(..128 * 1024).expect("PSRAM finita");
    memory::give(vault);
    let screen = Task::current();
    // Il driver del controller si crea dentro il task: le sue interruzioni sono del core che lo usa.
    // Dopo troppi errori di fila si parte senza radio, microSD e camera: almeno lo schermo risponde.
    if !careful {
        rt::spawn("rete", PRIO_NET, Cpu::AppCpu, NET.take(), move || {
            static HOST: StaticCell<SdHostController> = StaticCell::new();
            let host: &'static SdHostController = HOST.init(SdHostController::new(p.SDHOST, Config::default()).expect("controller SDIO"));
            // La microSD è sull'altro slot dello stesso controller. Si prepara qui, prima che la radio parli.
            let card = host
                .slot::<0>(SlotConfig::default())
                .expect("slot 0")
                .with_clk(p.GPIO43)
                .with_cmd(p.GPIO44)
                .with_data0(p.GPIO39)
                .with_data1(p.GPIO40)
                .with_data2(p.GPIO41)
                .with_data3(p.GPIO42)
                .into_async();
            let slot = host
                .slot::<1>(SlotConfig::default())
                .expect("slot 1")
                .with_clk(p.GPIO18)
                .with_cmd(p.GPIO19)
                .with_data0(p.GPIO14)
                .with_data1(p.GPIO15)
                .with_data2(p.GPIO16)
                .with_data3(p.GPIO17)
                .into_async();
            let card = Sd::new(card, rusty_net::turns::give_way);
            rt::spawn("archivio", PRIO_STORE, Cpu::AppCpu, STORE.take(), move || storage::run(card, screen, space, halves));
            service::run(slot, Output::new(p.GPIO54, Level::High, OutputConfig::default()), storage, wires, memory::remember, memory::remember_gamepad)
        });
    }
    // Dalla microSD: le legge il suo task, appena partito.
    #[cfg(feature = "usb-boot")]
    let journal = memory::open(p.FLASH);
    if let Some(journal) = journal {
        rt::spawn("memoria", PRIO_MEMORY, Cpu::ProCpu, MEMORY.take(), move || memory::run(journal));
    }
    let screen = Task::current();
    if !careful {
        rt::spawn("camera", PRIO_CAMERA, Cpu::ProCpu, CAMERA.take(), move || camera::run(camera, screen));
    }
    let settings = memory::current();
    volume::load(&settings.sound);
    if let Some(n) = settings.network
        && let Some(known) = Credentials::new(n.name.get(), n.password.get())
    {
        service::command(Command::Rejoin(known));
    }
    service::command(Command::Scan);
    if let Some(g) = &settings.gamepad {
        service::command(Command::AwaitGamepad(Bond::from_bytes(g)));
    }
    match touch {
        Ok(touch) => {
            let screen = Task::current();
            rt::spawn("touch", PRIO_TOUCH, Cpu::ProCpu, TOUCH.take(), move || touch_task(touch, screen));
        }
        Err(e) => log::error!("touch assente: {e:?}"),
    }

    #[cfg(feature = "fault")]
    {
        static BAD: ConstStaticCell<Stack<4096>> = ConstStaticCell::new(Stack::new());
        let core = if cfg!(feature = "mute-test") { Cpu::ProCpu } else { Cpu::AppCpu };
        rt::spawn("guasto", 5, core, BAD.take(), || misbehave());
    }

    #[cfg(feature = "latency-test")]
    for (i, core) in [Cpu::ProCpu, Cpu::AppCpu].into_iter().enumerate() {
        static STACKS: [ConstStaticCell<Stack<3072>>; 2] = [const { ConstStaticCell::new(Stack::new()) }; 2];
        rt::spawn("sonda", 30, core, STACKS[i].take(), move || latency(i));
    }

    // Sul core 0, come touch e camera: il bus I2C del codec ha le sue interruzioni lì.
    let sound_parts = {
        let unit = TdmUnitConfig::new_tdm_philips()
            .with_sample_rate(Rate::from_hz(rusty_audio::RATE))
            .with_channels(Channels::STEREO)
            .with_data_format(DataFormat::Data16Channel16);
        // Il ricevitore usa BCK e WS del trasmettitore (TRM, I2S_SIG_LOOPBACK): con un clock suo leggeva il codec 2
        // colpi fuori fase (misurato con `cassa-test`). Il trasmettitore non cambia.
        let i2s = I2s::new(
            p.I2S0,
            p.DMA_CH0,
            TdmConfig::new_tdm_philips().with_tx_config(unit).with_rx_config(unit).with_signal_loopback(true),
        )
            .expect("I2S del suono")
            .with_mclk(p.GPIO13);
        sound::Parts {
            tx: i2s.i2s_tx.with_bclk(p.GPIO12).with_ws(p.GPIO10).with_dout(p.GPIO9).build(),
            amp: Output::new(p.GPIO11, Level::Low, OutputConfig::default()),
            bus,
            rx: i2s.i2s_rx.with_din(p.GPIO48).build(),
            #[cfg(feature = "cassa-test")]
            loop_memory,
        }
    };
    rt::spawn("suono", PRIO_SOUND, Cpu::ProCpu, SOUND.take(), move || sound::run(sound_memory, sound_parts));

    #[cfg(feature = "cuffie")]
    {
        // La future del driver sta sulla pila, i pacchetti in PSRAM (cuffie::Work): 4,9 KB nel calcolo di tools/stacks.py.
        // 7 KB e non 8: con 8 la RAM interna sforava il limite di tools/sdimage.py e il sistema non si caricava più.
        static PHONES: ConstStaticCell<Stack<{ 7 * 1024 }>> = ConstStaticCell::new(Stack::new());
        let usb = p.USB_HS;
        // Sul core 0 col suono: il driver lega l'interruzione dell'USB al core che lo crea, dentro il task.
        rt::spawn("cuffie", PRIO_PHONES, Cpu::ProCpu, PHONES.take(), move || cuffie::serve(usb));
    }

    #[cfg(feature = "cast")]
    {
        // Ne usa 0,9 KB (tools/stacks.py): il resto è RAM interna per le app.
        static CAST: ConstStaticCell<Stack<3072>> = ConstStaticCell::new(Stack::new());
        rt::spawn("trasmissione", PRIO_CAST, Cpu::ProCpu, CAST.take(), move || cast::run(encoder_memory));
    }

    #[cfg(feature = "aes-test")]
    {
        static AES_STACK: ConstStaticCell<Stack<8192>> = ConstStaticCell::new(Stack::new());
        rt::spawn("aes", PRIO_LOG, Cpu::AppCpu, AES_STACK.take(), move || {
            aes_test::run(aes_memory);
            loop {
                rt::sleep(1_000_000);
            }
        });
    }

    #[cfg(feature = "h264-test")]
    {
        static CAST: ConstStaticCell<Stack<8192>> = ConstStaticCell::new(Stack::new());
        let screen = panel.frames();
        rt::spawn("h264", PRIO_LOG, Cpu::ProCpu, CAST.take(), move || cast_test::run(cast_memory, screen));
    }

    #[cfg(any(feature = "touch-test", feature = "camera-test", feature = "app-test", feature = "lampo-test", feature = "film-test"))]
    {
        // Usa meno di 0,5 KB (tools/stacks.py): 3 KB lasciano la RAM interna alle app anche col motore AES.
        static ROBOT: ConstStaticCell<Stack<3072>> = ConstStaticCell::new(Stack::new());
        let screen = Task::current();
        rt::spawn("robot", PRIO_TOUCH, Cpu::AppCpu, ROBOT.take(), move || robot(screen));
    }

    // Ogni 25 secondi esce dalla rete con ordine e rientra: gli ingressi non riescono tutti uguali.
    #[cfg(feature = "speed-test")]
    if let Some(n) = settings.network {
        static AGAIN: ConstStaticCell<Stack<4096>> = ConstStaticCell::new(Stack::new());
        rt::spawn("rientro", PRIO_LOG, Cpu::ProCpu, AGAIN.take(), move || {
            for turn in 0u32.. {
                while !service::view(|v| matches!(v.phase, Phase::Online { .. })) {
                    rt::sleep(100_000);
                }
                info!("rientro: ingresso {turn} pronto");
                // Un ingresso con la microSD ferma e uno con la microSD al massimo, per confrontarli.
                #[cfg(feature = "sd-test")]
                storage::PAUSED.store(turn % 2 == 0, core::sync::atomic::Ordering::Relaxed);
                rt::sleep(25_000_000);
                if let Some(known) = Credentials::new(n.name.get(), n.password.get()) {
                    service::command(Command::Rejoin(known));
                }
                rt::sleep(500_000);
            }
            unreachable!()
        });
    }

    let (width, _) = panel.size();
    let screen = SCREEN.take();
    let left_out = screen.set_items(&SYSTEM);
    screen.set_programs(&PROGRAM_IDS);
    if left_out > 0 {
        log::error!("{left_out} app con la scheda illeggibile");
    }
    screen.settings.set(Lang::from_code(settings.language), settings.brightness, settings.screen_off);
    screen.settings.set_zone(rusty_time::Zone::from_number(settings.zone));
    screen.settings.set_cast(settings.cast);
    allow_cast(settings.cast);
    screen.settings.set_fell(past.fell);
    screen.settings.set_look(Look::from_bytes(settings.look));
    let revision = chip_revision();
    screen.settings.set_info(Info {
        version: env!("CARGO_PKG_VERSION"),
        processor: "ESP32-P4",
        revision: (revision.major, revision.minor),
        mhz: cpu_clock().as_mhz() as u16,
        flash: rusty_bsp::FLASH_MB,
        psram: rusty_bsp::PSRAM_MB,
    });
    let mut buffers = Buffers::<{ panel::BUFFERS }>::new();
    let mut seen = None;
    let mut stored = 0;
    let mut heard = service::nearby_revision();
    let mut hearing = false;
    let mut report = Report::default();
    let mut answered = 0;
    // L'apertura non fa aspettare nessuno: radio, rete e impostazioni lavorano intanto. Un tocco la salta.
    // Sta nella PSRAM, e finita l'apertura non occupa più niente: la RAM interna è per le app.
    let (_, room, _) = {
        // SAFETY: `MaybeUninit` accetta qualunque contenuto, e `align_to_mut` pensa all'allineamento.
        unsafe { psram.align_to_mut::<MaybeUninit<Splash>>() }
    };
    let splash = room.first_mut().expect("PSRAM finita").write(Splash::new());
    while splash.advance(rt::now()) && (rt::now() - born < CALM.end || fingers_now().count == 0) {
        let bands = buffers.plan(splash.take_dirty(), panel.back_index());
        if !bands.is_empty() {
            let t = rt::now();
            gfx::compose(&Opening(splash), panel.back_buffer(), width, bands.iter(), &mut lane, Some(helper));
            let painted = rt::now();
            if panel.present().is_err() || rt::block_on_until(panel.shown(), rt::now() + 100_000).is_none() {
                log::error!("il DMA del display non avanza");
            }
            report.frame(bands.len(), painted - t, rt::now() - painted, None);
            // La luce si accende quando il primo quadro è già a schermo.
            light.set(calm_light(screen.settings.brightness(), rt::now() - born));
        }
        // A ogni quadro del pannello, o al prossimo fotogramma se è più lontano.
        rt::park_until(splash.next().max(rt::now() + 1_000));
    }
    #[cfg(feature = "app-test")]
    let guest = psram.split_off_mut(..512 * 1024).expect("PSRAM finita");
    #[cfg(feature = "usb-boot")]
    let psram = big_programs_to_apps(psram);
    // L'apertura è finita: tutta la PSRAM che avanza è delle app.
    let mut hall = app::Hall::new(psram, fast, rooms);
    let mut idle = Idle::new(None, rt::now());
    #[cfg(feature = "carico")]
    {
        // La camera per il banco della microSD (`BANCO`): quanto la rallenta mentre lavora.
        let quota = rusty_bundle::Quota { stack: 24, helper: 24, memory: 2 << 10, card: true, camera: true, mic: false, net: false };
        trip.start(rusty_bundle::Launch { id: "rusty.carico", quota, place: "", file: "" });
        let (_, note, baton) = trip.now();
        let stage = app::Stage {
            panel: &mut panel,
            light: &mut light,
            idle: &mut idle,
            brightness: 60,
            language: 0,
            opener: &|_| None,
            baton,
            preview: None,
            look: Default::default(),
        };
        info!("carico: {:?}", hall.open("rusty.carico", program!("carico"), quota, stage, note, &mut lane, helper));
    }
    #[cfg(feature = "rec-test")]
    {
        let quota = rusty_bundle::Quota { stack: 24, helper: 24, memory: 4 << 10, card: true, camera: false, mic: true, net: false };
        trip.start(rusty_bundle::Launch { id: "voice", quota, place: "", file: "" });
        let (_, note, baton) = trip.now();
        let stage = app::Stage { panel: &mut panel, light: &mut light, idle: &mut idle, brightness: 60, language: 0, opener: &|_| None, baton, preview: None, look: Default::default() };
        info!("registratore: {:?}", hall.open("voice", program!("voice"), quota, stage, note, &mut lane, helper));
    }
    #[cfg(feature = "cinema-test")]
    {
        rt::sleep(20_000_000);
        video_check(&mut panel);
        {
            let quota = rusty_bundle::Quota { stack: 24, helper: 24, memory: 16 << 10, card: false, camera: false, mic: false, net: false };
            trip.start(rusty_bundle::Launch { id: "cinema", quota, place: "", file: "" });
            let (_, note, baton) = trip.now();
            let stage = app::Stage { panel: &mut panel, light: &mut light, idle: &mut idle, brightness: 60, language: 0, opener: &|_| None, baton, preview: None, look: Default::default() };
            info!("cinema: {:?}", hall.open("cinema", program!("cinema"), quota, stage, note, &mut lane, helper));
        }
    }
    #[cfg(feature = "scarica")]
    {
        rt::sleep(12_000_000);
        files::dump_videos(dump_room);
    }
    #[cfg(feature = "film-test")]
    {
        rt::sleep(12_000_000);
        let ours = |id: &str| *PROGRAMS.iter().find(|p| p.0 == id).unwrap();
        let programs = [("reel", program!("reel")), ours("rusty.foto.photo"), ours("rusty.foto.video")];
        let launch = Launch { id: "reel", quota: rusty_bundle::Quota { stack: 24, helper: 24, memory: 512, card: true, camera: false, mic: false, net: false }, place: "", file: "" };
        let mut hosts = Hosts { hall: &mut hall, trip: &mut *trip, panel: &mut panel, light: &mut light, idle: &mut idle, lane: &mut lane, helper, preview: &mut preview };
        info!("film: proiezione finita, {:?}", hosts.travel(launch, &programs, screen));
    }
    #[cfg(feature = "app-test")]
    {
        // Un'app installata copiandone la cartella: la si trova, apre un file per conto di un'altra, e si torna indietro.
        {
            let relay = [("relay", program!("relay"))];
            let launch = Launch { id: relay[0].0, quota: rusty_bundle::Quota { stack: 24, helper: 24, memory: 4 << 10, card: true, camera: false, mic: false, net: false }, place: "", file: "" };
            let mut hosts = Hosts { hall: &mut hall, trip: &mut *trip, panel: &mut panel, light: &mut light, idle: &mut idle, lane: &mut lane, helper, preview: &mut preview };
            info!("prova: prepara, {:?}", hosts.travel(launch, &relay, screen));
            // Grande come un'app vera, per misurare quanto ci mette ad aprirsi.
            let wrote = program!("guest").read(|program| files::store("1/rusty-prova/App/ospite.app/bin/app", program, &mut guest[..]));
            info!("prova: programma da {} KB scritto, {wrote:?}", guest.len() / 1024);
            until(screen, true);
            info!("prova: andata e ritorno, {:?}", hosts.travel(launch, &relay, screen));
            until(screen, false);
        }
        let mut open = |(name, program): (&'static str, Program), card: bool, memory: u32| {
            let stack = match name { "wires" => 40, "letters" => 48, "pages" | "words" | "sheets" | "slides" => 64, _ => 24 };
            let quota = rusty_bundle::Quota { stack, helper: stack, memory, card, camera: false, mic: false, net: name == "wires" || card };
            trip.start(rusty_bundle::Launch { id: name, quota, place: "", file: "" });
            let (_, note, baton) = trip.now();
            let stage = app::Stage { panel: &mut panel, light: &mut light, idle: &mut idle, brightness: 60, language: 0, opener: &|_| None, baton, preview: None, look: Default::default() };
            let end = hall.open(name, program, quota, stage, note, &mut lane, helper);
            // Il registro ha 4 KB, e li scrive chi resta indietro.
            rt::sleep(20_000);
            end
        };
        macro_rules! go_with {
            ($p:literal, $card:expr) => {
                open(($p, program!($p)), $card, 12 << 10)
            };
        }
        macro_rules! go {
            ($p:literal) => {
                go_with!($p, false)
            };
        }
        info!("prova: foto, {:?}", open(("photos", program!("photos")), false, 14 << 10));
        info!("prova: PDF, {:?}", open(("pages", program!("pages")), false, 14 << 10));
        info!("prova: documenti, {:?}", open(("words", program!("words")), false, 20 << 10));
        info!("prova: fogli, {:?}", open(("sheets", program!("sheets")), false, 20 << 10));
        info!("prova: presentazioni, {:?}", open(("slides", program!("slides")), false, 20 << 10));
        info!("prova: posta, {:?}", go!("letters"));
        // Un gesto per apertura, dai due core: solo il primo di ogni giro è lecito. Vedi `jail.rs`.
        const TRIALS: u32 = 30;
        let wrong = (0..2 * TRIALS).filter(|n| matches!(open(("jail", program!("jail")), false, (8 << 10) + n * 64), Ok(app::End::Well)) != (n % TRIALS == 0)).count();
        info!("prova: divieti, {wrong} risposte sbagliate su {}", 2 * TRIALS);
        // Le app che non finiscono mai le chiude lui, all'ora scritta qui.
        static KILL_AT: Mutex<Cell<u64>> = Mutex::new(Cell::new(u64::MAX));
        static KILLER: ConstStaticCell<Stack<3072>> = ConstStaticCell::new(Stack::new());
        rt::spawn("boia", PRIO_TOUCH, Cpu::AppCpu, KILLER.take(), || {
            loop {
                if critical_section::with(|cs| KILL_AT.borrow(cs).get()) <= rt::now() {
                    critical_section::with(|cs| KILL_AT.borrow(cs).set(u64::MAX));
                    rt::user::kill();
                }
                rt::sleep(1_000);
            }
        });
        let kill_after = |us: u64| critical_section::with(|cs| KILL_AT.borrow(cs).set(rt::now() + us));
        // Chiusa mentre il chip scrive nella sua memoria.
        for n in 0..6 {
            kill_after(200_000 + n * 71_000);
            info!("prova: foto, chiusa a metà, {:?}", open(("photos", program!("photos")), false, 14 << 10));
        }
        let t = rt::now();
        let good = (0..100).filter(|_| matches!(go!("quick"), Ok(app::End::Well))).count();
        info!("prova: {good} aperture buone su 100, in {} ms", (rt::now() - t) / 1000);
        info!("prova: sbaglia il secondo filo, {:?}", go!("fall"));
        info!("prova: dice bugie, {:?}", go!("rude"));
        info!("prova: dice bugie sui file, {:?}", go_with!("rude", true));
        info!("prova: file, {:?}", go_with!("papers", true));
        info!("prova: album, {:?}", go_with!("album", true));
        // Ogni volta in un punto diverso del lavoro.
        for n in 0..8 {
            kill_after(400_000 + n * 37_000);
            info!("prova: file, chiusa a metà, {:?}", go_with!("reader", true));
        }
        info!("prova: file, e rimette in ordine, {:?}", go_with!("papers", true));
        // Due volte: la seconda ritrova ciò che ha affidato la prima.
        for _ in 0..2 {
            info!("prova: rete, {:?}", go!("wires"));
        }
        for n in 0..4 {
            kill_after(300_000 + n * 170_000);
            info!("prova: rete, chiusa a metà, {:?}", go!("wires"));
        }
        kill_after(21_000_000);
        info!("prova: scene, {:?}", go!("scenes"));
        kill_after(1_000_000);
        info!("prova: si blocca, {:?}", go!("stuck"));
        info!("prova: dopo, {:?}; liberi {} byte", go!("quick"), hall.free());
        report = Report::default();
        screen.invalidate();
    }
    let mut lit = Light::Full;
    // La luce data, se è meno di quella chiesta: per dirlo nel registro solo quando cambia.
    let mut held_light = None;
    let mut restart = None;
    let mut ear = sound::Ear::default();
    let mut pictures = preview.count();
    flush_fingers();
    screen.enter(&fingers_now());
    report.print();
    abbina::load();
    loop {
        let revision = service::view(|v| v.revision);
        if seen.replace(revision) != Some(revision) {
            refresh(&mut screen.settings);
        }
        let revision = service::nearby_revision();
        if core::mem::replace(&mut heard, revision) != revision {
            refresh_nearby(&mut screen.settings);
        }
        let unix = ip::clock();
        let zone = memory::zone();
        screen.set_clock(unix.map(|t| zone.local(t)));
        // Quando ha risposto internet, sull'orologio di adesso.
        let synced = ip::synced().zip(unix).map(|(at, now)| now - (rt::now() - at) as i64);
        screen.settings.set_time(unix, synced);
        volume::apply(bus);
        screen.settings.set_sound(rusty_ui::sound::State {
            phones: volume::phones().map(|p| rusty_ui::sound::Phones { name: p.name, name_len: p.name_len, output: p.output, volume: p.volume, mic: p.mic, gain: p.gain }),
            speaker: volume::speaker(),
            muted: volume::muted(),
            clicks: volume::clicks(),
            mic_step: volume::mic(),
            level: mic::level(),
        });
        // La pagina del suono ascolta, per la barra del livello: il microfono si accende solo finché è aperta.
        let listening = screen.listening() && lit != Light::Off;
        if core::mem::replace(&mut hearing, listening) != listening {
            mic::want(listening);
        }
        let pad = service::gamepad();
        screen.settings.bluetooth.set_pad(pad);
        let ((fingers, at), queued) = take_fingers();
        idle.limit = Some(screen.settings.screen_off()).filter(|&s| s != settings::NEVER).map(|s| s as u64 * 1_000_000);
        let (fingers, light_now) = idle.step(&fingers, &pad, rt::now());
        let before = core::mem::replace(&mut lit, light_now);
        if lit == Light::Off {
            // Al buio non si disegna niente: ciò che cambia resta segnato per quando si riaccende.
            light.set(0);
            camera::want(None);
            storage::watch(false, false);
            if before != Light::Off {
                info!("schermo: spento");
            }
            rt::park_until(report.next());
            report.print();
            continue;
        }
        screen.settings.set_minutes(((rt::now() - born) / 60_000_000) as u32);
        // I tocchi del passo prima: quelli di adesso li scrive il prossimo.
        for tap in screen.take_taps().into_iter().flatten() {
            info!("home: {tap:?}");
        }
        #[cfg(feature = "lampo-test")]
        critical_section::with(|cs| {
            let aim = AIM.borrow(cs);
            if let Some((id, None)) = aim.get() {
                let world = match id.split('.').nth(1) {
                    Some("games") => "Giochi",
                    Some("office") => "Ufficio",
                    Some("foto") => "Foto",
                    Some("youtube") => "YouTube",
                    Some("house") => "Home Assistant",
                    _ => "SD",
                };
                aim.set(Some((id, screen.aim(world, id))));
            }
        });
        // Il riquadro dell'abbinamento sta sopra a tutto, e finché c'è i tocchi sono suoi.
        abbina::keep();
        abbina::sync(&mut panel);
        let fingers = if abbina::touch(&mut panel, &fingers) { TouchState::default() } else { fingers };
        if let Some(action) = screen.handle(&fingers, rt::now()) {
            match action {
                settings::Action::Restart => restart = Some(rt::now() + RESTART_US),
                settings::Action::Launch(first) => {
                    camera::want(None);
                    storage::watch(false, false);
                    // Subito un segno del tocco, sopra all'ultimo quadro della home, finché l'app non mostra il suo.
                    if let Some(icon) = screen.launched_from()
                        && rt::block_on_until(panel.shown(), rt::now() + 100_000).is_some()
                    {
                        lampo::start(&mut panel, &mut lane, icon);
                    }
                    let mut hosts = Hosts { hall: &mut hall, trip: &mut *trip, panel: &mut panel, light: &mut light, idle: &mut idle, lane: &mut lane, helper, preview: &mut preview };
                    let (id, fell) = hosts.travel(first, PROGRAMS, screen);
                    lampo::stop(true);
                    flush_fingers();
                    screen.returned(id, fell, &fingers_now());
                    report = Report::default();
                    ear.forget();
                    continue;
                }
                _ => {}
            }
            obey(action);
        }
        let (online, failed) = service::view(|v| (matches!(v.phase, Phase::Online { .. }), matches!(v.phase, Phase::Failed(service::Failure::WrongPassword))));
        ear.hear(online, failed, screen.settings.bluetooth.connected());
        // Se la microSD non prende le impostazioni non si resta qui per sempre.
        if restart.is_some_and(|t| rt::now() >= t && (!memory::pending() || rt::now() >= t + 4_000_000)) {
            light.set(0);
            software_reset();
        }
        // L'immagine della camera non passa dal compositore: va sopra alle fasce, in ogni quadro mostrato.
        let window = screen.preview();
        camera::want(window.map(|_| screen.settings.look()));
        storage::watch(screen.shows_storage(), true);
        catalog::take(screen);
        let revision = storage::revision();
        if core::mem::replace(&mut stored, revision) != revision {
            screen.settings.set_storage(storage::state());
        }
        let state = camera::state();
        screen.settings.set_camera(state);
        let window = window.filter(|_| matches!(state, State::Live { .. }));
        let fresh = core::mem::replace(&mut pictures, preview.count()) != pictures && window.is_some();
        let mut bands = buffers.plan(screen.take_dirty(), panel.back_index());
        if fresh {
            bands.add(buffers.catch_up(panel.back_index()));
        }
        let shown = !bands.is_empty() || fresh;
        if shown {
            let t = rt::now();
            if !bands.is_empty() {
                gfx::compose(&Page(screen), panel.back_buffer(), width, bands.iter(), &mut lane, Some(helper));
            }
            let mut painted = rt::now();
            if let Some(r) = window {
                let put = preview.put(panel.back_buffer(), width, (r.x as usize, r.y as usize));
                if !matches!(rt::block_on_until(put, painted + 50_000), Some(Ok(_))) {
                    log::error!("camera: l'anteprima non arriva allo schermo");
                }
                report.picture(rt::now() - painted);
                painted = rt::now();
            }
            abbina::before_present(&mut panel);
            if panel.present().is_err() {
                log::error!("il DMA del display non avanza");
            }
            abbina::after_present(&mut panel);
            report.frame(bands.len(), painted - t, rt::now() - painted, (at > answered).then(|| rt::now() - at));
            answered = at;
            if rt::block_on_until(panel.shown(), rt::now() + 100_000).is_none() {
                log::error!("il DMA del display non avanza");
            }
        }
        // Dopo il quadro, così riaccendendosi non si vede quello vecchio.
        let (asked, strain) = (screen.settings.brightness(), strain());
        let want = fed_light(asked, strain);
        let held = (want < asked).then_some(want);
        if core::mem::replace(&mut held_light, held) != held {
            match held {
                Some(given) => info!("luce: chiesta {asked}%, data {given}% (corrente dal PC, {})", if strain == Strain::Joining { "si entra in rete" } else { "la radio si accende o cerca" }),
                None => info!("luce: {asked}%, come chiesta"),
            }
        }
        light.set(match lit {
            Light::Dim => want.div_ceil(4),
            _ => want,
        });
        if before == Light::Off {
            info!("schermo: riacceso {} us dopo il tocco", rt::now().saturating_sub(at));
        }
        if shown || queued {
            // Il quadro ha già dato il passo; o ci sono altri tocchi da leggere subito.
        } else if screen.animating() || restart.is_some() {
            rt::sleep(FRAME_US);
        } else {
            // Niente da fare finché il dito o la rete non svegliano questo task, o non cambia il minuto;
            // ogni tanto due conti.
            answered = at;
            let minute = unix.map_or(u64::MAX, |at| rt::now() + (60_000_000 - at.rem_euclid(60_000_000)) as u64);
            rt::park_until(report.next().min(minute).min(idle.deadline(rt::now()).unwrap_or(u64::MAX)));
        }
        report.print();
    }
}

/// Quanto costa lo schermo: una riga sul log ogni dieci secondi.
#[derive(Default)]
struct Report {
    next: u64,
    frames: u32,
    bands: usize,
    paint: u64,
    worst: u64,
    show: u64,
    reply: u64,
    /// Quadri con l'anteprima della camera, e quanto ci ha messo al massimo ad arrivarci.
    pictures: (u32, u64),
}

impl Report {
    const EVERY: u64 = 10_000_000;

    fn next(&self) -> u64 {
        self.next
    }

    /// `reply`: dal dito al quadro consegnato al pannello, se questo quadro risponde a un tocco.
    fn frame(&mut self, bands: usize, paint: u64, show: u64, reply: Option<u64>) {
        self.frames += 1;
        self.bands += bands;
        self.paint += paint;
        self.worst = self.worst.max(paint);
        self.show = self.show.max(show);
        self.reply = self.reply.max(reply.unwrap_or(0));
    }

    fn picture(&mut self, took: u64) {
        self.pictures = (self.pictures.0 + 1, self.pictures.1.max(took));
    }

    fn print(&mut self) {
        if rt::now() < self.next {
            return;
        }
        info!(
            "schermo: {} quadri, {} fasce, composizione {} us in tutto e {} al massimo, consegna {} us al massimo, risposta al dito {} us al massimo",
            self.frames, self.bands, self.paint, self.worst, self.show, self.reply
        );
        if self.pictures.0 > 0 {
            info!("  anteprima: {} quadri, copia {} us al massimo", self.pictures.0, self.pictures.1);
        }
        rt::usage(|u| info!("  {:>8} core {}: {:>9} us, pila libera {:?}", u.name, u.core, u.micros, u.stack_free));
        if let Some(now) = ip::clock() {
            let t = memory::zone().local(now);
            info!("  ora da internet: {:02}/{:02}/{} {:02}:{:02}:{:02}", t.day, t.month, t.year, t.hour, t.minute, t.second);
        }
        *self = Self { next: rt::now() + Self::EVERY, ..Self::default() };
    }
}

/// Il PPA legge davvero i quadri dei video come dice `rusty_abi::video`: quattro strisce di colori noti, rosso, verde, blu
/// e bianco, messe nel framebuffer e rilette dalla CPU. Nel registro i colori attesi (BT.601, gamma ridotta) e quelli
/// avuti, e quanto ci mette il PPA per un quadro a 360p ingrandito a 1000 × 562.
#[cfg(feature = "cinema-test")]
fn video_check(panel: &mut rusty_bsp::panel::Panel) {
    use rusty_bsp::pixels::{self, Colors, Frame};
    use rusty_hal::{Display, SCREEN_H, SCREEN_W};
    const W: usize = 64;
    const H: usize = 32;
    #[repr(C, align(128))]
    struct Source([u8; W * 3 / 2 * H]);
    static mut SOURCE: Source = Source([0; W * 3 / 2 * H]);
    // Y, U, V di rosso, verde, blu e bianco puri (BT.601, 16..235).
    const COLORS: [(u8, u8, u8); 4] = [(81, 90, 240), (145, 54, 34), (41, 240, 110), (235, 128, 128)];
    // SAFETY: solo questa funzione la tocca, e una volta sola.
    let src = unsafe { &mut (*(&raw mut SOURCE)).0 };
    for (r, line) in src.chunks_exact_mut(W * 3 / 2).enumerate() {
        for (k, px) in line.chunks_exact_mut(3).enumerate() {
            let (y, u, v) = COLORS[k * 2 / 16];
            px.copy_from_slice(&[if r % 2 == 0 { u } else { v }, y, y]);
        }
    }
    esp_hal::dma::aligned::DmaAlignedRef::new(&src[..]).expect("righe intere").writeback();
    let screen = panel.back_buffer();
    let frame = Frame { at: src.as_ptr(), width: W, height: H, crop: [0, 0, W, H] };
    // SAFETY: memoria statica e framebuffer dietro, che nessuno tocca finché si aspetta qui.
    let job = unsafe { pixels::enlarge(frame, screen.as_mut_ptr(), SCREEN_W, SCREEN_H, (0, 0), (16, 16), Colors::default()) };
    let done = rt::block_on_until(async { job.await.ok()?.end().await.ok() }, rt::now() + 100_000);
    let rows = &mut screen[..SCREEN_W * H];
    // SAFETY: righe intere dello schermo, multipli di 128 byte: le ha scritte il PPA.
    rusty_bsp::cache::discard(unsafe { core::slice::from_raw_parts_mut(rows.as_mut_ptr().cast::<u8>(), rows.len() * 2) });
    for (k, &(y, u, v)) in COLORS.iter().enumerate() {
        let (c, d, e) = (298 * (y as i32 - 16), u as i32 - 128, v as i32 - 128);
        let ch = |x: i32| ((x + 128) >> 8).clamp(0, 255);
        let want = (ch(c + 409 * e), ch(c - 100 * d - 208 * e), ch(c + 516 * d));
        let got = rows[(H / 2) * SCREEN_W + k * 16 + 8];
        info!(
            "video: colore {k}: atteso {:?}, avuto ({}, {}, {}) [{:#06x}]",
            want,
            (got >> 11) << 3,
            (got >> 5 & 63) << 2,
            (got & 31) << 3,
            got
        );
    }
    info!("video: prova PPA {}", if done.is_some() { "finita" } else { "NON finita" });
}

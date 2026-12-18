//! Il task della camera: accesa solo mentre qualcuno la guarda.
//!
//! Dorme quasi sempre: un avviso a fine quadro, uno a riduzione finita, e quattro volte al secondo i
//! conti di luce e bianco. Il resto lo fa l'hardware.

use core::cell::Cell;
use critical_section::Mutex;
use log::{info, warn};
use rusty_bsp::{
    camera::{Camera, Fault, SENSOR},
    jpeg::Squeeze,
};
use rusty_camera::{Auto, Look, Plan};
use rusty_rt as rt;
use rusty_ui::camera::State;

/// Come la si vuole vedere, o `None`: spenta.
static WANTED: Mutex<Cell<Option<Look>>> = Mutex::new(Cell::new(None));
static STATE: Mutex<Cell<State>> = Mutex::new(Cell::new(State::Starting));
static TASK: Mutex<Cell<Option<rt::Task>>> = Mutex::new(Cell::new(None));
/// Uno scatto chiesto da un'app: dove va, quanto è grande, la qualità e chi aspetta. Poi la risposta.
static SNAP: Mutex<Cell<Option<Ask>>> = Mutex::new(Cell::new(None));
static SNAPPED: Mutex<Cell<Option<Result<usize, Squeeze>>>> = Mutex::new(Cell::new(None));

#[derive(Clone, Copy)]
struct Ask {
    at: *mut u8,
    len: usize,
    quality: u8,
    who: rt::Task,
}

// SAFETY: `at` è memoria dell'app che aspetta, ferma finché non c'è la risposta.
unsafe impl Send for Ask {}

/// Comprime il prossimo quadro intero in `out`, che sta in PSRAM, allineato a 128 byte. Aspetta: un quadro, più la
/// compressione. `Busy` se la camera non sta dando immagini.
pub fn snap(out: &mut [u8], quality: u8) -> Result<usize, Squeeze> {
    if !matches!(state(), State::Live { .. }) {
        return Err(Squeeze::Busy);
    }
    let ask = Ask { at: out.as_mut_ptr(), len: out.len(), quality, who: rt::Task::current() };
    let task = critical_section::with(|cs| {
        SNAPPED.borrow(cs).set(None);
        SNAP.borrow(cs).set(Some(ask));
        TASK.borrow(cs).get()
    });
    if let Some(task) = task {
        task.unpark();
    }
    let until = rt::now() + 1_000_000;
    loop {
        if let Some(done) = critical_section::with(|cs| SNAPPED.borrow(cs).take()) {
            return done;
        }
        if rt::now() >= until || wanted().is_none() {
            // Non arriva: la richiesta non deve restare, perché la memoria dopo non è più di nessuno.
            critical_section::with(|cs| SNAP.borrow(cs).set(None));
            // Se il task l'ha già presa, finisce tra poco: si aspetta che lo dica.
            while critical_section::with(|cs| SNAPPED.borrow(cs).get()).is_none() && rt::now() < until + 600_000 {
                rt::sleep(2_000);
            }
            return critical_section::with(|cs| SNAPPED.borrow(cs).take()).unwrap_or(Err(Squeeze::Busy));
        }
        rt::park_until(until);
    }
}

/// Mentre il chip comprime, gli altri lavorano.
fn nap() {
    rt::sleep(250);
}

/// Un quadro dura 33 ms: dopo questo tempo non arriva più.
const PATIENCE: u64 = 300_000;
/// Quadri da una regolazione all'altra: due perché il sensore la applichi, uno per misurarla.
const EVERY: u32 = 4;
/// L'immagine si fa vedere quando la luce è giusta, perché non compaia nera o bruciata, e comunque
/// dopo queste regolazioni.
const SETTLE: u32 = 3;

/// Si può chiamare a ogni quadro dello schermo.
pub fn want(look: Option<Look>) {
    let task = critical_section::with(|cs| (WANTED.borrow(cs).replace(look) != look).then(|| TASK.borrow(cs).get()).flatten());
    if let Some(task) = task {
        task.unpark();
    }
}

pub fn state() -> State {
    critical_section::with(|cs| STATE.borrow(cs).get())
}

fn wanted() -> Option<Look> {
    critical_section::with(|cs| WANTED.borrow(cs).get())
}

fn tell(state: State, screen: rt::Task) {
    critical_section::with(|cs| STATE.borrow(cs).set(state));
    screen.unpark();
}

pub fn run(mut camera: Camera, screen: rt::Task) -> ! {
    critical_section::with(|cs| TASK.borrow(cs).set(Some(rt::Task::current())));
    let mut auto = Auto::new(SENSOR);
    // L'ultima regolazione: di solito, riaprendo, la stanza è la stessa.
    let mut last = None;
    loop {
        if wanted().is_none() {
            rt::park();
            continue;
        }
        let t = rt::now();
        let outcome = rt::block_on(camera.open(rt::sleep)).and_then(|()| {
            info!("camera: accesa in {} us", rt::now() - t);
            show(&mut camera, &mut auto, &mut last, screen, t)
        });
        rt::block_on(camera.close());
        match outcome {
            Ok(()) => info!("camera: spenta"),
            Err(e) => {
                warn!("camera: {e:?}");
                tell(State::Missing, screen);
                // Non si insiste: si riprova quando la pagina si riapre.
                while wanted().is_some() {
                    rt::park();
                }
            }
        }
        tell(State::Starting, screen);
    }
}

/// Un quadro dopo l'altro, finché qualcuno guarda.
fn show(camera: &mut Camera, auto: &mut Auto, last: &mut Option<Plan>, screen: rt::Task, opened: u64) -> Result<(), Fault> {
    let (mut count, mut steps, mut lost, mut late) = (0, 0, 0, 0);
    // Scatti fatti, e il più lento: solo numeri, mai che cosa si vede.
    let mut snaps = (0u32, 0u64);
    let (mut strength, mut ready) = (None, false);
    let mut first = None;
    if let Some(plan) = last {
        rt::block_on(camera.apply(plan))?;
    }
    while let Some(look) = wanted() {
        if strength.replace(look.strength()) != Some(look.strength()) {
            camera.set_strength(look.strength());
        }
        match rt::block_on_until(camera.frame(!look.straight, rt::sleep), rt::now() + PATIENCE) {
            Some(Ok(true)) => {
                count += 1;
                late = 0;
            }
            Some(Ok(false)) => {
                lost += 1;
                continue;
            }
            Some(Err(e)) if late < 3 => {
                warn!("camera: {e:?}, quadro saltato");
                late += 1;
                lost += 1;
                continue;
            }
            Some(Err(e)) => return Err(e),
            None if late < 3 => {
                late += 1;
                continue;
            }
            None => return Err(Fault::Silent),
        }
        let begun = *first.get_or_insert(rt::now());
        // Un'app vuole questo quadro, ed è già pronto da comprimere.
        if let Some(ask) = critical_section::with(|cs| SNAP.borrow(cs).take()) {
            let t = rt::now();
            // SAFETY: memoria dell'app che aspetta in `snap`, controllata da chi l'ha chiesta, ferma fino alla risposta.
            let out = unsafe { core::slice::from_raw_parts_mut(ask.at, ask.len) };
            let done = camera.snap(out, ask.quality, nap);
            critical_section::with(|cs| SNAPPED.borrow(cs).set(Some(done)));
            ask.who.unpark();
            snaps.0 += 1;
            snaps.1 = snaps.1.max(rt::now() - t);
        }
        match count % EVERY {
            2 => camera.measure(),
            3 => {
                let reading = camera.reading();
                let plan = auto.step(&reading, &look);
                rt::block_on(camera.apply(&plan))?;
                steps += 1;
                let before = last.replace(plan);
                if !ready && (steps == SETTLE || before.is_some_and(|b| b.lines == plan.lines && b.analog == plan.analog && b.digital == plan.digital)) {
                    ready = true;
                    info!("camera: prima immagine dopo {} us", rt::now() - opened);
                }
                if ready {
                    tell(shown(&plan), screen);
                }
                if steps % 40 == 0 {
                    // Solo numeri: com'è la luce, non che cosa si vede.
                    let mean = reading.light.iter().map(|&l| l as u32).sum::<u32>() / 25;
                    info!(
                        "camera: {count} quadri, uno ogni {} us, {lost} persi; luce {mean}, grigi {}, {plan:?}",
                        (rt::now() - begun) / (count + lost - 1).max(1) as u64, reading.white
                    );
                    if snaps.0 > 0 {
                        info!("camera: {} scatti compressi, il più lento in {} us", snaps.0, snaps.1);
                    }
                }
            }
            _ => {}
        }
        if ready {
            screen.unpark();
        }
    }
    Ok(())
}

/// I numeri per la pagina.
fn shown(p: &Plan) -> State {
    State::Live {
        exposure: (p.lines as u32 * SENSOR.line_ns / 100_000) as u16,
        gain: (p.analog as u32 * p.digital as u32 * 10 / (16 * 1024)) as u16,
        // La stima non è più fine di così.
        light: (p.temperature + 25) / 50 * 50,
    }
}

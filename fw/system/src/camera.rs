//! Il task della camera: accesa solo mentre qualcuno la guarda.
//!
//! Dorme quasi sempre: un avviso a fine quadro, uno a riduzione finita, e quattro volte al secondo i
//! conti di luce e bianco. Il resto lo fa l'hardware.

use core::cell::Cell;
use critical_section::Mutex;
use log::{info, warn};
use rusty_bsp::camera::{Camera, Fault, SENSOR};
use rusty_camera::{Auto, Look, Plan};
use rusty_rt as rt;
use rusty_ui::camera::State;

/// Come la si vuole vedere, o `None`: spenta.
static WANTED: Mutex<Cell<Option<Look>>> = Mutex::new(Cell::new(None));
static STATE: Mutex<Cell<State>> = Mutex::new(Cell::new(State::Starting));
static TASK: Mutex<Cell<Option<rt::Task>>> = Mutex::new(Cell::new(None));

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

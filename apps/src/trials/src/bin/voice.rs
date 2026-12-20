//! Il registratore senza schermata, per la prova sulla scheda (`rec-test`): 6 secondi di microfono in
//! `rusty-prova/Registrazioni`, poi il taglio normalizzato dal secondo 1 al 5, e il riascolto. Tutto nel registro.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::format;
use rec::engine::{self, Output, Player, Take};
use rusty_sdk::{App, files, log, now, wait_until};
use trials::Flat;

rusty_sdk::app!(main);

const DIR: &str = "1/rusty-prova/Registrazioni";

fn main(mut app: App) {
    let all = app.screen.bands();
    app.screen.draw(&Flat(0x0841), 0..all);
    app.screen.show();
    files::wait(files::make_folder("1/rusty-prova")).ok();
    files::wait(files::make_folder(DIR)).ok();
    let t = now();
    let mut take = match files::wait(Take::start(DIR)) {
        Ok(take) => take,
        Err(e) => return log!("registratore: non parte, {e:?}"),
    };
    log!("registratore: acceso in {} us", now() - t);
    let start = now();
    let mut second = 0;
    let mut longest = 0;
    while now() - start < 6_000_000 {
        let s = now();
        take.step();
        longest = longest.max(now() - s);
        if (now() - start) / 1_000_000 > second {
            second += 1;
            log!("registratore: {second} s, {} ms scritti, picco {}", take.millis(), take.peak());
        }
        wait_until(now() + 16_000);
    }
    let t = now();
    let name = match files::wait(take.finish(&format!("{DIR}/prova.wav"))) {
        Ok(n) => n,
        Err(e) => return log!("registratore: non si salva, {e:?}"),
    };
    log!("registratore: salvato {name} in {} us; il passo più lungo {longest} us", now() - t);
    let Ok((_, layout)) = files::wait(engine::open(&name)) else { return log!("registratore: non si riapre") };
    log!("registratore: {:?}, {} ms", layout, layout.millis());
    let t = now();
    let cut = files::wait(engine::cut(&name, 48_000, 5 * 48_000, true, Output::New(&format!("{DIR}/prova taglio.wav")), |_| {}));
    let Ok(cut) = cut else { return log!("registratore: il taglio non va, {cut:?}") };
    log!("registratore: taglio normalizzato {cut} in {} ms", (now() - t) / 1000);
    let Ok((file, layout)) = files::wait(engine::open(&cut)) else { return log!("registratore: il taglio non si riapre") };
    let peak = files::wait(engine::peak(&file, &layout, 0, layout.frames()));
    log!("registratore: taglio {} ms, picco {peak:?} (atteso 29204)", layout.millis());
    let mut player = Player::new(file, layout);
    player.play(0, layout.frames());
    let t = now();
    let mut half = 0;
    while player.playing() && now() - t < 8_000_000 {
        player.step();
        if (now() - t) / 500_000 > half {
            half += 1;
            log!("registratore: {} ms, si sente {}, nel nastro {}", (now() - t) / 1000, player.position(), rusty_sdk::sound::tape_left());
        }
        wait_until(now() + 16_000);
    }
    log!("registratore: riascolto in {} ms (il suono ne dura {}), fermo a {} di {}, {:?}", (now() - t) / 1000, layout.millis(), player.position(), layout.frames(), player.failed);
}

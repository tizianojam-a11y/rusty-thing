//! Un film della microSD, un file MP4: lo guarda il lettore del sistema (`rusty_play`), lo stesso di YouTube. Qui c'è solo ciò
//! che serve ai comandi: il tempo, la pausa, la barra che si trascina.

use rusty_play::{
    Player,
    card::{Film, Strip, Why},
    player::Cover,
};
use rusty_sdk::{Screen, log};

/// La memoria interna dell'app, una metà per core: la usa il lettore, e poi la ridà.
pub type Fast = (&'static mut [u8], &'static mut [u8]);

pub struct Showing {
    player: Player<Strip>,
    duration: u64,
    /// Dove sta il dito sulla barra: ci si va quando si stacca.
    aim: Option<u64>,
    /// È arrivato in fondo.
    ended: bool,
}

impl Showing {
    pub fn new(film: &Film, fast: Fast) -> Result<Self, (Why, Fast)> {
        match film.play(fast.0, fast.1) {
            Ok(player) => Ok(Self { player, duration: film.duration_us.max(1), aim: None, ended: false }),
            Err((why, here, there)) => Err((why, (here, there))),
        }
    }

    /// Lo chiude, e ridà la memoria interna.
    pub fn close(self) -> Fast {
        log!("film: chiuso, {}", self.player.report());
        log!("film: {}", self.player.load_report());
        log!("film: suono, {}", self.player.sound_report());
        self.player.video.close()
    }

    /// Porta avanti il film finché non se ne vede niente; torna entro quando ripassare.
    pub fn work(&mut self) -> u64 {
        let due = self.player.work();
        self.next(due)
    }

    fn next(&mut self, due: Option<u64>) -> u64 {
        due.unwrap_or_else(|| {
            log!("film: finito, {}", self.player.report());
            log!("film: {}", self.player.load_report());
            self.player.pause();
            self.ended = true;
            0
        })
    }

    /// È finito senza far vedere niente: la microSD non risponde, o dentro il file non c'è ciò che dice.
    pub fn failed(&self) -> bool {
        self.ended && !self.player.started()
    }

    /// Lo schermo è del film: prima si vede ancora ciò che c'era.
    pub fn started(&self) -> bool {
        self.player.started()
    }

    /// Lo porta avanti e a schermo; `fresh`: i comandi sono cambiati. Torna entro quando ripassare.
    pub fn play(&mut self, screen: &mut Screen, cover: Option<Cover>, fresh: bool) -> u64 {
        let due = if self.ended {
            u64::MAX
        } else {
            let due = self.player.work_under(screen, cover);
            self.next(due)
        };
        self.player.present(screen, cover, fresh).map_or(0, |wake| wake.min(due))
    }

    pub fn duration(&self) -> u64 {
        self.duration
    }

    /// Il tempo da scrivere: quello sotto il dito, se trascina la barra.
    pub fn time(&self) -> u64 {
        match self.aim {
            Some(at) => at,
            None if self.ended => self.duration,
            None => self.player.clock().min(self.duration),
        }
    }

    pub fn ended(&self) -> bool {
        self.ended
    }

    pub fn playing(&self) -> bool {
        !self.player.paused()
    }

    pub fn scrubbing(&self) -> bool {
        self.aim.is_some()
    }

    /// Il tasto al centro: si ferma, riparte, o ricomincia da capo.
    pub fn toggle(&mut self) {
        if core::mem::take(&mut self.ended) {
            self.player.seek(0);
            self.player.resume();
        } else if self.player.paused() {
            self.player.resume();
        } else {
            self.player.pause();
        }
    }

    pub fn aim(&mut self, at: u64) {
        self.aim = Some(at.min(self.duration));
    }

    /// Il dito si è staccato dalla barra: si va al quadro chiave più vicino.
    pub fn release(&mut self) {
        if let Some(at) = self.aim.take() {
            let was = core::mem::take(&mut self.ended);
            let to = self.player.seek(at);
            log!("film: salto a {} ms, il quadro chiave è a {} ms", at / 1000, to / 1000);
            if was {
                self.player.resume();
            }
        }
    }
}

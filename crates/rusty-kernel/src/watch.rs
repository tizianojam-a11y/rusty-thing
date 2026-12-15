//! Accorgersi che qualcosa non va, e decidere come ripartire. Solo la logica: i fatti li porta `fw/rt`, il
//! riavvio lo fa `fw/bsp`.

use crate::sched::Time;

/// Trova chi gira da troppo tempo senza mai fermarsi ad aspettare.
///
/// Un task sano, anche il più pesante, prima o poi aspetta qualcosa: un quadro, un dito, un dato. Uno che
/// consuma CPU per `limit` senza farlo mai è in un ciclo senza uscita. Chi invece aspetta il suo turno non c'entra:
/// non consuma.
pub struct Watch<const N: usize> {
    limit: Time,
    /// Per ogni task: quante volte si era fermato l'ultima volta che l'ha fatto, e quanto aveva consumato allora.
    seen: [Option<(u32, Time)>; N],
}

impl<const N: usize> Watch<N> {
    pub const fn new(limit: Time) -> Self {
        Self { limit, seen: [None; N] }
    }

    /// Da chiamare ogni tanto per ogni task: quante volte si è fermato e quanta CPU ha consumato da sempre.
    /// `true` se è bloccato.
    pub fn check(&mut self, id: usize, parks: u32, spent: Time) -> bool {
        match &mut self.seen[id] {
            // `spent` più piccolo: il posto è passato a un task nuovo.
            Some((p, s)) if *p == parks && spent >= *s => spent - *s >= self.limit,
            seen => {
                *seen = Some((parks, spent));
                false
            }
        }
    }

    /// Il posto è libero, o il task è finito.
    pub fn forget(&mut self, id: usize) {
        self.seen[id] = None;
    }
}

/// Come partire, dopo tante cadute di fila.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boot {
    Normal,
    /// Solo schermo e impostazioni: a cadere può essere stato uno degli altri.
    Careful,
    /// Anche così cade: meglio spenta che accesa e spenta senza sosta. Riparte col tasto, o staccando la corrente.
    Stop,
}

/// `falls`: quante volte di fila è caduta senza mai restare in piedi abbastanza da contare come guarita.
pub fn boot(falls: u32) -> Boot {
    match falls {
        0..3 => Boot::Normal,
        3..5 => Boot::Careful,
        _ => Boot::Stop,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_who_never_waits_is_stuck() {
        let mut w = Watch::<3>::new(8);
        for t in 0..100 {
            // 0 lavora sodo ma ogni tanto aspetta; 1 aspetta il suo turno da sempre; 2 non ne esce più da t = 50.
            assert!(!w.check(0, t / 7, t as u64));
            assert!(!w.check(1, 3, 5));
            let stuck = w.check(2, t.min(50), t as u64);
            assert_eq!(stuck, t >= 58, "{t}");
        }
    }

    #[test]
    fn a_new_task_in_the_same_place_starts_clean() {
        let mut w = Watch::<1>::new(8);
        assert!(!w.check(0, 0, 5));
        assert!(w.check(0, 0, 1000));
        // Meno CPU di prima, o posto liberato: è un altro.
        assert!(!w.check(0, 0, 2));
        assert!(!w.check(0, 0, 9));
        w.forget(0);
        assert!(!w.check(0, 0, 500));
        assert!(w.check(0, 0, 508));
    }

    #[test]
    fn it_gives_up_by_degrees() {
        let seen: std::vec::Vec<_> = (0..7).map(boot).collect();
        use Boot::*;
        assert_eq!(seen, [Normal, Normal, Normal, Careful, Careful, Stop, Stop]);
    }
}

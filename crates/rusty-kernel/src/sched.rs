//! Le decisioni dello scheduler: chi gira su ogni core, e fino a quando.
//!
//! Priorità fissa 0-31 (31 la più urgente), preemption, turni a parità di priorità. Ogni core ha la
//! sua coda e un task non cambia mai core da solo.
//!
//! Qui non c'è nulla del chip: né registri, né pile, né lock. Chi porta il kernel su una CPU chiama
//! questi metodi tenendo un lock comune ai due core, e fa il cambio di contesto quando gli viene
//! detto. Così le regole si provano sul PC.
//!
//! L'unico modo di fermarsi è [`Scheduler::park`], l'unico di ripartire [`Scheduler::unpark`] o una
//! scadenza. Una sveglia arrivata prima del `park` non si perde: vale per la volta dopo.

use crate::executor::MAX_PRIO;

/// Un istante o una durata, nell'unità di chi usa lo scheduler: qui si sommano e confrontano soltanto.
pub type Time = u64;

pub const CORES: usize = 2;
const PRIORITIES: usize = MAX_PRIO as usize + 1;
/// Nessuna scadenza.
pub const NEVER: Time = Time::MAX;
const NIL: u8 = u8::MAX;

/// Numero di un task, valido per sempre: i posti non si riusano.
pub type TaskId = u8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Free,
    Ready,
    Running,
    Parked,
    Done,
}

#[derive(Clone, Copy)]
struct Entry {
    state: State,
    prio: u8,
    core: u8,
    next: u8,
    /// Una sveglia arrivata mentre il task non era fermo.
    permit: bool,
    /// Quando svegliarlo comunque, se è fermo e il suo bit in `timed` è acceso.
    deadline: Time,
    /// Quanto resta del suo turno, se non sta girando.
    left: Time,
}

#[derive(Clone, Copy)]
struct Core {
    /// Un bit per ogni priorità con almeno un task pronto.
    ready: u32,
    /// Un bit per ogni task fermo con una scadenza.
    timed: u32,
    head: [u8; PRIORITIES],
    tail: [u8; PRIORITIES],
    current: u8,
    slice_end: Time,
    yielding: bool,
}

/// Al più `N` task, in tutto (`N` fino a 32).
pub struct Scheduler<const N: usize> {
    tasks: [Entry; N],
    cores: [Core; CORES],
    /// Quanto gira un task prima di lasciare il posto a un altro pronto di pari priorità.
    slice: Time,
}

impl<const N: usize> Scheduler<N> {
    /// `slice`: la durata di un turno tra task di pari priorità.
    pub const fn new(slice: Time) -> Self {
        assert!(N <= 32);
        let task = Entry { state: State::Free, prio: 0, core: 0, next: NIL, permit: false, deadline: NEVER, left: slice };
        let core = Core { ready: 0, timed: 0, head: [NIL; PRIORITIES], tail: [NIL; PRIORITIES], current: NIL, slice_end: NEVER, yielding: false };
        Self { tasks: [task; N], cores: [core; CORES], slice }
    }

    /// Aggiunge un task pronto a partire. `None` se i posti sono finiti.
    pub fn add(&mut self, prio: u8, core: usize) -> Option<TaskId> {
        assert!(core < CORES && prio <= MAX_PRIO);
        let id = self.tasks.iter().position(|t| t.state == State::Free)? as TaskId;
        self.tasks[id as usize].prio = prio;
        self.tasks[id as usize].core = core as u8;
        self.push_back(id);
        Some(id)
    }

    /// Fa diventare task ciò che sta già girando su `core`, dove finora non girava nessun task.
    pub fn adopt(&mut self, prio: u8, core: usize, now: Time) -> Option<TaskId> {
        assert!(self.cores[core].current == NIL);
        let id = self.tasks.iter().position(|t| t.state == State::Free)? as TaskId;
        let t = &mut self.tasks[id as usize];
        (t.prio, t.core, t.state) = (prio, core as u8, State::Running);
        self.cores[core].current = id;
        self.cores[core].slice_end = now + self.slice;
        Some(id)
    }

    /// Il task che sta girando su `core`; `None` = il core riposa.
    #[inline]
    pub fn current(&self, core: usize) -> Option<TaskId> {
        Some(self.cores[core].current).filter(|&c| c != NIL)
    }

    #[inline]
    pub fn state(&self, id: TaskId) -> State {
        self.tasks[id as usize].state
    }

    #[inline]
    pub fn core_of(&self, id: TaskId) -> usize {
        self.tasks[id as usize].core as usize
    }

    /// Ferma il task che gira su `core` fino a una sveglia o a `deadline` ([`NEVER`] = solo una sveglia). `false` se una sveglia
    /// era già arrivata: il task prosegue. Con `true` va fatto subito un cambio.
    pub fn park(&mut self, core: usize, deadline: Time) -> bool {
        let t = &mut self.tasks[self.cores[core].current as usize];
        debug_assert!(t.state == State::Running);
        if core::mem::take(&mut t.permit) {
            return false;
        }
        t.state = State::Parked;
        if deadline != NEVER {
            t.deadline = deadline;
            self.cores[core].timed |= 1 << self.cores[core].current;
        }
        true
    }

    /// Sveglia `id`. Restituisce il core su cui ora serve un cambio, se serve.
    pub fn unpark(&mut self, id: TaskId) -> Option<usize> {
        let t = &mut self.tasks[id as usize];
        match t.state {
            State::Parked => {
                self.cores[t.core as usize].timed &= !(1 << id);
                self.push_back(id);
                self.contends(id).then(|| self.core_of(id))
            }
            State::Ready | State::Running => {
                t.permit = true;
                None
            }
            State::Free | State::Done => None,
        }
    }

    /// Cambia la priorità del task che gira su `core`, e dice quella di prima. Con `true` c'è ora un pronto più urgente:
    /// va fatto subito un cambio.
    pub fn set_prio(&mut self, core: usize, prio: u8) -> (u8, bool) {
        assert!(prio <= MAX_PRIO);
        let c = &self.cores[core];
        let t = &mut self.tasks[c.current as usize];
        debug_assert!(t.state == State::Running);
        let was = core::mem::replace(&mut t.prio, prio);
        (was, (c.ready as u64) >> (prio as u32 + 1) != 0)
    }

    /// Il task che gira su `core` lascia il turno ai pari priorità. `true` se serve un cambio.
    pub fn yield_now(&mut self, core: usize) -> bool {
        let c = &mut self.cores[core];
        c.yielding = c.ready >> self.tasks[c.current as usize].prio != 0;
        c.yielding
    }

    /// Il task che gira su `core` ha finito: va fatto subito un cambio.
    pub fn exit(&mut self, core: usize) {
        self.tasks[self.cores[core].current as usize].state = State::Done;
    }

    /// Sveglia i task di `core` la cui scadenza è passata. `true` se serve un cambio, anche solo
    /// perché il turno è finito.
    pub fn expire(&mut self, core: usize, now: Time) -> bool {
        let mut switch = self.has_peers(core) && self.cores[core].slice_end <= now;
        for id in bits(self.cores[core].timed) {
            if self.tasks[id as usize].deadline <= now {
                self.cores[core].timed &= !(1 << id);
                self.push_back(id);
                switch |= self.contends(id);
            }
        }
        switch
    }

    /// Sceglie chi deve girare su `core` da adesso, e lo segna. `None` = nessuno, il core riposa.
    pub fn pick(&mut self, core: usize, now: Time) -> Option<TaskId> {
        let c = &mut self.cores[core];
        let yielding = core::mem::take(&mut c.yielding);
        let (ready, current, slice_end) = (c.ready, c.current, c.slice_end);
        let top = 31u32.wrapping_sub(ready.leading_zeros());
        if current != NIL && self.tasks[current as usize].state == State::Running {
            let prio = self.tasks[current as usize].prio as u32;
            let over = yielding || slice_end <= now;
            if ready == 0 || top < prio || (top == prio && !over) {
                if over {
                    self.cores[core].slice_end = now + self.slice;
                }
                return Some(current);
            }
            if over {
                self.push_back(current);
            } else {
                // Interrotto da uno più urgente: riprende per primo, con ciò che gli restava.
                self.tasks[current as usize].left = slice_end - now;
                self.push_front(current);
            }
        }
        let next = if ready == 0 { NIL } else { self.pop(core, top as usize) };
        self.cores[core].current = next;
        if next == NIL {
            return None;
        }
        let t = &mut self.tasks[next as usize];
        t.state = State::Running;
        self.cores[core].slice_end = now + core::mem::replace(&mut t.left, self.slice);
        Some(next)
    }

    /// Quando serve la prossima interruzione del timer su `core`. [`NEVER`] = mai: nessun battito
    /// periodico, il core dorme o lavora indisturbato.
    pub fn next_alarm(&self, core: usize) -> Time {
        let slice = if self.has_peers(core) { self.cores[core].slice_end } else { NEVER };
        bits(self.cores[core].timed).map(|id| self.tasks[id as usize].deadline).fold(slice, Time::min)
    }

    /// Il task appena accodato può togliere il core a chi ci gira, o almeno ne limita il turno?
    fn contends(&self, id: TaskId) -> bool {
        let t = &self.tasks[id as usize];
        self.current(t.core as usize).is_none_or(|c| t.prio >= self.tasks[c as usize].prio)
    }

    /// C'è un altro task pronto alla stessa priorità di chi gira su `core`?
    fn has_peers(&self, core: usize) -> bool {
        self.current(core).is_some_and(|c| self.cores[core].ready >> self.tasks[c as usize].prio & 1 != 0)
    }

    fn push_back(&mut self, id: TaskId) {
        let t = &mut self.tasks[id as usize];
        (t.state, t.next) = (State::Ready, NIL);
        let (p, c) = (t.prio as usize, &mut self.cores[t.core as usize]);
        if c.ready >> p & 1 == 0 {
            c.head[p] = id;
            c.ready |= 1 << p;
        } else {
            self.tasks[c.tail[p] as usize].next = id;
        }
        c.tail[p] = id;
    }

    fn push_front(&mut self, id: TaskId) {
        let t = &mut self.tasks[id as usize];
        let (p, c) = (t.prio as usize, &mut self.cores[t.core as usize]);
        t.state = State::Ready;
        if c.ready >> p & 1 == 0 {
            t.next = NIL;
            c.tail[p] = id;
            c.ready |= 1 << p;
        } else {
            t.next = c.head[p];
        }
        c.head[p] = id;
    }

    fn pop(&mut self, core: usize, p: usize) -> TaskId {
        let c = &mut self.cores[core];
        let id = c.head[p];
        c.head[p] = self.tasks[id as usize].next;
        if c.head[p] == NIL {
            c.ready &= !(1 << p);
        }
        id
    }
}

fn bits(mut mask: u32) -> impl Iterator<Item = TaskId> {
    core::iter::from_fn(move || {
        let id = mask.trailing_zeros();
        mask &= mask.wrapping_sub(1);
        (id < 32).then_some(id as TaskId)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::VecDeque, vec::Vec};

    const SLICE: Time = 2_000;

    #[test]
    fn urgent_task_preempts_and_the_other_resumes_its_turn() {
        let mut s = Scheduler::<4>::new(SLICE);
        let low = s.adopt(5, 0, 0).unwrap();
        let peer = s.add(5, 0).unwrap();
        let high = s.add(9, 0).unwrap();
        assert_eq!(s.pick(0, 500), Some(high));
        assert!(s.park(0, NEVER));
        // `low` era a un quarto del turno: riprende lui, non `peer`, e gli restano tre quarti.
        assert_eq!(s.pick(0, 700), Some(low));
        assert_eq!(s.next_alarm(0), 700 + SLICE - 500);
        assert!(s.expire(0, 700 + SLICE - 500));
        assert_eq!(s.pick(0, 700 + SLICE - 500), Some(peer));
        assert_eq!(s.unpark(high), Some(0));
        assert_eq!(s.pick(0, 3_000), Some(high));
    }

    #[test]
    fn lowered_task_yields_to_the_radio_and_gets_back_its_place() {
        let mut s = Scheduler::<4>::new(SLICE);
        let app = s.adopt(20, 1, 0).unwrap();
        let radio = s.add(10, 1).unwrap();
        // A priorità 20 la radio pronta aspetta.
        assert_eq!(s.pick(1, 100), Some(app));
        // Scesa a 9, la radio passa avanti; l'app riprende quando la radio si ferma.
        assert_eq!(s.set_prio(1, 9), (20, true));
        assert_eq!(s.pick(1, 200), Some(radio));
        assert!(s.park(1, NEVER));
        assert_eq!(s.pick(1, 300), Some(app));
        // Risalire non chiede cambi, neanche con la radio di nuovo pronta.
        assert_eq!(s.unpark(radio), Some(1));
        assert_eq!(s.pick(1, 350), Some(radio));
        assert!(s.park(1, NEVER));
        assert_eq!(s.pick(1, 400), Some(app));
        assert_eq!(s.set_prio(1, 20), (9, false));
        assert_eq!(s.set_prio(1, 31), (20, false));
        assert_eq!(s.set_prio(1, 0), (31, false));
    }

    #[test]
    fn wake_before_park_is_not_lost() {
        let mut s = Scheduler::<2>::new(SLICE);
        let a = s.adopt(1, 1, 0).unwrap();
        assert_eq!(s.unpark(a), None);
        assert!(!s.park(1, NEVER));
        assert!(s.park(1, 50));
        assert_eq!(s.pick(1, 0), None);
        assert_eq!(s.next_alarm(1), 50);
        assert!(!s.expire(0, 60), "l'altro core non c'entra");
        assert!(s.expire(1, 60));
        assert_eq!(s.pick(1, 60), Some(a));
        assert_eq!(s.next_alarm(1), NEVER);
    }

    /// Lo stesso scheduler scritto nel modo più ovvio: liste, ricerche, nessuna scorciatoia.
    #[derive(Default)]
    struct Model {
        queue: [Vec<VecDeque<u8>>; CORES],
        current: [Option<u8>; CORES],
        end: [Time; CORES],
        yielding: [bool; CORES],
        info: Vec<(u8, usize, State, bool, Time, Time)>,
    }

    impl Model {
        fn pick(&mut self, c: usize, now: Time) -> Option<u8> {
            let yielding = core::mem::take(&mut self.yielding[c]);
            if let Some(cur) = self.current[c].filter(|&t| self.info[t as usize].2 == State::Running) {
                let p = self.info[cur as usize].0 as usize;
                let over = yielding || self.end[c] <= now;
                let above = self.queue[c][p + 1..].iter().any(|q| !q.is_empty());
                if !above && !(over && !self.queue[c][p].is_empty()) {
                    if over {
                        self.end[c] = now + SLICE;
                    }
                    return Some(cur);
                }
                self.info[cur as usize].2 = State::Ready;
                if over {
                    self.queue[c][p].push_back(cur);
                } else {
                    self.info[cur as usize].5 = self.end[c] - now;
                    self.queue[c][p].push_front(cur);
                }
            }
            self.current[c] = self.queue[c].iter_mut().rev().find_map(|q| q.pop_front());
            if let Some(t) = self.current[c] {
                let i = &mut self.info[t as usize];
                i.2 = State::Running;
                self.end[c] = now + i.5;
                i.5 = SLICE;
            }
            self.current[c]
        }

        fn wake(&mut self, id: u8) {
            let i = &mut self.info[id as usize];
            match i.2 {
                State::Parked => {
                    i.2 = State::Ready;
                    self.queue[i.1][i.0 as usize].push_back(id);
                }
                State::Ready | State::Running => i.3 = true,
                _ => {}
            }
        }
    }

    #[test]
    fn matches_the_obvious_scheduler() {
        let mut seed = 0x1234_5678u32;
        let mut rnd = |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed % n
        };
        for _ in 0..300 {
            let mut s = Scheduler::<12>::new(SLICE);
            let mut m = Model::default();
            m.queue = [(); CORES].map(|_| (0..PRIORITIES).map(|_| VecDeque::new()).collect());
            let mut now = 0;
            for _ in 0..400 {
                now += rnd(900) as Time;
                let c = rnd(2) as usize;
                let running = s.current(c).is_some();
                match rnd(8) {
                    0 => {
                        let p = [0, 3, 3, 3, 17, 31][rnd(6) as usize];
                        if let Some(id) = s.add(p, c) {
                            assert_eq!(id as usize, m.info.len());
                            m.info.push((p, c, State::Ready, false, 0, SLICE));
                            m.queue[c][p as usize].push_back(id);
                        }
                    }
                    1 | 2 if running => {
                        let deadline = if rnd(2) == 0 { now + rnd(4_000) as Time } else { NEVER };
                        let i = &mut m.info[s.current(c).unwrap() as usize];
                        assert_eq!(s.park(c, deadline), !i.3);
                        if !core::mem::take(&mut i.3) {
                            (i.2, i.4) = (State::Parked, deadline);
                        }
                    }
                    3 | 4 if !m.info.is_empty() => {
                        let id = rnd(m.info.len() as u32) as u8;
                        let was = s.state(id);
                        let switch = s.unpark(id);
                        m.wake(id);
                        let (p, core, ..) = m.info[id as usize];
                        let rival = m.current[core].is_none_or(|t| m.info[t as usize].0 <= p);
                        assert_eq!(switch, (was == State::Parked && rival).then_some(core));
                    }
                    5 if running => {
                        // Cedere il passo conta solo se c'è a chi cederlo.
                        let p = m.info[s.current(c).unwrap() as usize].0 as usize;
                        m.yielding[c] = m.queue[c][p..].iter().any(|q| !q.is_empty());
                        assert_eq!(s.yield_now(c), m.yielding[c]);
                    }
                    6 if running && rnd(10) == 0 => {
                        m.info[s.current(c).unwrap() as usize].2 = State::Done;
                        s.exit(c);
                    }
                    _ => {
                        s.expire(c, now);
                        for id in 0..m.info.len() {
                            let i = m.info[id];
                            if i.1 == c && i.2 == State::Parked && i.4 <= now {
                                m.wake(id as u8);
                            }
                        }
                    }
                }
                // Dopo ogni mossa la CPU fa il cambio, come sulla scheda.
                assert_eq!(s.pick(c, now), m.pick(c, now));
                for (id, i) in m.info.iter().enumerate() {
                    assert_eq!(s.state(id as u8), i.2);
                }
            }
        }
    }
}

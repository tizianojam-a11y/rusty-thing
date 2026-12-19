//! Il ricevitore rimette i pacchetti in ordine, chiede quelli che mancano, e non aspetta più del dovuto.
//!
//! È qui che si decide la latenza: un pacchetto perso ferma il flusso al più `patience`. Intanto lo si chiede di nuovo,
//! dopo `wait` (il Wi-Fi a volte scambia l'ordine) e poi ogni `retry` (circa un giro di rete), al più `ASKS` volte. Se
//! non arriva, si va avanti: chi decodifica vede un buco e si rimette in sesto (rinfresco graduale, piano T1).
//!
//! I tempi sono in microsecondi, dati da chi chiama: così le prove girano senza orologio vero.

use alloc::vec::Vec;

/// Pacchetti tenuti per il riordino: più di quanti ne passano in `patience` anche a 30 Mbit/s.
pub const SLOTS: usize = 1024;
/// Quante volte si chiede un pacchetto perso.
pub const ASKS: u8 = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Empty,
    /// Saltato: si sa che manca dall'istante `since`; chiesto `asked` volte, l'ultima a `at`.
    Missing { since: u64, asked: u8, at: u64 },
    Full,
}

struct Slot {
    index: u64,
    state: State,
    data: Vec<u8>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Stats {
    pub received: u64,
    pub twice: u64,
    pub late: u64,
    pub asked: u64,
    /// Arrivati dopo essere stati chiesti.
    pub recovered: u64,
    /// Mai arrivati: il flusso è andato avanti senza.
    pub lost: u64,
    /// Volte in cui il flusso era così avanti che si è ripartiti da capo.
    pub jumps: u64,
}

pub struct Order {
    slots: Vec<Slot>,
    /// Il prossimo indice da consegnare; niente prima del primo pacchetto.
    next: Option<u64>,
    /// L'indice più alto arrivato.
    top: u64,
    /// Prima del primo pacchetto: vicino a quale indice sta il flusso (lo dice il tablet rispondendo al saluto).
    near: u64,
    pub wait: u64,
    pub retry: u64,
    pub patience: u64,
    pub stats: Stats,
}

pub enum Put {
    Kept,
    Twice,
    Late,
}

impl Order {
    pub fn new(wait: u64, retry: u64, patience: u64) -> Self {
        let slots = (0..SLOTS).map(|_| Slot { index: u64::MAX, state: State::Empty, data: Vec::new() }).collect();
        Order { slots, next: None, top: 0, near: 0, wait, retry, patience, stats: Stats::default() }
    }

    /// L'indice intero di un numero appena arrivato, da usare per aprire il sigillo prima di `put`.
    pub fn index(&self, seq: u16) -> u64 {
        crate::extend(if self.next.is_some() { self.top } else { self.near }, seq)
    }

    /// Il flusso sta vicino a `index`: serve prima del primo pacchetto, se il tablet trasmette da più di 65 536.
    pub fn expect_near(&mut self, index: u64) {
        self.near = index;
    }

    fn slot(&mut self, index: u64) -> &mut Slot {
        &mut self.slots[(index % SLOTS as u64) as usize]
    }

    /// Un pacchetto aperto (il sigillo è buono): da qui in poi l'indice è affidabile.
    pub fn put(&mut self, index: u64, now: u64, data: &[u8]) -> Put {
        let next = *self.next.get_or_insert(index);
        if index < next {
            self.stats.late += 1;
            return Put::Late;
        }
        if index >= next + SLOTS as u64 {
            // Troppo avanti: quello che c'era non arriverà più in tempo. Si riparte da qui.
            self.stats.jumps += 1;
            for s in &mut self.slots {
                s.state = State::Empty;
            }
            self.next = Some(index);
            self.top = index;
        } else if index > self.top || self.top < next {
            for i in self.top.max(next.wrapping_sub(1)).wrapping_add(1)..index {
                let s = self.slot(i);
                s.index = i;
                s.state = State::Missing { since: now, asked: 0, at: 0 };
            }
            self.top = index;
        }
        let s = self.slot(index);
        if s.index == index && s.state == State::Full {
            self.stats.twice += 1;
            return Put::Twice;
        }
        let was_asked = s.index == index && matches!(s.state, State::Missing { asked: 1.., .. });
        s.index = index;
        s.state = State::Full;
        s.data.clear();
        s.data.extend_from_slice(data);
        self.stats.received += 1;
        self.stats.recovered += was_asked as u64;
        Put::Kept
    }

    /// Il prossimo pacchetto in ordine, col suo indice; i persi da troppo tempo si saltano.
    pub fn take(&mut self, now: u64) -> Option<(u64, &[u8])> {
        loop {
            let next = self.next?;
            if next > self.top {
                return None;
            }
            let patience = self.patience;
            let s = self.slot(next);
            match s.state {
                State::Full if s.index == next => {
                    self.next = Some(next + 1);
                    let s = &self.slots[(next % SLOTS as u64) as usize];
                    return Some((next, &s.data));
                }
                State::Missing { since, .. } if s.index == next && now < since + patience => return None,
                _ => {
                    self.next = Some(next + 1);
                    self.stats.lost += 1;
                }
            }
        }
    }

    /// I numeri da chiedere adesso, in ordine crescente.
    pub fn missing(&mut self, now: u64, out: &mut Vec<u16>) {
        let Some(next) = self.next else { return };
        let (wait, retry, patience) = (self.wait, self.retry, self.patience);
        let mut asked = 0;
        for i in next..self.top {
            let s = self.slot(i);
            if let State::Missing { since, asked: n, at } = &mut s.state
                && s.index == i
                && *n < ASKS
                && now < *since + patience
                && now >= if *n == 0 { *since + wait } else { *at + retry }
            {
                *n += 1;
                *at = now;
                out.push(i as u16);
                asked += 1;
            }
        }
        self.stats.asked += asked;
    }
}

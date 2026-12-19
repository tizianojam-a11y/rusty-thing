//! Chi trasmette: un flusso (video o suono) che diventa pacchetti sigillati, tenuti per rimandarli.
//!
//! Niente memoria dinamica e nessuna copia oltre a quella nel posto dell'anello: il pezzo si scrive direttamente nel
//! pacchetto che parte. La rete la porta chi chiama, con `send`.

use crate::h264::fragments;
use crate::history::History;
use crate::rtp::{HEADER, Header};
use crate::seal::Close;
use crate::{ROOM, audio};

/// L'anello è preso in prestito: sulla scheda sta in PSRAM ([`History::zeroed`]). `C` sigilla: in software
/// ([`crate::seal::Seal`]) o con l'AES del chip.
pub struct Sender<'h, const SLOTS: usize, C: Close> {
    pub source: u32,
    kind: u8,
    seal: C,
    /// L'indice del prossimo pacchetto.
    next: u64,
    history: &'h mut History<SLOTS>,
}

impl<'h, const SLOTS: usize, C: Close> Sender<'h, SLOTS, C> {
    /// `first` è l'indice del primo pacchetto: a caso, come chiede RFC 3550, ma sotto i 2^32 perché non finisca mai.
    pub fn new(source: u32, kind: u8, seal: C, first: u16, history: &'h mut History<SLOTS>) -> Self {
        Sender { source, kind, seal, next: first as u64, history }
    }

    /// Chi sigilla, per leggerne i conti.
    pub fn seal_mut(&mut self) -> &mut C {
        &mut self.seal
    }

    /// L'ultimo indice spedito.
    pub fn newest(&self) -> u64 {
        self.next.wrapping_sub(1)
    }

    /// Un pacchetto: `fill` scrive il contenuto e ritorna quanti byte e se porta il segno; poi intestazione, sigillo,
    /// anello, rete.
    fn packet(&mut self, time: u32, fill: impl FnOnce(&mut [u8]) -> (usize, bool), send: &mut impl FnMut(&[u8])) {
        let index = self.next;
        self.next += 1;
        let (source, kind) = (self.source, self.kind);
        let slot = self.history.slot(index);
        let (len, marker) = fill(&mut slot[HEADER..HEADER + ROOM]);
        Header { marker, kind, seq: index as u16, time, source }.write(slot);
        let sealed = self.seal.close(index, slot, HEADER + len);
        self.history.keep(index, sealed);
        send(self.history.get(index as u16, index).expect("appena tenuto"));
    }

    /// Un'unità NAL del video. `end` dice se è l'ultima del quadro: il suo ultimo pacchetto porta il segno.
    pub fn unit(&mut self, unit: &[u8], time: u32, end: bool, send: &mut impl FnMut(&[u8])) {
        let mut pieces = fragments(unit, ROOM);
        loop {
            let mut last = false;
            self.packet(
                time,
                |out| {
                    let (n, l) = pieces.next_into(out).expect("si esce dopo l'ultimo pezzo");
                    last = l;
                    (n, end && l)
                },
                send,
            );
            if last {
                break;
            }
        }
    }

    /// Un blocco di suono (campioni stereo alternati, al più `audio::BLOCK` coppie). `start` dopo un silenzio.
    pub fn sound(&mut self, samples: &[i16], time: u32, start: bool, send: &mut impl FnMut(&[u8])) {
        self.packet(time, |out| (audio::pack(samples, out), start), send);
    }

    /// Rimanda il pacchetto `seq`, se è ancora nell'anello. Ritorna se l'ha rimandato.
    pub fn resend(&self, seq: u16, send: &mut impl FnMut(&[u8])) -> bool {
        match self.history.get(seq, self.newest()) {
            Some(p) => {
                send(p);
                true
            }
            None => false,
        }
    }
}

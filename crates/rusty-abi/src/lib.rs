//! Il patto tra il sistema e le app.
//!
//! Un'app è codice nativo nel livello utente: vede la sua memoria e i framebuffer, e chiede tutto il resto con `ecall`,
//! il numero della chiamata in `a7` e fino a sei valori in `a0`-`a5`. La risposta è in `a0`, e in `a1` se ne servono due.
//! Per l'app è una chiamata di funzione C: i registri vettoriali e i cicli hardware non sopravvivono.
//!
//! # Regole
//! - **Un numero non cambia mai significato.** Una chiamata nuova si aggiunge in fondo, e [`VERSION`] sale di uno.
//! - Un'app fatta per la versione N gira su ogni sistema dalla N in poi.
//! - Le strutture crescono solo in fondo: chi le riempie scrive al massimo quanto chi le legge conosce.
//! - Ogni puntatore si controlla contro la memoria dell'app: quelli sbagliati danno [`Error::Pointer`], mai un danno.

#![no_std]

/// Quante chiamate ci sono: cresce a ogni aggiunta.
pub const VERSION: u32 = 1;

/// I numeri delle chiamate.
pub mod call {
    /// `(codice)`. Non torna. Chiude l'app, anche se la chiama il secondo filo.
    pub const EXIT: u32 = 0;
    /// `(testo, lunghezza)`. Una riga nel registro del sistema, UTF-8, al massimo 256 byte.
    pub const LOG: u32 = 1;
    /// `() -> (bassi, alti)`. Microsecondi dall'accensione.
    pub const NOW: u32 = 2;
    /// `(bassi, alti)`. Ferma questo filo finché qualcuno lo sveglia, c'è un tocco nuovo (solo il primo filo) o arriva
    /// quell'istante. Una sveglia arrivata prima non si perde: si torna subito. Può svegliarsi anche senza motivo.
    pub const PARK: u32 = 3;
    /// `(filo)`. Sveglia il filo 0 o 1.
    pub const UNPARK: u32 = 4;
    /// `(funzione, valore)`. Fa partire il secondo filo, sull'altro core, con una pila sua. Uno solo, e non finisce: se la
    /// funzione torna è un errore.
    pub const THREAD: u32 = 5;
    /// `(dove, byte)`. Riempie una [`Input`](super::Input).
    pub const INPUT: u32 = 6;
    /// `(a, da, byte)`. Copia col DMA, mentre il filo fa altro: indirizzi e lunghezza multipli di 64, al massimo
    /// [`ROOM`](super::ROOM)` / 2` byte. Prima aspetta la copia precedente di questo filo.
    pub const COPY: u32 = 7;
    /// `()`. Aspetta la copia di questo filo.
    pub const SYNC: u32 = 8;
    /// `() -> indice`. Manda a schermo il framebuffer appena disegnato, al prossimo quadro del pannello, e dice in quale
    /// disegnare adesso. Aspetta solo se non ce n'è uno libero.
    pub const SHOW: u32 = 9;
}

/// Che cosa può andare storto. In `a0` c'è il numero col segno meno.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Error {
    /// Questo sistema non conosce la chiamata: è più vecchio dell'app.
    Unknown = 1,
    /// Un puntatore fuori dalla memoria dell'app, o non allineato.
    Pointer = 2,
    /// Un valore che non ha senso.
    Value = 3,
    /// Adesso non si può.
    Busy = 4,
    /// L'hardware ha detto di no.
    Device = 5,
}

impl Error {
    pub const fn code(self) -> u32 {
        (self as u32).wrapping_neg()
    }

    /// `Ok` col valore, se non è un errore. Gli errori sono gli ultimi 4096 numeri.
    pub const fn check(a0: u32) -> Result<u32, Error> {
        match a0.wrapping_neg() {
            0 | 4097.. => Ok(a0),
            2 => Err(Error::Pointer),
            3 => Err(Error::Value),
            4 => Err(Error::Busy),
            5 => Err(Error::Device),
            _ => Err(Error::Unknown),
        }
    }
}

/// Un pezzo di memoria dell'app.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(C)]
pub struct Span {
    pub start: u32,
    pub len: u32,
}

/// Byte di memoria interna per comporre, per ogni filo: due fasce di 8 righe, una in composizione e una in viaggio.
pub const ROOM: usize = 2 * 1024 * 8 * 2;
/// Il codice di [`call::EXIT`] di un'app finita in panico.
pub const PANIC: u32 = 101;
/// Il codice di un'app più nuova del sistema.
pub const TOO_OLD: u32 = 102;

/// Quanti framebuffer ha lo schermo.
pub const FRAMES: usize = 3;

/// Che cosa trova un'app quando parte: `a0` punta qui. È sua, e può riscriverla.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(C)]
pub struct Start {
    /// [`VERSION`] del sistema.
    pub version: u32,
    /// Memoria libera in PSRAM: tanta, lenta se non è in cache. Allineata a 64.
    pub heap: Span,
    /// Memoria interna: poca, veloce. Tutta per i dati dell'app: le fasce hanno la loro. Allineata a 64.
    pub fast: Span,
    /// Memoria interna per comporre, una per filo: [`ROOM`] byte l'una.
    pub rooms: [u32; 2],
    /// I framebuffer, in RGB565, una riga dopo l'altra.
    pub frames: [u32; FRAMES],
    pub width: u32,
    pub height: u32,
    /// In quale framebuffer disegnare il primo quadro.
    pub back: u32,
    /// 0 italiano, 1 inglese.
    pub lang: u32,
}

pub const FINGERS: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(C)]
pub struct Finger {
    /// Resta lo stesso finché il dito è appoggiato.
    pub id: u16,
    pub x: u16,
    pub y: u16,
}

/// Le dita e il gamepad in questo istante.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(C)]
pub struct Input {
    /// Dita appoggiate: le prime tante voci di `fingers`.
    pub count: u16,
    pub fingers: [Finger; FINGERS],
    /// Levette: x verso destra, y verso il basso.
    pub left: [i16; 2],
    pub right: [i16; 2],
    /// Grilletti, da 0 a 1023.
    pub triggers: [u16; 2],
    /// Un bit per tasto, come in `rusty_hal::button`. Il gamepad che non c'è ha tutto a zero.
    pub buttons: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le misure fanno parte del patto: cambiarle rompe le app già scritte.
    #[test]
    fn layout() {
        assert_eq!((size_of::<Start>(), align_of::<Start>()), (56, 4));
        assert_eq!((size_of::<Input>(), align_of::<Input>()), (48, 4));
        assert_eq!(core::mem::offset_of!(Input, buttons), 44);
    }

    #[test]
    fn errors() {
        for e in [Error::Unknown, Error::Pointer, Error::Value, Error::Busy, Error::Device] {
            assert_eq!(Error::check(e.code()), Err(e));
        }
        assert_eq!(Error::check(0), Ok(0));
        assert_eq!(Error::check(0x4800_0000), Ok(0x4800_0000));
        assert_eq!(Error::check((-100i32) as u32), Err(Error::Unknown));
        assert_eq!(Error::check((-5000i32) as u32), Ok((-5000i32) as u32));
    }
}

//! Il riquadro dell'abbinamento della trasmissione: "Un PC vuole ricevere schermo e suono. Codice 4821", Abbina o No.
//!
//! Compare sopra a qualsiasi schermata, home o app, anche ferma: come il lampo dell'apertura ([`crate::lampo`]) si
//! disegna dentro ai framebuffer, dopo che l'app ha disegnato il suo. I pixel che copre si mettono da parte e tornano
//! al loro posto prima che l'app ridisegni in quel buffer, così chi aggiorna solo le fasce cambiate ritrova ciò che ci
//! aveva lasciato.
//!
//! - [`sync`] a ogni giro (home, e ogni volta che un'app chiede i tocchi): se c'è un codice, il riquadro va nel buffer a
//!   schermo; se non c'è più, ogni buffer torna com'era.
//! - [`before_present`] e [`after_present`] intorno a ogni `present`: il riquadro va nel buffer che sta per andare a
//!   schermo, e quello in cui si disegnerà dopo torna pulito.
//! - [`touch`]: finché il riquadro c'è, i tocchi sono suoi e chi sta sotto non li vede.
//!
//! I tre buffer si leggono e si scrivono col processore: prima si butta ciò che la cache ricorda (lì scrive anche il
//! DMA), dopo si scrive in PSRAM, dove il pannello legge.

use core::cell::Cell;

use critical_section::Mutex;
use esp_hal::dma::aligned::DmaAlignedRef;
use rusty_bsp::{
    cache,
    panel::{BUFFERS, FB_BYTES, H, Panel, W},
};
use rusty_hal::TouchState;
use rusty_ui::{
    Align, Painter, R16, R20, Rect,
    font::{BODY, SMALL, TITLE},
    theme::{Color, DARK},
};

const BOX: Rect = Rect::new(W as i32 / 2 - 260, H as i32 / 2 - 125, 520, 250);
const NO: Rect = Rect::new(BOX.x + 32, BOX.y + BOX.h - 84, 216, 60);
const YES: Rect = Rect::new(BOX.x + BOX.w - 32 - 216, BOX.y + BOX.h - 84, 216, 60);
const PIXELS: usize = BOX.w as usize * BOX.h as usize;
/// La memoria per i pixel coperti, uno spazio per buffer.
pub const MEMORY: usize = BUFFERS * PIXELS * 2;
const _: () = assert!(BOX.y >= 0 && BOX.bottom() <= H as i32 && BOX.x >= 0 && BOX.right() <= W as i32);

struct Veil {
    stash: [&'static mut [u16]; BUFFERS],
    /// In quali buffer c'è il riquadro, e con quale codice.
    painted: [Option<u16>; BUFFERS],
    /// Il dito è giù su uno dei due tasti: sì o no.
    pressed: Option<bool>,
}

/// Il riquadro passa di mano, preso e rimesso: chi lo usa lo tiene fuori, senza sezioni critiche lunghe.
static VEIL: Mutex<Cell<Option<Veil>>> = Mutex::new(Cell::new(None));

/// La memoria ([`MEMORY`] byte, allineati a 2), una volta, all'avvio.
pub fn give(memory: &'static mut [u8]) {
    // SAFETY: byte visti come pixel a 16 bit: ogni contenuto va bene, e `align_to_mut` pensa all'allineamento.
    let (_, pixels, _) = unsafe { memory.align_to_mut::<u16>() };
    let (a, rest) = pixels.split_at_mut(PIXELS);
    let (b, rest) = rest.split_at_mut(PIXELS);
    let stash = [a, b, &mut rest[..PIXELS]];
    critical_section::with(|cs| VEIL.borrow(cs).set(Some(Veil { stash, painted: [None; BUFFERS], pressed: None })));
}

fn with(f: impl FnOnce(&mut Veil)) {
    let Some(mut veil) = critical_section::with(|cs| VEIL.borrow(cs).take()) else { return };
    f(&mut veil);
    critical_section::with(|cs| VEIL.borrow(cs).set(Some(veil)));
}

/// Il codice da mostrare, se un ricevitore lo chiede.
fn wanted() -> Option<u16> {
    #[cfg(feature = "cast")]
    return rusty_net::cast::asking();
    #[cfg(not(feature = "cast"))]
    None
}

/// Le righe del riquadro nel buffer `i`.
fn rows(panel: &Panel, i: usize) -> &'static mut [u16] {
    let at = panel.frames() + i * FB_BYTES + BOX.y as usize * W * 2;
    // SAFETY: righe intere di un framebuffer del pannello. Chi chiama è il task dello schermo, dentro una chiamata
    // dell'app o nel giro della home: nessuno disegna in quel buffer adesso, e il DMA del pannello lo legge soltanto.
    unsafe { core::slice::from_raw_parts_mut(at as *mut u16, BOX.h as usize * W) }
}

fn fresh(rows: &mut [u16]) {
    // SAFETY: righe intere, multipli di 128 byte.
    cache::discard(unsafe { core::slice::from_raw_parts_mut(rows.as_mut_ptr().cast::<u8>(), rows.len() * 2) });
}

fn flush(rows: &[u16]) {
    // SAFETY: righe intere, multipli di 128 byte; si legge soltanto.
    DmaAlignedRef::new(unsafe { core::slice::from_raw_parts(rows.as_ptr().cast::<u8>(), rows.len() * 2) })
        .expect("righe di cache intere")
        .writeback();
}

fn span(row: usize) -> core::ops::Range<usize> {
    row * W + BOX.x as usize..row * W + BOX.right() as usize
}

impl Veil {
    fn paint(&mut self, panel: &Panel, i: usize, code: u16) {
        let fb = rows(panel, i);
        if self.painted[i].is_none() {
            fresh(fb);
            for (r, out) in self.stash[i].chunks_exact_mut(BOX.w as usize).enumerate() {
                out.copy_from_slice(&fb[span(r)]);
            }
        }
        draw(fb, code, self.pressed);
        flush(fb);
        self.painted[i] = Some(code);
    }

    fn clean(&mut self, panel: &Panel, i: usize) {
        if self.painted[i].take().is_none() {
            return;
        }
        let fb = rows(panel, i);
        for (r, from) in self.stash[i].chunks_exact(BOX.w as usize).enumerate() {
            fb[span(r)].copy_from_slice(from);
        }
        flush(fb);
    }
}

/// Le parole, nella lingua del sistema: 0 italiano, il resto inglese.
fn words() -> [&'static str; 4] {
    if crate::memory::current().language == 0 {
        ["Un PC vuole ricevere schermo e suono", "Abbina solo se il PC mostra lo stesso codice", "No", "Abbina"]
    } else {
        ["A PC wants to receive screen and sound", "Pair only if the PC shows the same code", "No", "Pair"]
    }
}

fn draw(fb: &mut [u16], code: u16, pressed: Option<bool>) {
    let mut p = Painter::new(fb, W, BOX.y, &DARK);
    let [ask, hint, no, yes] = words();
    p.round(BOX, R20, Color::Line, Color::Screen);
    let inner = Rect::new(BOX.x + 2, BOX.y + 2, BOX.w - 4, BOX.h - 4);
    p.round(inner, R20, Color::Panel, Color::Line);
    p.label(&BODY, Rect::new(BOX.x + 24, BOX.y + 18, BOX.w - 48, 34), Align::Center, ask.chars(), Color::Text, Color::Panel);
    let digits = [code / 1000, code / 100 % 10, code / 10 % 10, code % 10];
    let shown = digits.iter().flat_map(|&d| [char::from(b'0' + d as u8), ' ']).take(7);
    p.label(&TITLE, Rect::new(BOX.x, BOX.y + 58, BOX.w, 56), Align::Center, shown, Color::Accent, Color::Panel);
    p.label(&SMALL, Rect::new(BOX.x + 24, BOX.y + 118, BOX.w - 48, 28), Align::Center, hint.chars(), Color::Dim, Color::Panel);
    let (no_c, yes_c) = (if pressed == Some(false) { Color::Pressed } else { Color::Key }, if pressed == Some(true) { Color::AccentPressed } else { Color::Accent });
    p.round(NO, R16, no_c, Color::Panel);
    p.label(&BODY, NO, Align::Center, no.chars(), Color::Text, no_c);
    p.round(YES, R16, yes_c, Color::Panel);
    p.label(&BODY, YES, Align::Center, yes.chars(), Color::OnAccent, yes_c);
}

/// Il buffer a schermo: quello prima del buffer in cui si disegna.
fn front(panel: &mut Panel) -> usize {
    (panel.back_index() + BUFFERS - 1) % BUFFERS
}

/// Il nome della chiave dell'abbinamento nella cassaforte: con i due punti, che il nome di un'app non ha.
const KEY_ID: &str = "sistema:trasmissione";

/// All'avvio, quando la cassaforte risponde: la chiave dell'abbinamento, se c'è, alla rete.
pub fn load() {
    #[cfg(feature = "cast")]
    match crate::memory::kept(KEY_ID, |k| {
        if let Ok(key) = <[u8; 32]>::try_from(k) {
            rusty_net::cast::use_key(key);
        }
    }) {
        Ok(_) => log::info!("trasmissione: c'è un ricevitore abbinato"),
        Err(e) => log::info!("trasmissione: nessun ricevitore abbinato ({e:?})"),
    }
}

/// Un abbinamento appena accettato: la chiave in cassaforte, al posto di quella di prima.
pub fn keep() {
    #[cfg(feature = "cast")]
    if let Some(key) = rusty_net::cast::take_paired() {
        match crate::memory::keep(KEY_ID, &key) {
            Ok(()) => log::info!("trasmissione: abbinamento conservato"),
            Err(e) => log::error!("trasmissione: l'abbinamento non si conserva ({e:?})"),
        }
    }
}

/// A ogni giro: il riquadro a schermo se c'è un codice, via da tutti i buffer se non c'è più.
pub fn sync(panel: &mut Panel) {
    let code = wanted();
    let front = front(panel);
    with(|v| match code {
        Some(c) => {
            if v.painted[front] != Some(c) {
                // Un codice nuovo: i buffer col vecchio tornano puliti, e a schermo si mostra quello nuovo.
                for i in 0..BUFFERS {
                    if i != front && v.painted[i].is_some_and(|p| p != c) {
                        v.clean(panel, i);
                    }
                }
                v.paint(panel, front, c);
            }
        }
        None => {
            v.pressed = None;
            (0..BUFFERS).for_each(|i| v.clean(panel, i));
        }
    });
}

/// Subito prima di `present`: il riquadro nel buffer che sta per andare a schermo.
pub fn before_present(panel: &mut Panel) {
    let Some(code) = wanted() else { return };
    let back = panel.back_index();
    with(|v| v.paint(panel, back, code));
}

/// Subito dopo `present`: il buffer in cui si disegnerà ora torna com'era, prima che ci si disegni.
pub fn after_present(panel: &mut Panel) {
    let back = panel.back_index();
    with(|v| v.clean(panel, back));
}

/// I tocchi, finché il riquadro c'è: si alza il dito su un tasto per rispondere. `true`: i tocchi sono suoi, e chi sta
/// sotto deve vedere uno schermo senza dita.
pub fn touch(panel: &mut Panel, fingers: &TouchState) -> bool {
    if wanted().is_none() {
        return false;
    }
    let finger = fingers.active().first().map(|t| (t.x as i32, t.y as i32));
    let mut answer = None;
    let mut redraw = false;
    with(|v| {
        let on = finger.and_then(|(x, y)| if YES.contains(x, y) { Some(true) } else if NO.contains(x, y) { Some(false) } else { None });
        match (finger, v.pressed) {
            (None, Some(yes)) => {
                answer = Some(yes);
                v.pressed = None;
            }
            (Some(_), was) if was != on => {
                v.pressed = on;
                redraw = true;
            }
            _ => {}
        }
        if redraw {
            // Il tasto sotto il dito si vede premuto subito, nel buffer a schermo.
            let i = front(panel);
            if let Some(c) = v.painted[i] {
                v.paint(panel, i, c);
            }
        }
    });
    #[cfg(feature = "cast")]
    if let Some(yes) = answer {
        rusty_net::cast::answer(yes);
    }
    let _ = answer;
    true
}

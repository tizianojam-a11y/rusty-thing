//! Il pannello del simulatore: una finestra al posto del DSI, il mouse al
//! posto del touch. Implementa gli stessi tratti HAL della scheda.

use minifb::{Key, KeyRepeat, MouseButton, MouseMode, Window, WindowOptions};
use rusty_hal::{Display, Touch, TouchPoint, TouchState};

pub struct SimPanel {
    window: Window,
    w: usize,
    h: usize,
    /// Il back buffer che vede la PPU: RGB565, come sul pannello vero.
    fb: Vec<u16>,
    /// La stessa immagine in 0RGB a 32 bit, il formato che vuole la finestra.
    shown: Vec<u32>,
}

impl SimPanel {
    pub fn open(title: &str, w: usize, h: usize) -> Result<Self, minifb::Error> {
        let mut window = Window::new(title, w, h, WindowOptions::default())?;
        window.set_target_fps(60);
        Ok(Self { window, w, h, fb: vec![0; w * h], shown: vec![0; w * h] })
    }

    /// `false` quando l'utente ha chiuso la finestra o premuto Esc.
    pub fn is_open(&self) -> bool {
        self.window.is_open() && !self.window.is_key_down(Key::Escape)
    }

    /// Tasto premuto in questo frame (senza autorepeat): comandi del simulatore, non input delle app.
    pub fn key_pressed(&self, key: Key) -> bool {
        self.window.is_key_pressed(key, KeyRepeat::No)
    }

    pub fn set_title(&mut self, title: &str) {
        self.window.set_title(title);
    }
}

impl Display for SimPanel {
    type Error = minifb::Error;

    fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    fn back_buffer(&mut self) -> &mut [u16] {
        &mut self.fb
    }

    fn present(&mut self) -> Result<(), Self::Error> {
        for (dst, &p) in self.shown.iter_mut().zip(&self.fb) {
            *dst = rgb565_to_0rgb(p);
        }
        // Aggiorna la finestra e dorme fino al prossimo frame a 60 Hz: il nostro vsync.
        self.window.update_with_buffer(&self.shown, self.w, self.h)
    }
}

impl Touch for SimPanel {
    type Error = core::convert::Infallible;

    fn read(&mut self) -> Result<TouchState, Self::Error> {
        let mut state = TouchState::default();
        if self.window.get_mouse_down(MouseButton::Left) {
            if let Some((x, y)) = self.window.get_mouse_pos(MouseMode::Discard) {
                state.points[0] = TouchPoint { id: 0, x: x as u16, y: y as u16 };
                state.count = 1;
            }
        }
        Ok(state)
    }
}

/// Espande un pixel RGB565 a 8 bit per canale replicando i bit alti.
#[inline]
pub fn rgb565_to_rgb888(p: u16) -> [u8; 3] {
    let r = ((p >> 11) & 0x1F) as u8;
    let g = ((p >> 5) & 0x3F) as u8;
    let b = (p & 0x1F) as u8;
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

#[inline]
fn rgb565_to_0rgb(p: u16) -> u32 {
    let [r, g, b] = rgb565_to_rgb888(p);
    (r as u32) << 16 | (g as u32) << 8 | b as u32
}

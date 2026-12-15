//! rusty-hal: i tratti che separano motori e servizi dall'hardware.
//!
//! Sopra questa linea nessuno conosce registri o finestre: la PPU compone in
//! un [`Display`], il servizio di input legge un [`Touch`]. Sotto ci sono due
//! backend: la scheda (DSI + 2D-DMA, GT911) e il simulatore (finestra + mouse).
//! Gli altri tratti del documento funzionale (AudioOut, NetDevice,
//! BlockDevice) arrivano insieme al motore che li usa.

#![no_std]

/// Larghezza del pannello della JC1060P470C.
pub const SCREEN_W: usize = 1024;
/// Altezza del pannello della JC1060P470C.
pub const SCREEN_H: usize = 600;

/// Un pannello a doppio buffer in RGB565.
///
/// Il ciclo è sempre lo stesso: si compone il frame in [`Display::back_buffer`],
/// poi [`Display::present`] lo porta a schermo e restituisce il controllo al
/// vsync successivo. Sulla scheda `present` è lo swap dei buffer più il
/// trasferimento 2D-DMA; sul simulatore è l'aggiornamento della finestra.
pub trait Display {
    type Error: core::fmt::Debug;

    /// Dimensioni in pixel: `(larghezza, altezza)`.
    fn size(&self) -> (usize, usize);

    /// Il buffer in cui comporre il prossimo frame: `larghezza × altezza`
    /// pixel RGB565, una riga dopo l'altra, senza padding.
    fn back_buffer(&mut self) -> &mut [u16];

    /// Mostra il back buffer e aspetta il vsync.
    fn present(&mut self) -> Result<(), Self::Error>;
}

/// Numero massimo di tocchi contemporanei (il GT911 ne dà 5).
pub const MAX_TOUCHES: usize = 5;

/// Un dito sullo schermo, in pixel del pannello.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct TouchPoint {
    /// Identificatore stabile del dito finché resta appoggiato.
    pub id: u8,
    pub x: u16,
    pub y: u16,
}

/// Fotografia dei tocchi in un istante.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct TouchState {
    pub points: [TouchPoint; MAX_TOUCHES],
    pub count: u8,
}

impl TouchState {
    /// I tocchi attivi.
    #[inline]
    pub fn active(&self) -> &[TouchPoint] {
        &self.points[..(self.count as usize).min(MAX_TOUCHES)]
    }

    /// Il primo tocco, se c'è: quello che basta a chi vuole un puntatore solo.
    #[inline]
    pub fn primary(&self) -> Option<TouchPoint> {
        self.active().first().copied()
    }
}

/// Un controller touch capacitivo.
pub trait Touch {
    type Error: core::fmt::Debug;

    /// Legge lo stato corrente dei tocchi, senza bloccare.
    fn read(&mut self) -> Result<TouchState, Self::Error>;
}

/// Un gamepad in questo istante.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    /// Levetta sinistra e destra: x verso destra, y verso il basso; 0 = ferma.
    pub left: (i16, i16),
    pub right: (i16, i16),
    /// Grilletti, da 0 a 1023.
    pub triggers: (u16, u16),
    /// Un bit per tasto: vedi [`button`].
    pub buttons: u32,
}

pub mod button {
    pub const A: u32 = 1 << 0;
    pub const B: u32 = 1 << 1;
    pub const X: u32 = 1 << 2;
    pub const Y: u32 = 1 << 3;
    pub const LB: u32 = 1 << 4;
    pub const RB: u32 = 1 << 5;
    pub const VIEW: u32 = 1 << 6;
    pub const MENU: u32 = 1 << 7;
    pub const HOME: u32 = 1 << 8;
    pub const LEFT_STICK: u32 = 1 << 9;
    pub const RIGHT_STICK: u32 = 1 << 10;
    pub const SHARE: u32 = 1 << 11;
    pub const UP: u32 = 1 << 12;
    pub const RIGHT: u32 = 1 << 13;
    pub const DOWN: u32 = 1 << 14;
    pub const LEFT: u32 = 1 << 15;
}

impl Pad {
    pub const IDLE: Self = Self { left: (0, 0), right: (0, 0), triggers: (0, 0), buttons: 0 };
}

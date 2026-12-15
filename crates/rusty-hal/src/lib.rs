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

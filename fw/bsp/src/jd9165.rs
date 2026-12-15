//! Pannello 7" 1024x600 con controller JD9165 della Guition JC1060P470C_I_W_Y (scheda V3).
//!
//! Nessun valore qui è inventato: tutto è letto dal dump del firmware di fabbrica
//! (`factory/factory.bin`, SHA-256 in `factory/factory.sha256`) e combacia con il modello
//! "JC1060P470-V2" di ESPHome (`esphome/components/mipi_dsi/models/guition.py`).
//!
//! Dove sta ogni dato nel dump (offset nel file; l'app parte a 0x20000):
//! - tabella di inizializzazione: 60 voci da 16 byte a 0x86e88 (indirizzo 0x48246e88), passata a
//!   `esp_lcd_new_panel_jd9165` da `bsp_display_new` (codice a 0x47ca32);
//! - bus DSI: 2 linee dati, 750 Mbps (float a 0x87250), LDO canale 3 a 2500 mV;
//! - temporizzazioni DPI e clock a 52 MHz: costanti immediate nella stessa funzione;
//! - reset del pannello su GPIO0, attivo basso; retroilluminazione su GPIO23 con PWM a 20 kHz
//!   (`bsp_display_brightness_init`, codice a 0x47c8e4).

/// Pixel visibili per riga.
pub const WIDTH: usize = 1024;
/// Righe visibili.
pub const HEIGHT: usize = 600;

/// Linee dati MIPI D-PHY.
pub const LANES: u8 = 2;
/// Velocità di ogni linea dati, in Mbps.
pub const LANE_MBPS: f32 = 750.0;
/// Clock dei pixel, in MHz. Il firmware di fabbrica chiede 52 MHz, ma il P4 li ricava da 240 MHz
/// con un divisore intero: 240 / 5 = 48 MHz reali. Va dichiarato il valore reale, perché esp-hal
/// calcola la durata della riga dell'host DSI da questo numero: con 52 l'host legge la riga un po'
/// più in fretta di quanto il ponte la scriva e il buffer dei pixel si svuota a ogni quadro
/// (`int_st1.dpi_buff_pld_under`).
pub const PIXEL_CLOCK_MHZ: f32 = 48.0;

/// Impulso di sincronismo orizzontale, in pixel.
pub const HSYNC: u32 = 24;
/// Portico posteriore orizzontale, in pixel.
pub const HBP: u32 = 136;
/// Portico anteriore orizzontale, in pixel. Di fabbrica 160 (a 52 MHz nominali); qui 96, così la
/// riga è di 1280 pixel e dura esattamente 2500 cicli di clock della linea DSI (1280 / 48 MHz =
/// 2500 / 93,75 MHz): host e ponte restano in passo. 48 MHz / (1280 x 635) = 59,06 quadri/s.
pub const HFP: u32 = 96;
/// Impulso di sincronismo verticale, in righe.
pub const VSYNC: u32 = 2;
/// Portico posteriore verticale, in righe.
pub const VBP: u32 = 21;
/// Portico anteriore verticale, in righe.
pub const VFP: u32 = 12;

/// Sequenza di reset di `panel_jd9165_reset` (esp_lcd_jd9165.c): pin alto 5 ms, basso 10 ms,
/// alto 120 ms prima del primo comando.
pub const RESET_HIGH_MS: u32 = 5;
/// Durata dell'impulso basso di reset.
pub const RESET_LOW_MS: u32 = 10;
/// Attesa dopo il rilascio del reset.
pub const RESET_WAIT_MS: u32 = 120;

/// MADCTL (0x36) = 0x00: ordine RGB, nessuno specchio. `panel_jd9165_init` lo manda prima della
/// tabella.
pub const MADCTL: (u8, &[u8]) = (0x36, &[0x00]);

/// Comandi di inizializzazione: (comando, parametri, attesa in ms dopo il comando).
///
/// Le ultime tre voci sono formato pixel a 16 bit (0x3A = 0x55), SLPOUT (0x11) e DISPON (0x29).
pub const INIT: &[(u8, &[u8], u32)] = &[
    (0x30, &[0x00], 0),
    (0xF7, &[0x49, 0x61, 0x02, 0x00], 0),
    (0x30, &[0x01], 0),
    (0x04, &[0x0C], 0),
    (0x05, &[0x08], 0),
    (0x0B, &[0x11], 0),
    (0x20, &[0x04], 0),
    (0x1F, &[0x05], 0),
    (0x23, &[0x38], 0),
    (0x28, &[0x18], 0),
    (0x29, &[0x29], 0),
    (0x2A, &[0x01], 0),
    (0x2B, &[0x29], 0),
    (0x2C, &[0x01], 0),
    (0x30, &[0x02], 0),
    (0x00, &[0x05], 0),
    (0x01, &[0x22], 0),
    (0x02, &[0x08], 0),
    (0x03, &[0x12], 0),
    (0x04, &[0x16], 0),
    (0x05, &[0x64], 0),
    (0x06, &[0x00], 0),
    (0x07, &[0x00], 0),
    (0x08, &[0x78], 0),
    (0x09, &[0x00], 0),
    (0x0A, &[0x04], 0),
    (0x0B, &[0x16, 0x17, 0x0B, 0x0D, 0x0D, 0x0D, 0x11, 0x10, 0x07, 0x07, 0x09], 0),
    (0x0C, &[0x09, 0x1E, 0x1E, 0x1C, 0x1C, 0x0D, 0x0D, 0x0D, 0x0D, 0x0D, 0x0D], 0),
    (0x0D, &[0x0A, 0x05, 0x0B, 0x0D, 0x0D, 0x0D, 0x11, 0x10, 0x06, 0x06, 0x08], 0),
    (0x0E, &[0x08, 0x1F, 0x1F, 0x1D, 0x1D, 0x0D, 0x0D, 0x0D, 0x0D, 0x0D, 0x0D], 0),
    (0x0F, &[0x0A, 0x05, 0x0D, 0x0B, 0x0D, 0x0D, 0x11, 0x10, 0x1D, 0x1D, 0x1F], 0),
    (0x10, &[0x1F, 0x08, 0x08, 0x06, 0x06, 0x0D, 0x0D, 0x0D, 0x0D, 0x0D, 0x0D], 0),
    (0x11, &[0x16, 0x17, 0x0D, 0x0B, 0x0D, 0x0D, 0x11, 0x10, 0x1C, 0x1C, 0x1E], 0),
    (0x12, &[0x1E, 0x09, 0x09, 0x07, 0x07, 0x0D, 0x0D, 0x0D, 0x0D, 0x0D, 0x0D], 0),
    (0x13, &[0x00, 0x00, 0x00, 0x00], 0),
    (0x14, &[0x00, 0x00, 0x41, 0x41], 0),
    (0x15, &[0x00, 0x00, 0x00, 0x00], 0),
    (0x17, &[0x00], 0),
    (0x18, &[0x85], 0),
    (0x19, &[0x06, 0x09], 0),
    (0x1A, &[0x05, 0x08], 0),
    (0x1B, &[0x0A, 0x04], 0),
    (0x26, &[0x00], 0),
    (0x27, &[0x00], 0),
    (0x30, &[0x06], 0),
    (0x12, &[0x3F, 0x25, 0x27, 0x35, 0x1D, 0x1B, 0x1B, 0x1A, 0x18, 0x0A, 0x2A, 0x21, 0x19, 0x30], 0),
    (0x13, &[0x3F, 0x26, 0x27, 0x35, 0x1E, 0x1C, 0x1C, 0x1A, 0x18, 0x0B, 0x2A, 0x21, 0x19, 0x30], 0),
    (0x30, &[0x0A], 0),
    (0x02, &[0x4F], 0),
    (0x0B, &[0x40], 0),
    (0x30, &[0x0D], 0),
    (0x0D, &[0x04], 0),
    (0x10, &[0x05], 0),
    (0x11, &[0x0C], 0),
    (0x12, &[0x05], 0),
    (0x13, &[0x0C], 0),
    (0x30, &[0x00], 0),
    (0x3A, &[0x55], 0),
    (0x11, &[0x00], 120),
    (0x29, &[0x00], 20),
];

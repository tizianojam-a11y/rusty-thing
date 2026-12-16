//! Ciò che resta nella flash e si legge da lì, senza copia: i programmi delle app.
//!
//! esp-hal porta in PSRAM il firmware e poi toglie la flash dagli indirizzi (`vendor/esp-hal/src/psram/code_in_psram.rs`).
//! Qui si rimettono, una volta sola e per sempre, le pagine che servono, agli indirizzi che dà loro il linker.

use core::ops::Range;
use esp_hal::{
    Blocking,
    flash::{Error, Flash},
    system::Cpu,
};
use rusty_settings::SECTOR;

/// La finestra della flash, e le sue pagine: TRM, "System and Memory"; `soc/ext_mem_defs.h` di ESP-IDF, 1024 voci da 64 KB.
const WINDOW: Range<u32> = 0x4000_0000..0x4400_0000;
const PAGE: u32 = 0x1_0000;
/// Primo byte di un firmware: `ESP_IMAGE_HEADER_MAGIC`, `esp_app_format.h` di ESP-IDF.
const IMAGE: u32 = 0xE9;

/// Mette al loro posto gli indirizzi `span`, che nel firmware stanno nel segmento lasciato in flash. Va chiamata prima di
/// accendere il secondo core. `false` se quel segmento non c'è.
///
/// Chi legge da qui non lo fa mentre qualcuno scrive la flash: la memoria non risponderebbe.
pub fn map(flash: &mut Flash<'static, Blocking>, span: Range<u32>) -> Result<bool, Error> {
    assert_eq!(Cpu::current(), Cpu::ProCpu);
    assert!(span.start >= WINDOW.start && span.end <= WINDOW.end);
    let Some(app) = crate::settings::firmware(flash)? else { return Ok(false) };
    // `esp_image_header_t`, 24 byte: sigla, quanti segmenti... Poi ogni segmento: indirizzo, lunghezza, dati.
    let mut head = [0; 2];
    flash.read(app, &mut head[..1])?;
    if head[0] & 0xFF != IMAGE {
        return Ok(false);
    }
    let (mut at, count) = (app + 24, head[0] >> 8 & 0xFF);
    for _ in 0..count {
        flash.read(at, &mut head)?;
        let [address, len] = head;
        at += 8;
        if address <= span.start && span.end <= address.saturating_add(len) {
            // Il programma d'avvio lo pretende già: pagina e indirizzo vanno di pari passo.
            assert!(address % PAGE == at % PAGE);
            put(span, at - address % PAGE, address / PAGE);
            return Ok(true);
        }
        at += len;
    }
    Ok(false)
}

/// `from`: dove sta nella flash la pagina che va al posto `first`.
fn put(span: Range<u32>, from: u32, first: u32) {
    const { assert!(PAGE.is_multiple_of(SECTOR)) };
    // SAFETY: è il registro della tabella, fatto di due parti: prima il numero della voce, poi il contenuto. Gira un core solo,
    // a interruzioni spente. Le voci sono di indirizzi che nessuno usa: esp-hal ha tolto la flash, svuotando le cache di ogni
    // pagina, e il resto del firmware non la legge mai per indirizzo.
    critical_section::with(|_| unsafe {
        let spi = &*esp32p4::SPI0::ptr();
        for page in span.start / PAGE..span.end.div_ceil(PAGE) {
            // `mmu_ll_write_entry` di ESP-IDF (`hal/esp32p4/include/hal/mmu_ll.h`), come `set_flash_entry` di esp-hal.
            spi.mmu_item_index().write(|w| w.bits(page - WINDOW.start / PAGE));
            spi.mmu_item_content().write(|w| w.paddr().bits((from / PAGE + page - first) as u16).valid().set_bit());
        }
    });
}

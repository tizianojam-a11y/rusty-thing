//! La cache L2, quella che sta davanti a flash e PSRAM.
//!
//! Il programma d'avvio portato da espflash 4.7 la accende a 128 KB, mentre esp-hal 1.3.0 ne
//! riserva 256 (`l2-cache-size` in `esp_config.yml`): metà resterebbe memoria persa. Verificato sulla
//! scheda: all'ingresso di `main` il registro della dimensione vale 0x200, cioè 128 KB.

use esp_hal::{dma::aligned::DmaAlignedMut, system::Cpu};

/// Bit di `L2_CACHE_CACHESIZE_CONF` (PAC): 9 = 128 KB, 10 = 256, 11 = 512. Sono anche i valori che
/// vuole la funzione della ROM (`cache_size_t`, `esp_rom/esp32p4/include/esp32p4/rom/cache.h`).
const SIZE_256K: u32 = 10;
/// Righe da 64 byte (3) o da 128 (4), allo stesso modo. Con 128 la PSRAM rende quasi il doppio: il
/// costo di cercare una riga è lo stesso, e ne arriva più roba (docs/bench/bench.md).
const LINE_128: u32 = 4;
/// Un buffer in memoria esterna che un DMA scrive deve cominciare e finire su un multiplo di questi
/// byte: buttare via una riga a metà porterebbe con sé i dati del vicino.
pub const LINE_BYTES: usize = 128;
/// ESP-IDF passa il numero 8, non la voce dell'elenco (`esp_hal_cache/cache_hal.c`).
const WAYS: u32 = 8;
const L1_DATA: u32 = 1 << 4;
const L2: u32 = 1 << 5;

// SAFETY: funzioni della ROM del chip, con le firme che dichiara ESP-IDF (`esp32p4/rom/cache.h`); il linker ne mette
// gli indirizzi. Non leggono memoria di Rust: i parametri sono numeri.
unsafe extern "C" {
    fn Cache_WriteBack_All(map: u32);
    fn Cache_Set_L2_Cache_Mode(size: u32, ways: u32, line: u32);
    fn Cache_Invalidate_All(map: u32);
}

/// Porta la cache a 256 KB. Va chiamata all'avvio, prima di accendere il secondo core e di dare
/// memoria esterna a un DMA.
///
/// Il codice gira dalla RAM interna: quello in PSRAM passa proprio dalla cache che qui si svuota.
#[esp_hal::ram]
pub fn enlarge() {
    assert_eq!(Cpu::current(), Cpu::ProCpu);
    critical_section::with(|_| {
        // SAFETY: gira un core solo, a interruzioni spente. Prima si salva in memoria ciò che le
        // cache hanno di nuovo, poi si cambia la disposizione e si butta il contenuto vecchio. I
        // 128 KB che si aggiungono (da 0x4FF2_0000) li riserva già il linker di esp-hal.
        unsafe {
            Cache_WriteBack_All(L1_DATA);
            Cache_WriteBack_All(L2);
            Cache_Set_L2_Cache_Mode(SIZE_256K, WAYS, LINE_128);
            Cache_Invalidate_All(L2);
        }
    });
}

/// Butta ciò che le cache ricordano di questa PSRAM: la scriverà un DMA.
///
/// Passa da esp-hal, e non dalla funzione della ROM, perché il circuito che pulisce le cache è uno per
/// i due core e il lucchetto che lo protegge lo ha lei. Senza, due pulizie insieme si rovinano a
/// vicenda: alla camera succedeva una volta ogni 3000 quadri.
///
/// Inizio e lunghezza sono multipli di [`LINE_BYTES`], o si perderebbero i dati del vicino.
pub fn discard(memory: &mut [u8]) {
    DmaAlignedMut::new(memory).expect("righe di cache intere").invalidate();
}

//! I caratteri delle app che scrivono: Inter in quattro facce, regolare, grassetto, corsivo e grassetto corsivo. Stavano dentro
//! ogni app che li usa, mezzo MB per sette app; ora stanno qui una volta sola, e ogni app li vede in sola lettura
//! ([`rusty_abi::Start::fonts`]). Le mette in fila `build.rs`.

include!(concat!(env!("OUT_DIR"), "/fonts.rs"));

const SIZE: usize = include_bytes!(concat!(env!("OUT_DIR"), "/fonts.bin")).len();

/// Allineato alla grana della PMP, e lungo un multiplo: è una regione dell'app.
#[repr(C, align(128))]
struct Shelf([u8; SIZE]);

/// Avviato dal PC sta in PSRAM con i programmi delle app; dalla flash va copiato in PSRAM, perché un'app non deve mai leggere la
/// flash mentre il sistema ci scrive.
#[cfg_attr(feature = "usb-boot", unsafe(link_section = ".apps"))]
static SHELF: Shelf = Shelf(*include_bytes!(concat!(env!("OUT_DIR"), "/fonts.bin")));

pub fn shelf() -> &'static [u8] {
    &SHELF.0
}

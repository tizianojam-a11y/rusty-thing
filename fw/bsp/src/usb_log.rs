//! Log sulla USB-Serial/JTAG del P4 (COM3 sul PC).
//!
//! Non si usa `esp_log::init_usb!`: il suo trasmettitore aspetta fino a 50 ms che il PC legga, con
//! le interruzioni bloccate. Se nessuno legge la seriale sono più di due quadri: il DMA del display
//! esaurisce i suoi due descrittori, che l'interruzione di fine quadro deve rinnovare, e si ferma
//! per sempre. Con 2 ms il messaggio si perde, l'immagine no.

use esp_hal::{
    Blocking,
    peripherals::{GPIO24, GPIO25, USB_DEVICE},
    time::Duration,
    usb::usb_serial_jtag::{Config, TxConfig, UsbSerialJtag, UsbSerialJtagTx},
};
use static_cell::StaticCell;

/// Da chiamare una volta sola: alla seconda va in panico.
pub fn init(usb: USB_DEVICE<'static>, dp: GPIO25<'static>, dm: GPIO24<'static>) {
    static TX: StaticCell<UsbSerialJtagTx<'static, Blocking>> = StaticCell::new();
    let (_, mut tx) = UsbSerialJtag::new(usb, dp, dm, Config::default())
        .expect("USB-Serial/JTAG non disponibile")
        .split();
    tx.apply_config(&TxConfig::default().with_timeout(Duration::from_millis(2)))
        .expect("configurazione della seriale rifiutata");
    esp_log::init(TX.init(tx));
}

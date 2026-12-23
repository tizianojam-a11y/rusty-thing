//! Log sulla USB-Serial/JTAG del P4 (COM3 sul PC).
//!
//! Scrivere direttamente sulla USB terrebbe fermo il core finché il PC non legge: coi 50 ms del
//! trasmettitore di esp-hal il DMA del display si ferma per sempre (successo davvero), e anche 2 ms
//! sono un ottavo di quadro. Qui la riga finisce in un anello di memoria, e la spedisce [`pump`] da un
//! task poco urgente.
//!
//! La riga si compone sulla pila di chi scrive, a interruzioni accese: spente restano solo per
//! copiarla nell'anello. `esp_log` le tiene spente, e l'altro core fermo, per tutta la composizione.
//!
//! Finché `pump` non parte, e dopo un panico, si scrive direttamente.

use core::{
    cell::RefCell,
    fmt::{self, Write as _},
    sync::atomic::{AtomicBool, Ordering},
};
use critical_section::Mutex;
use esp_hal::{
    Blocking,
    peripherals::{GPIO24, GPIO25, USB_DEVICE},
    time::{Duration, Instant},
    usb::usb_serial_jtag::{Config, TxConfig, UsbSerialJtag, UsbSerialJtagTx},
};
use rusty_kernel::channel::Channel;

/// Quanto testo può restare in attesa: circa quaranta righe.
const RING: usize = 4096;
/// Un pacchetto USB.
const PACKET: usize = 64;

struct Ring {
    bytes: [u8; RING],
    head: usize,
    len: usize,
    lost: usize,
}

static QUEUE: Mutex<RefCell<Ring>> = Mutex::new(RefCell::new(Ring { bytes: [0; RING], head: 0, len: 0, lost: 0 }));
static TX: Mutex<RefCell<Option<UsbSerialJtagTx<'static, Blocking>>>> = Mutex::new(RefCell::new(None));
/// `true` quando c'è [`pump`] a spedire.
static QUEUED: AtomicBool = AtomicBool::new(false);
/// `true` mentre [`pump`] ha un pacchetto in mano.
static SENDING: AtomicBool = AtomicBool::new(false);
/// Avvisa `pump` che c'è testo. Un posto basta: lei svuota tutto.
static TEXT: Channel<(), 1> = Channel::new();

/// Una riga, mentre la si compone. Se è più lunga parte a pezzi, e l'altro core può infilarsi in mezzo.
struct Line {
    text: [u8; 200],
    len: usize,
}

impl Line {
    fn flush(&mut self) {
        let text = &self.text[..self.len];
        if QUEUED.load(Ordering::Acquire) { push(text) } else { send(text) }
        self.len = 0;
    }
}

impl fmt::Write for Line {
    fn write_str(&mut self, mut s: &str) -> fmt::Result {
        while !s.is_empty() {
            let mut n = s.len().min(self.text.len() - self.len);
            while !s.is_char_boundary(n) {
                n -= 1;
            }
            if n == 0 {
                self.flush();
                continue;
            }
            self.text[self.len..][..n].copy_from_slice(&s.as_bytes()[..n]);
            (self.len, s) = (self.len + n, &s[n..]);
        }
        Ok(())
    }
}

struct Logger;

impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        // Finché il chip radio si avvia i primi comandi falliscono, ed è previsto: i guasti li segnala
        // il servizio di rete.
        m.level() <= if m.target().starts_with("esp_hal::sdmmc") { log::Level::Error } else { log::Level::Info }
    }

    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            let mut line = Line { text: [0; 200], len: 0 };
            // `Line` non fallisce mai; potrebbe un argomento, e allora la riga resta a metà.
            let _ = writeln!(line, "{} - {}", r.level(), r.args());
            line.flush();
            if QUEUED.load(Ordering::Acquire) {
                let _ = TEXT.try_send(());
            }
        }
    }

    fn flush(&self) {}
}

/// Quanti byte ci stanno ancora nell'anello: chi scrive molto aspetta che ce ne sia, invece di perderne.
pub fn room() -> usize {
    critical_section::with(|cs| RING - QUEUE.borrow_ref(cs).len)
}

/// Accoda ciò che ci sta; il resto si perde e si conta.
fn push(text: &[u8]) {
    critical_section::with(|cs| {
        let r = &mut *QUEUE.borrow_ref_mut(cs);
        let n = text.len().min(RING - r.len);
        let at = (r.head + r.len) % RING;
        let (a, b) = text[..n].split_at(n.min(RING - at));
        r.bytes[at..][..a.len()].copy_from_slice(a);
        r.bytes[..b.len()].copy_from_slice(b);
        r.len += n;
        r.lost += text.len() - n;
    });
}

fn pop(out: &mut [u8; PACKET]) -> &[u8] {
    critical_section::with(|cs| {
        let r = &mut *QUEUE.borrow_ref_mut(cs);
        // Fino alla fine dell'anello: il resto al giro dopo.
        let n = r.len.min(PACKET).min(RING - r.head);
        out[..n].copy_from_slice(&r.bytes[r.head..][..n]);
        r.head = (r.head + n) % RING;
        r.len -= n;
        &out[..n]
    })
}

/// Scrive sulla USB a interruzioni spente: solo all'avvio e in un panico.
fn send(text: &[u8]) {
    critical_section::with(|cs| {
        if let Some(tx) = TX.borrow_ref_mut(cs).as_mut() {
            // Se il PC non legge il testo si perde: non c'è a chi dirlo.
            let _ = embedded_io::Write::write_all(tx, text).and_then(|()| embedded_io::Write::flush(tx));
        }
    });
}

/// Da chiamare una volta sola: alla seconda va in panico.
pub fn init(usb: USB_DEVICE<'static>, dp: GPIO25<'static>, dm: GPIO24<'static>) {
    let (_, mut tx) = UsbSerialJtag::new(usb, dp, dm, Config::default())
        .expect("USB-Serial/JTAG non disponibile")
        .split();
    tx.apply_config(&TxConfig::default().with_timeout(Duration::from_millis(2)))
        .expect("configurazione della seriale rifiutata");
    critical_section::with(|cs| TX.borrow_ref_mut(cs).replace(tx));
    log::set_logger(&Logger).expect("log già avviato");
    log::set_max_level(log::LevelFilter::Info);
}

/// Spedisce i messaggi, per sempre. Va eseguita da un task a bassa priorità: mentre aspetta il PC
/// tiene occupata la CPU, ma chiunque può interromperla.
pub async fn pump() -> ! {
    let mut tx = critical_section::with(|cs| TX.borrow_ref_mut(cs).take()).expect("log non inizializzato, o già avviato");
    QUEUED.store(true, Ordering::Release);
    let mut packet = [0; PACKET];
    loop {
        loop {
            // SeqCst, qui e nel panico: o lui vede il pacchetto in corso, o qui si vede il panico.
            SENDING.store(true, Ordering::SeqCst);
            if !QUEUED.load(Ordering::SeqCst) {
                SENDING.store(false, Ordering::SeqCst);
                core::future::pending::<()>().await;
            }
            let text = pop(&mut packet);
            let done = text.is_empty();
            let _ = if done { embedded_io::Write::flush(&mut tx) } else { embedded_io::Write::write_all(&mut tx, text) };
            SENDING.store(false, Ordering::SeqCst);
            if done {
                break;
            }
        }
        let lost = critical_section::with(|cs| core::mem::take(&mut QUEUE.borrow_ref_mut(cs).lost));
        if lost > 0 {
            log::warn!("log: persi {lost} byte");
        }
        TEXT.recv().await;
    }
}

/// La chiama `esp-backtrace` (feature `custom-pre-backtrace`) all'inizio di un panico, nei firmware di prova.
#[unsafe(no_mangle)]
extern "Rust" fn custom_pre_backtrace() {
    direct();
}

/// Si torna a scrivere direttamente, prima ciò che era in coda. Da qui in poi non gira più nessun task.
pub fn direct() {
    if !QUEUED.swap(false, Ordering::SeqCst) {
        return;
    }
    // Se `pump` gira sull'altro core finisce il suo pacchetto, in 2 ms al massimo; se è su questo
    // è ferma per sempre, e non la si aspetta oltre.
    let start = Instant::now();
    while SENDING.load(Ordering::SeqCst) && start.elapsed() < Duration::from_millis(5) {}
    // SAFETY: la periferica era di `pump`, che da qui in poi non la tocca più.
    let usb = unsafe { (USB_DEVICE::steal(), GPIO25::steal(), GPIO24::steal()) };
    if let Ok(port) = UsbSerialJtag::new(usb.0, usb.1, usb.2, Config::default()) {
        let (_, tx) = port.split();
        critical_section::with(|cs| TX.borrow_ref_mut(cs).replace(tx));
    }
    let mut packet = [0; PACKET];
    loop {
        let text = pop(&mut packet);
        if text.is_empty() {
            break;
        }
        send(text);
    }
}

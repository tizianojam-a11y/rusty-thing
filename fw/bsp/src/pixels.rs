//! Immagini spostate dall'hardware mentre la CPU dorme: il 2D-DMA copia un rettangolo, la PPA lo
//! rimpicciolisce.
//!
//! esp-hal 1.3.0 ha la PPA ma aspetta girando a vuoto, 13 ms per un quadro della camera, e non ha la
//! copia. I registri e il loro ordine vengono da lì (`ppa/srm.rs`, `dma2d.rs`) e, per la copia da
//! memoria a memoria, da ESP-IDF 5.5 (`hal/dma2d_ll.h`, `soc/dma2d_channel.h`).
//!
//! Nessuna delle immagini passa dalla cache: le scrivono e le leggono solo i DMA.

use crate::cache;
use core::{
    future::poll_fn,
    sync::atomic::{AtomicBool, Ordering, fence},
    task::Poll,
};
use embassy_sync::waitqueue::AtomicWaker;
use esp_hal::{
    Blocking, handler,
    interrupt::{self, InterruptHandler},
    peripherals::{DMA2D_RX_CH1, DMA2D_RX_CH2, DMA2D_TX_CH1, DMA2D_TX_CH2, Interrupt, PPA},
    ppa::srm::Srm,
    ram,
};
use esp32p4::{DMA2D, PPA as PpaRegs, dma2d, ppa};

/// Un'immagine RGB565 in PSRAM che tocca solo l'hardware: la CPU non ha modo di leggerla.
pub struct Image {
    at: *mut u8,
    width: usize,
    height: usize,
}

// SAFETY: è il solo proprietario della sua memoria, e non appartiene a un core in particolare.
unsafe impl Send for Image {}

impl Image {
    pub const fn bytes(width: usize, height: usize) -> usize {
        // Righe di cache intere, per non averne in comune col vicino.
        (width * height * 2).next_multiple_of(cache::LINE_BYTES)
    }

    /// Toglie dall'inizio di `memory` ciò che le serve.
    pub fn take(memory: &mut &'static mut [u8], width: usize, height: usize) -> Self {
        let all = core::mem::take(memory);
        let skip = all.as_ptr().align_offset(cache::LINE_BYTES);
        let (mine, rest) = all[skip..].split_at_mut(Self::bytes(width, height));
        *memory = rest;
        cache::discard(mine);
        Self { at: mine.as_mut_ptr(), width, height }
    }

    pub(crate) fn pointer(&mut self) -> *mut u8 {
        self.at
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// I suoi byte, ma solo per un chip che li legge col DMA, come il JPEG: la CPU non li guarda mai.
    pub(crate) fn bytes_for_chip(&self) -> &[u8] {
        // SAFETY: la memoria è dell'immagine, lunga così; chi la riceve la passa solo all'hardware.
        unsafe { core::slice::from_raw_parts(self.at, self.width * self.height * 2) }
    }
}

/// Gli avvisi del lato che scrive (`dma2d_ll.h`): fine, e i tre errori.
pub(crate) const ENDED: u32 = 1 << 1;
const FAILED: u32 = 1 << 2 | 1 << 3 | 1 << 10;

static WAITING: [AtomicWaker; 3] = [const { AtomicWaker::new() }; 3];

pub(crate) fn dma() -> &'static dma2d::RegisterBlock {
    // SAFETY: indirizzo del PAC, sempre mappato. Ogni [`Channel`] tocca solo i registri del suo canale.
    unsafe { &*DMA2D::PTR }
}

fn engine() -> &'static ppa::RegisterBlock {
    // SAFETY: come `dma`. Lo usa solo chi ha il singleton PPA, cioè [`Shrink`].
    unsafe { &*PpaRegs::PTR }
}

fn arrived<const CH: usize>() {
    // SAFETY: zero spegne tutti gli avvisi del canale: lo stato resta, e lo guarda chi aspettava.
    dma().in_int_ena_ch(CH).write(|w| unsafe { w.bits(0) });
    WAITING[CH].wake();
}

#[handler]
pub(crate) fn arrived_0() {
    arrived::<0>();
}

#[handler]
fn arrived_2() {
    arrived::<2>();
}

#[handler]
fn arrived_1() {
    arrived::<1>();
}

/// Byte per punto nel descrittore (`DMA2D_DESCRIPTOR_PBYTE_*` in `hal/dma2d_types.h` di ESP-IDF): 1,5 e 2.
const PBYTE_1B5: u32 = 2;
const PBYTE_2B0: u32 = 3;

/// Un rettangolo grande `block` in `offset` di un'immagine `width` × `height`, con `pbyte` byte per punto.
#[derive(Clone, Copy)]
struct Area {
    at: *mut u8,
    width: usize,
    height: usize,
    block: (usize, usize),
    offset: (usize, usize),
    pbyte: u32,
}

impl Area {
    /// Il descrittore del 2D-DMA, come `Descriptor` in `ppa/srm.rs` di esp-hal.
    fn encode(self) -> [u32; 8] {
        const DMA2D_EOF_OWNER: u32 = 7 << 29;
        [
            (self.block.1 | self.block.0 << 14) as u32 | DMA2D_EOF_OWNER,
            (self.height | self.width << 14) as u32 | self.pbyte << 28,
            (self.offset.1 | self.offset.0 << 14) as u32,
            self.at as u32,
            0,
            0,
            0,
            0,
        ]
    }
}

/// I due descrittori di ogni canale. Non passano dalla cache: il DMA legge quello che c'è scritto, e
/// non serve la pulizia, che è un circuito solo per i due core e si fa a interruzioni spente.
#[ram(unstable(uncached))]
static mut LINKS: [[[u32; 8]; 2]; 3] = [[[0; 8]; 2]; 3];

/// Dove il DMA vede un descrittore. La CPU scrive dalla porta senza cache (0x8FF0_0000, manuale tabella
/// 9.3-1); lui conosce solo quella normale della stessa memoria (0x4FF0_0000), e l'altra la rifiuta.
pub(crate) fn for_dma(link: *const [u32; 8]) -> u32 {
    link as u32 - 0x4000_0000
}

/// Che cosa ha segnalato il 2D-DMA: gli avvisi dei due lati, e i conti degli errori del bus.
#[derive(Debug)]
#[allow(dead_code, reason = "si legge nei registri del sistema")]
pub struct Fault {
    write: u32,
    read: u32,
    bus: u32,
}

/// Un canale che legge e uno che scrive, con lo stesso numero.
pub(crate) struct Channel<const CH: usize>;

/// Un lavoro in corso. Se chi aspetta rinuncia, il canale si ferma prima di restituire la memoria.
struct Running<const CH: usize>;

impl<const CH: usize> Drop for Running<CH> {
    fn drop(&mut self) {
        Channel::<CH>::reset();
    }
}

impl<const CH: usize> Channel<CH> {
    fn new(line: Interrupt, handler: InterruptHandler) -> Self {
        interrupt::bind_handler(line, handler);
        Self
    }

    /// `Channels::reset` di esp-hal, meno ciò che qui non si usa.
    pub(crate) fn reset() {
        let d = dma();
        d.out_link_conf_ch(CH).modify(|_, w| w.outlink_stop_ch().set_bit());
        d.in_link_conf_ch(CH).modify(|_, w| w.inlink_stop_ch().set_bit());
        d.out_conf0_ch(CH).modify(|_, w| w.out_cmd_disable_ch().set_bit());
        d.in_conf0_ch(CH).modify(|_, w| w.in_cmd_disable_ch().set_bit());
        // Le raffiche già partite devono arrivare prima di azzerare.
        while d.out_state_ch(CH).read().out_reset_avail_ch().bit_is_clear() || d.in_state_ch(CH).read().in_reset_avail_ch().bit_is_clear() {}
        d.out_conf0_ch(CH).modify(|_, w| w.out_rst_ch().set_bit());
        d.in_conf0_ch(CH).modify(|_, w| w.in_rst_ch().set_bit());
        d.out_conf0_ch(CH).modify(|_, w| w.out_rst_ch().clear_bit());
        d.in_conf0_ch(CH).modify(|_, w| w.in_rst_ch().clear_bit());
        d.out_conf0_ch(CH).reset();
        d.in_conf0_ch(CH).reset();
        d.out_peri_sel_ch(CH).reset();
        d.in_peri_sel_ch(CH).reset();
        // SAFETY: azzera gli avvisi di questi due canali, e quelli soli.
        unsafe {
            d.in_int_ena_ch(CH).write(|w| w.bits(0));
            d.out_int_clr_ch(CH).write(|w| w.bits(u32::MAX));
            d.in_int_clr_ch(CH).write(|w| w.bits(u32::MAX));
        }
    }

    /// Sposta da `from` a `to`, passando dalla periferica `via`. `begin` la avvia, a canali già partiti.
    ///
    /// # Safety
    /// Le due aree stanno nella loro memoria, che fino alla fine nessun altro scrive.
    async unsafe fn run(&mut self, from: Area, to: Area, via: u8, begin: impl FnOnce()) -> Result<(), Fault> {
        // SAFETY: lo promette chi chiama, e il lavoro finisce qui dentro.
        let running = unsafe { Self::start(from, to, via, (34, 34), begin) };
        Self::finish(running).await
    }

    /// Aspetta la fine del lavoro di [`Self::start`].
    async fn finish(running: Running<CH>) -> Result<(), Fault> {
        let seen = Self::wait(ENDED | FAILED).await;
        let fault = Self::fault(seen);
        drop(running);
        if seen & FAILED != 0 { Err(fault) } else { Ok(()) }
    }

    /// Avvia il lavoro di [`Self::run`] e torna subito; `block` sono i pezzi che la PPA chiede. Il lavoro si ferma
    /// quando il risultato va via.
    ///
    /// # Safety
    /// Le due aree stanno nella loro memoria, che nessun altro scrive finché il risultato c'è; e un canale fa un
    /// lavoro alla volta.
    unsafe fn start(from: Area, to: Area, via: u8, block: (u32, u32), begin: impl FnOnce()) -> Running<CH> {
        // Da memoria a memoria valgono i numeri da 4 a 7. La PPA è 1, e i pezzi li chiede lei.
        let alone = via >= 4;
        let d = dma();
        Self::reset();
        // SAFETY: ogni canale ha i suoi, il prestito `&mut self` ne fa partire uno alla volta, e il
        // canale è appena stato fermato: non li legge più nessuno.
        let links = unsafe {
            let links = (&raw mut LINKS[CH]).cast::<[u32; 8]>();
            links.write_volatile(from.encode());
            links.add(1).write_volatile(to.encode());
            links
        };
        // SAFETY: valori di `srm.rs`: raffiche da 128 byte (4), nessun macroblocco (3), e per la PPA
        // pezzi da 34 × 34.
        unsafe {
            d.out_peri_sel_ch(CH).write(|w| w.out_peri_sel_ch().bits(via));
            d.in_peri_sel_ch(CH).write(|w| w.in_peri_sel_ch().bits(via));
            d.out_conf0_ch(CH).modify(|_, w| {
                w.out_dscr_port_en_ch().bit(!alone);
                w.out_page_bound_en_ch().set_bit();
                w.out_mem_burst_length_ch().bits(4);
                w.out_macro_block_size_ch().bits(3);
                w.outdscr_burst_en_ch().set_bit()
            });
            d.in_conf0_ch(CH).modify(|_, w| {
                w.in_mem_trans_en_ch().bit(alone);
                w.in_dscr_port_en_ch().bit(!alone);
                w.in_page_bound_en_ch().set_bit();
                w.in_mem_burst_length_ch().bits(4);
                w.in_macro_block_size_ch().bits(3);
                w.indscr_burst_en_ch().set_bit()
            });
            d.out_dscr_port_blk_ch(CH).write(|w| w.out_dscr_port_blk_h_ch().bits(block.0 as u16).out_dscr_port_blk_v_ch().bits(block.1 as u16));
        }
        fence(Ordering::SeqCst);
        let running = Running::<CH>;
        // SAFETY: indirizzi di descrittori completi, e memoria promessa da chi chiama.
        unsafe {
            d.out_link_addr_ch(CH).write(|w| w.outlink_addr_ch().bits(for_dma(links)));
            d.in_link_addr_ch(CH).write(|w| w.inlink_addr_ch().bits(for_dma(links.add(1))));
        }
        d.out_link_conf_ch(CH).modify(|_, w| w.outlink_start_ch().set_bit());
        d.in_link_conf_ch(CH).modify(|_, w| w.inlink_start_ch().set_bit());
        begin();
        running
    }

    /// Dorme finché il lato che scrive non segnala uno di `what`, e dice tutto ciò che ha segnalato.
    pub(crate) async fn wait(what: u32) -> u32 {
        let d = dma();
        poll_fn(|cx| {
            WAITING[CH].register(cx.waker());
            let seen = d.in_int_raw_ch(CH).read().bits();
            if seen & what != 0 {
                return Poll::Ready(seen);
            }
            // SAFETY: i soli avvisi chiesti.
            d.in_int_ena_ch(CH).write(|w| unsafe { w.bits(what) });
            Poll::Pending
        })
        .await
    }

    pub(crate) fn fault(seen: u32) -> Fault {
        let d = dma();
        Fault { write: seen, read: d.out_int_raw_ch(CH).read().bits(), bus: d.axi_err().read().bits() }
    }
}

/// Se l'ultimo pezzo di un'immagine `width` × `height`, ingrandita di `scale` sedicesimi, in RGB565, si perderebbe
/// per strada.
///
/// La PPA raccoglie i pezzi in uscita in blocchi larghi 64 punti, per scrivere a raffiche lunghe. Se
/// l'ultimo sta tutto nella coda del 2D-DMA, 12 parole da 128 bit, sotto carico il DMA non lo conta: il
/// lavoro non finisce più, e fermarlo a forza blocca il bus. È DIG-734 di Espressif (`ppa_srm.c`), che
/// in quel caso spegne la raccolta. Lì il confronto è `<`, ma anche la coda piena esatta si perde
/// (esp-idf#19462). Visto su questa scheda il 2026-12-15: 14 blocchi su 160 quadri, e 0 su 160 così.
/// I conti sono quelli di `ppa_srm.c`: le righe avanzate si contano all'entrata, a gruppi di 32, e poi si ingrandiscono.
const fn loses_tail(width: usize, height: usize, scale: (usize, usize)) -> bool {
    const QUEUE: usize = 12 * 128;
    /// L'avanzo di una divisione, che quando è esatta è un pezzo intero.
    const fn left(size: usize, piece: usize) -> usize {
        (size - 1) % piece + 1
    }
    let out = width * scale.0 / 16;
    let rows = left(height, 32) * scale.1 / 16;
    (out > 64 || height > 32) && left(out, 64) * rows * 16 <= QUEUE
}

const _: () = assert!(loses_tail(1288, 728, (8, 8)) && !loses_tail(1280, 720, (8, 8)));
// 640 × 360 a 25 sedicesimi: 1000 punti, l'ultimo blocco ne ha 40; le 8 righe avanzate diventano 12.
const _: () = assert!(!loses_tail(640, 360, (25, 25)));

/// La PPA è una sola: la usano a turno la camera ([`Shrink`]) e i video ([`enlarge`]).
static ENGINE: AtomicBool = AtomicBool::new(false);
static TURN: AtomicWaker = AtomicWaker::new();
/// La PPA e il canale 2 sono accesi: lo fa [`Shrink::new`], e non si spengono più.
static READY: AtomicBool = AtomicBool::new(false);

/// Il turno alla PPA: finché c'è, è di chi lo tiene.
struct Held;

impl Drop for Held {
    fn drop(&mut self) {
        ENGINE.store(false, Ordering::Release);
        TURN.wake();
    }
}

/// Aspetta il proprio turno alla PPA. Chi aspetta è uno solo, perché l'altro la sta usando.
async fn hold() -> Held {
    poll_fn(|cx| {
        TURN.register(cx.waker());
        if ENGINE.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_ok() { Poll::Ready(Held) } else { Poll::Pending }
    })
    .await
}

/// Rimpicciolisce alla metà esatta. 13,4 ms per 1288 × 728: la PPA fa un punto per ciclo, non di più.
pub struct Shrink {
    /// Tiene accesi PPA e 2D-DMA.
    _power: Srm<'static, Blocking>,
    channel: Channel<2>,
}

impl Shrink {
    /// Le sue interruzioni saranno del core che chiama.
    pub fn new(ppa: PPA<'static>, tx: DMA2D_TX_CH2<'static>, rx: DMA2D_RX_CH2<'static>) -> Self {
        let shrink = Self { _power: Srm::new(ppa, tx, rx), channel: Channel::new(Interrupt::DMA2D_IN_CH2, arrived_2) };
        READY.store(true, Ordering::Release);
        shrink
    }

    pub async fn half(&mut self, from: &Image, to: &mut Image, mirror: bool) -> Result<(), Fault> {
        assert!(from.width == 2 * to.width && from.height == 2 * to.height);
        let _turn = hold().await;
        let whole = |i: &Image, block| Area { at: i.at, width: i.width, height: i.height, block, offset: (0, 0), pbyte: PBYTE_2B0 };
        let (source, target) = (whole(from, (from.width, from.height)), whole(to, (2, 2)));
        let p = engine();
        p.srm_scal_rotate().modify(|_, w| w.scal_rotate_rst().set_bit());
        p.srm_scal_rotate().modify(|_, w| w.scal_rotate_rst().clear_bit());
        // SAFETY: 2 è RGB565 in entrata e in uscita; 8 sedicesimi sono la metà.
        unsafe {
            p.srm_byte_order().write(|w| w.srm_bk_size_sel().clear_bit().srm_macro_bk_ro_bypass().bit(loses_tail(from.width, from.height, (8, 8))));
            p.srm_color_mode().write(|w| w.srm_rx_cm().bits(2).srm_tx_cm().bits(2));
            p.srm_scal_rotate().write(|w| {
                w.srm_scal_x_int().bits(0).srm_scal_x_frag().bits(8);
                w.srm_scal_y_int().bits(0).srm_scal_y_frag().bits(8);
                w.srm_mirror_x().bit(mirror)
            });
        }
        // SAFETY: le misure sono quelle delle immagini, e il prestito dura quanto il lavoro.
        unsafe { self.channel.run(source, target, 1, || _ = p.srm_scal_rotate().modify(|_, w| w.scal_rotate_start().set_bit())).await }
    }
}

/// Un quadro di un video. YUV 4:2:0, come lo legge la PPA: `rusty_abi::video`, righe di `width` × 3 / 2 byte, il blu
/// sulle righe pari e il rosso sulle dispari (`OUYY_EVYY`).
#[derive(Clone, Copy)]
pub struct Frame {
    pub at: *const u8,
    pub width: usize,
    pub height: usize,
    /// Il rettangolo da mostrare: `x`, `y`, larghezza, altezza. Tutti pari.
    pub crop: [usize; 4],
    /// È già fatto di punti RGB565, righe di `width` × 2 byte: allora si può anche rimpicciolire.
    pub points: bool,
}

/// Come leggere i colori: le formule BT.709 al posto delle BT.601, e la gamma intera (0..255) al posto di 16..235.
#[derive(Clone, Copy, Default)]
pub struct Colors {
    pub bt709: bool,
    pub full: bool,
}

/// Un quadro che la PPA sta mettendo a schermo. Se lo si butta prima di [`Self::end`] il lavoro si ferma.
pub struct Showing {
    // Prima si ferma il canale, poi si lascia il turno: l'ordine dei campi è quello in cui si buttano.
    running: Running<2>,
    _turn: Held,
}

impl Showing {
    /// Aspetta che la PPA abbia finito.
    pub async fn end(self) -> Result<(), Fault> {
        let Showing { running, _turn } = self;
        Channel::<2>::finish(running).await
    }
}

/// Perché la PPA non comincia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Non è ancora accesa.
    Off,
    /// Misure dispari, fuori dal quadro o dallo schermo.
    Size,
}

/// I punti che la PPA dà per `size` punti ingranditi di `scale` sedicesimi, lungo un lato: come `ppa_srm.c`.
pub const fn scaled(size: usize, scale: usize) -> usize {
    size * scale / 16
}

/// Mette `frame` nello schermo `screen`, `width` × `height` in RGB565, con l'angolo in alto a sinistra in `at` e ingrandito
/// di `scale` sedicesimi per lato (da 16 a 4095: da uguale a quasi 256 volte; se è fatto di punti, da 1). La PPA converte e ingrandisce da sola, un
/// punto per ciclo, mentre la CPU fa altro; aspetta solo che la camera le lasci il turno.
///
/// I byte del quadro la PPA li legge dalla memoria: chi chiama ha già scritto ciò che la cache ricordava.
///
/// # Safety
/// Il quadro e lo schermo stanno nella loro memoria, che non si libera e che nessuno scrive finché c'è il [`Showing`];
/// dello schermo la CPU non ha niente in cache.
pub async unsafe fn enlarge(frame: Frame, screen: *mut u16, width: usize, height: usize, at: (usize, usize), scale: (usize, usize), colors: Colors) -> Result<Showing, Refusal> {
    if !READY.load(Ordering::Acquire) {
        return Err(Refusal::Off);
    }
    let [x, y, w, h] = frame.crop;
    let even = [x, y, w, h, frame.width, frame.height, at.0, at.1].iter().all(|n| n % 2 == 0);
    let inside = w > 0 && h > 0 && x + w <= frame.width && y + h <= frame.height && frame.width < 1 << 14 && frame.height < 1 << 14;
    let (least, out) = (if frame.points { 1 } else { 16 }, (scaled(w, scale.0), scaled(h, scale.1)));
    let fits = (least..4096).contains(&scale.0) && (least..4096).contains(&scale.1) && out.0 > 0 && out.1 > 0 && at.0 + out.0 <= width && at.1 + out.1 <= height;
    if !(even && inside && fits) {
        return Err(Refusal::Size);
    }
    let turn = hold().await;
    let source = Area { at: frame.at.cast_mut(), width: frame.width, height: frame.height, block: (w, h), offset: (x, y), pbyte: if frame.points { PBYTE_2B0 } else { PBYTE_1B5 } };
    // In uscita i pezzi li decide la PPA: il blocco del descrittore conta solo se è pari (`ppa_srm.c`).
    let target = Area { at: screen.cast(), width, height, block: (2, 2), offset: at, pbyte: PBYTE_2B0 };
    let p = engine();
    p.srm_scal_rotate().modify(|_, w| w.scal_rotate_rst().set_bit());
    p.srm_scal_rotate().modify(|_, w| w.scal_rotate_rst().clear_bit());
    // SAFETY: valori di `ppa_ll.h`: 8 è YUV420 e 2 RGB565; blocchi da 32 × 32 (rev. 3); la scala è
    // la parte intera e i sedicesimi, controllati sopra.
    unsafe {
        p.srm_byte_order().write(|wr| wr.srm_bk_size_sel().clear_bit().srm_macro_bk_ro_bypass().bit(loses_tail(w, h, scale)));
        p.srm_color_mode().write(|wr| wr.srm_rx_cm().bits(if frame.points { 2 } else { 8 }).srm_tx_cm().bits(2).yuv_rx_range().bit(colors.full).yuv2rgb_protocal().bit(colors.bt709));
        p.srm_scal_rotate().write(|wr| {
            wr.srm_scal_x_int().bits((scale.0 >> 4) as u8).srm_scal_x_frag().bits((scale.0 & 15) as u8);
            wr.srm_scal_y_int().bits((scale.1 >> 4) as u8).srm_scal_y_frag().bits((scale.1 & 15) as u8);
            wr.srm_mirror_x().clear_bit()
        });
    }
    // SAFETY: il turno è nostro, quindi anche il canale 2; aree controllate sopra, e la memoria la promette chi chiama
    // finché c'è il risultato, che ferma il canale prima di lasciare il turno. In entrata pezzi da 36 × 36 per YUV420,
    // da 34 × 34 per RGB565.
    let block = if frame.points { (34, 34) } else { (36, 36) };
    let running = unsafe { Channel::<2>::start(source, target, 1, block, || _ = p.srm_scal_rotate().modify(|_, w| w.scal_rotate_start().set_bit())) };
    Ok(Showing { running, _turn: turn })
}

/// Copia un'immagine in un punto di un'altra.
pub struct Stamp {
    channel: Channel<1>,
}

impl Stamp {
    /// Le sue interruzioni saranno del core che chiama. Vuole `shrink` perché è lui che accende il
    /// 2D-DMA, e non lo spegne più.
    pub fn new(_tx: DMA2D_TX_CH1<'static>, _rx: DMA2D_RX_CH1<'static>, _shrink: &Shrink) -> Self {
        Self { channel: Channel::new(Interrupt::DMA2D_IN_CH1, arrived_1) }
    }

    /// `screen` ha righe di `width` punti. La CPU non deve averci scritto: la sua cache non si guarda.
    pub async fn put(&mut self, from: &Image, screen: &mut [u16], width: usize, at: (usize, usize)) -> Result<(), Fault> {
        let height = screen.len() / width;
        assert!(at.0 + from.width <= width && at.1 + from.height <= height);
        let block = (from.width, from.height);
        let source = Area { at: from.at, width: from.width, height: from.height, block, offset: (0, 0), pbyte: PBYTE_2B0 };
        let target = Area { at: screen.as_mut_ptr().cast(), width, height, block, offset: at, pbyte: PBYTE_2B0 };
        // SAFETY: il rettangolo sta nello schermo, controllato sopra; il prestito dura quanto il lavoro.
        unsafe { self.channel.run(source, target, 4, || ()).await }
    }
}

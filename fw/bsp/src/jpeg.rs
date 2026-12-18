//! Il decodificatore JPEG del chip: 100 milioni di punti al secondo mentre i due core fanno altro.
//!
//! Registri e ordine da ESP-IDF 5.5: `esp_driver_jpeg/jpeg_decode.c`, `hal/jpeg_hal.c`, `hal/jpeg_ll.h`, `hal/dma2d_ll.h`,
//! `soc/dma2d_channel.h`. esp-hal 1.3.0 ha solo chi comprime.
//!
//! Espressif scioglie l'immagine intera in un colpo, e per una foto da 12 megapixel vorrebbe 24 MB. Qui escono due fasce
//! alla volta: il 2D-DMA riempie una fascia e si ferma, il JPEG aspetta senza perdere niente, e riparte quando gli si dà
//! la prossima. Provato sulla scheda: lo stesso risultato dell'immagine intera, byte per byte, anche fermandosi 3 ms a fascia
//! (docs/adr/0019).
//!
//! Il solo canale che rimette in ordine i quadretti e converte i colori è lo 0.

use crate::pixels::{self, Channel, for_dma};
use core::sync::atomic::{AtomicBool, Ordering, fence};
use esp_hal::{
    dma::aligned::{DmaAlignedMut, DmaAlignedRef},
    interrupt::{self},
    jpeg::{EncodeConfig, Encoder, PixelFormat, Subsampling},
    peripherals::{DMA2D_RX_CH0, DMA2D_TX_CH0, Interrupt, JPEG},
    ram,
};
use esp32p4::JPEG as Regs;
use rusty_abi::jpeg::{GRAY, HALF, MOST, Plan, QUARTER, unit};

/// Una fascia è finita. Quando è l'ultima c'è anche [`pixels::ENDED`].
const FILLED: u32 = 1 << 0;
/// Dati o descrittori rotti.
const FAILED: u32 = 1 << 2 | 1 << 3;
/// Righe di cache intere.
const LINE: usize = crate::cache::LINE_BYTES;

static READY: AtomicBool = AtomicBool::new(false);
static TAKEN: AtomicBool = AtomicBool::new(false);

/// Uno legge il file, gli altri due scrivono le fasce a turno.
#[ram(unstable(uncached))]
static mut LINKS: [[u32; 8]; 3] = [[0; 8]; 3];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    /// Misure che non stanno insieme.
    Value,
    /// Lo sta usando qualcun altro.
    Busy,
}

/// Lo rende disponibile. Le sue interruzioni saranno del core che chiama.
pub fn install(_jpeg: JPEG<'static>, _tx: DMA2D_TX_CH0<'static>, _rx: DMA2D_RX_CH0<'static>) {
    interrupt::bind_handler(Interrupt::DMA2D_IN_CH0, pixels::arrived_0);
    READY.store(true, Ordering::Release);
}

/// Perché una foto non si è compressa.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Squeeze {
    /// Il chip lo sta usando qualcun altro.
    Busy,
    /// Non ci sta in `out`.
    Full,
    /// Il chip si è lamentato.
    Failed,
}

/// Comprime un'immagine della camera in `out`, che è in PSRAM e allineato a 128 byte, in 4:2:0. Mentre il chip lavora
/// chiama `pause`, che lascia il core a qualcun altro. Dice quanti byte.
pub(crate) fn squeeze(image: &crate::pixels::Image, out: &mut [u8], quality: u8, pause: fn()) -> Result<usize, Squeeze> {
    if !READY.load(Ordering::Acquire) || TAKEN.swap(true, Ordering::Acquire) {
        return Err(Squeeze::Busy);
    }
    // SAFETY: li ha consumati `install`, e `TAKEN` dice che nessun altro li sta usando.
    let mut chip = unsafe { Encoder::new(JPEG::steal(), DMA2D_TX_CH0::steal(), DMA2D_RX_CH0::steal()) };
    chip.set_pause(Some(pause));
    // Un quadro di 1288 × 728 si comprime in 10 ms circa: dopo mezzo secondo non arriva più.
    chip.set_timeout(Some(esp_hal::time::Duration::from_millis(500)));
    let config = EncodeConfig { width: image.width() as u16, height: image.height() as u16, quality, input_format: PixelFormat::Rgb565Le, subsampling: Subsampling::Yuv420 };
    let done = chip.encode(image.bytes_for_chip(), out, config);
    drop(chip);
    Channel::<0>::reset();
    TAKEN.store(false, Ordering::Release);
    done.map_err(|e| match e {
        esp_hal::jpeg::Error::OutputTooSmall => Squeeze::Full,
        _ => Squeeze::Failed,
    })
}

/// Un'immagine che si sta sciogliendo. Se la si lascia, il chip si ferma.
pub struct Work {
    /// Tiene acceso il decodificatore finché serve.
    _power: Encoder<'static>,
    bands: [*mut u8; 2],
    /// Byte di una fascia, e righe.
    size: usize,
    rows: u32,
    width: u32,
    height: u32,
    /// La prima parola del descrittore, e il genere di punti nella seconda.
    head: u32,
    kind: u32,
    line: u32,
    /// Fasce chieste al chip, e fasce consegnate.
    asked: u32,
    given: u32,
}

// SAFETY: le fasce sono di chi ha promesso in `begin`, e non appartengono a un core in particolare.
unsafe impl Send for Work {}

/// Le misure delle fasce dentro `len` byte: righe dell'una, e quanto dista la seconda.
fn shape(plan: &Plan) -> Option<(u32, u32)> {
    let ((w, h), (_, high)) = (plan.whole(), unit(plan.sampling));
    if plan.sampling > GRAY || plan.width == 0 || plan.height == 0 || w > MOST || h > MOST {
        return None;
    }
    if plan.data.len == 0 || plan.data.len >> 14 > MOST || (plan.bands.start | plan.bands.len) as usize % LINE != 0 {
        return None;
    }
    let step = plan.bands.len / 2 & !(LINE as u32 - 1);
    let rows = (step / plan.line()).min(h) / high * high;
    (rows > 0).then_some((rows, step))
}

impl Work {
    /// Il chip comincia. Dice anche quante righe ha una fascia e dopo quanti byte comincia la seconda.
    ///
    /// # Safety
    /// `data` si può leggere, e nessuno usa `bands` se non come dice [`Work::next`], finché questo lavoro non è lasciato.
    #[inline(never)]
    pub unsafe fn begin(plan: &Plan) -> Result<(Self, u32, u32), Refusal> {
        let (rows, step) = shape(plan).ok_or(Refusal::Value)?;
        if !READY.load(Ordering::Acquire) || TAKEN.swap(true, Ordering::Acquire) {
            return Err(Refusal::Busy);
        }
        // SAFETY: li ha consumati `install`, e `TAKEN` dice che nessun altro li sta usando.
        let power = unsafe { Encoder::new(JPEG::steal(), DMA2D_TX_CH0::steal(), DMA2D_RX_CH0::steal()) };
        let gray = plan.sampling == GRAY;
        // Quanto chiede il JPEG per volta (`dec_hb_tbl` in `jpeg_param.c`, colonna RGB565) e quanto è grande un'unità
        // (`jpeg_dec_config_dma_trans_ability`).
        let (chunk, block) = match plan.sampling {
            HALF => (64, 1),
            QUARTER => (48, 2),
            GRAY => (96, 0),
            _ => (32, 0),
        };
        let (width, height) = plan.whole();
        let start = plan.bands.start as usize as *mut u8;
        let mut work = Self {
            _power: power,
            // SAFETY: `step` è meno della metà di `bands`.
            bands: [start, unsafe { start.add(step as usize) }],
            size: (rows * plan.line()).next_multiple_of(LINE as u32) as usize,
            rows,
            width,
            height,
            head: 1 << 31 | 1 << 29 | chunk << 14 | unit(plan.sampling).1,
            kind: if gray { 1 } else { 3 } << 28,
            line: plan.line(),
            asked: 0,
            given: 0,
        };
        let (at, len) = (plan.data.start, plan.data.len);
        // SAFETY: le righe di cache che toccano `data`: si riscrivono in memoria come sono, e vale anche per i vicini.
        let lines = unsafe { core::slice::from_raw_parts((at as usize & !(LINE - 1)) as *const u8, (at as usize % LINE + len as usize).next_multiple_of(LINE)) };
        DmaAlignedRef::new(lines).expect("righe di cache intere").writeback();
        Channel::<0>::reset();
        prepare(plan);
        // SAFETY: il canale è fermo e non li legge nessuno.
        unsafe { link(0).write_volatile([1 << 31 | (len & MOST) * 0x4001, (len >> 14) * 0x4001 | 1 << 28, 0, at, 0, 0, 0, 0]) };
        work.fill();
        let d = pixels::dma();
        // SAFETY: valori di ESP-IDF, e indirizzi di descrittori completi.
        unsafe {
            d.out_peri_sel_ch(0).write(|w| w.out_peri_sel_ch().bits(0));
            d.in_peri_sel_ch(0).write(|w| w.in_peri_sel_ch().bits(0));
            d.out_conf0_ch(0).modify(|_, w| {
                w.out_page_bound_en_ch().set_bit().out_mem_burst_length_ch().bits(4).out_macro_block_size_ch().bits(3);
                w.outdscr_burst_en_ch().set_bit().out_eof_mode_ch().set_bit()
            });
            d.in_conf0_ch(0).modify(|_, w| {
                w.in_mem_trans_en_ch().clear_bit().in_reorder_en_ch().set_bit().in_page_bound_en_ch().set_bit();
                w.in_mem_burst_length_ch().bits(4).in_macro_block_size_ch().bits(block).indscr_burst_en_ch().set_bit()
            });
        }
        colors(gray);
        fence(Ordering::SeqCst);
        // SAFETY: come sopra.
        unsafe {
            d.out_link_addr_ch(0).write(|w| w.outlink_addr_ch().bits(for_dma(link(0))));
            d.in_link_addr_ch(0).write(|w| w.inlink_addr_ch().bits(for_dma(link(1))));
        }
        d.out_link_conf_ch(0).modify(|_, w| w.outlink_start_ch().set_bit());
        d.in_link_conf_ch(0).modify(|_, w| w.inlink_start_ch().set_bit());
        regs().config().modify(|_, w| w.jpeg_start().set_bit());
        Ok((work, rows, step))
    }

    /// Il descrittore della prossima fascia.
    fn fill(&mut self) {
        let half = (self.asked % 2) as usize;
        // SAFETY: la fascia è nostra per la promessa di `begin`: chi l'ha letta l'ha resa chiamando `next`.
        let band = unsafe { core::slice::from_raw_parts_mut(self.bands[half], self.size) };
        let at = band.as_mut_ptr() as u32;
        DmaAlignedMut::new(band).expect("righe di cache intere").invalidate();
        let rows = self.rows.min(self.height - self.asked * self.rows);
        // SAFETY: il DMA è fermo: quando finisce una fascia aspetta, e le fasce sono più d'una solo una dopo l'altra.
        unsafe { link(1 + half).write_volatile([self.head, self.kind | self.width << 14 | rows, 1 << 28, at, 0, 0, 0, 0]) };
        self.asked += 1;
    }

    /// Aspetta la prossima fascia, e dice quante righe ha: zero quando sono finite. Quella consegnata prima torna al chip.
    pub async fn next(&mut self) -> Result<u32, pixels::Fault> {
        if self.given * self.rows >= self.height {
            return Ok(0);
        }
        let rows = self.rows.min(self.height - self.given * self.rows);
        let last = (self.given + 1) * self.rows >= self.height;
        // Le fasce sono due: la seconda chiamata aspetta quella partita alla prima, e così via.
        let seen = Channel::<0>::wait(if last { pixels::ENDED } else { FILLED } | FAILED).await;
        if seen & FAILED != 0 {
            return Err(Channel::<0>::fault(seen));
        }
        self.given += 1;
        if !last {
            self.fill();
            let d = pixels::dma();
            // SAFETY: azzera gli avvisi di questo canale, che è fermo; poi attacca il descrittore nuovo a quello finito.
            unsafe {
                d.in_int_clr_ch(0).write(|w| w.bits(u32::MAX));
                let (done, new) = (1 + (self.asked as usize) % 2, 1 + (self.asked as usize + 1) % 2);
                link(done).cast::<u32>().add(4).write_volatile(for_dma(link(new)));
            }
            fence(Ordering::SeqCst);
            d.in_link_conf_ch(0).modify(|_, w| w.inlink_restart_ch().set_bit());
        }
        Ok(rows)
    }

    /// Byte di una riga.
    pub fn line(&self) -> u32 {
        self.line
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        Channel::<0>::reset();
        let d = pixels::dma();
        d.in_color_convert_ch0().reset();
        d.in_scramble_ch0().reset();
        regs().config().modify(|_, w| w.soft_rst().set_bit());
        regs().config().modify(|_, w| w.soft_rst().clear_bit());
        TAKEN.store(false, Ordering::Release);
    }
}

fn link(n: usize) -> *mut [u32; 8] {
    // SAFETY: `n` è sempre 0, 1 o 2.
    unsafe { (&raw mut LINKS).cast::<[u32; 8]>().add(n) }
}

fn regs() -> &'static esp32p4::jpeg::RegisterBlock {
    // SAFETY: indirizzo del PAC, sempre mappato. Lo usa solo chi ha `TAKEN`.
    unsafe { &*Regs::PTR }
}

/// Misure e tabelle, nell'ordine di `jpeg_parse_marker` e `jpeg_parse_header_info_to_hw`.
#[inline(never)]
fn prepare(plan: &Plan) {
    let j = regs();
    let (w, h) = plan.whole();
    // SAFETY: valori di `jpeg_ll.h`. Quelli che vengono dal file sono numeri da calcolo: sbagliati, danno colori sbagliati o
    // un errore, e gli indirizzi non dipendono da loro.
    unsafe {
        j.config().modify(|_, w| w.soft_rst().set_bit());
        j.config().modify(|_, w| w.soft_rst().clear_bit());
        j.config().modify(|_, w| w.mode().set_bit().qnr_fifo_en().set_bit());
        j.pic_size().write(|w| w.bits(0));
        j.dqt_info().write(|w| w.bits(0x0302_0100));
        for v in plan.quant[0] {
            j.t0qnr().write(|w| w.bits(v.into()));
        }
        for v in plan.quant[1] {
            j.t1qnr().write(|w| w.bits(v.into()));
        }
        for v in plan.quant[2] {
            j.t2qnr().write(|w| w.bits(v.into()));
        }
        for v in plan.quant[3] {
            j.t3qnr().write(|w| w.bits(v.into()));
        }
        j.pic_size().write(|r| r.ha().bits(w as u16).va().bits(h as u16));
        for (i, p) in plan.parts.iter().enumerate() {
            j.c(i).write(|w| w.id().bits(p.id).x_factor().bits(p.h & 15).y_factor().bits(p.v & 15).dqt_tbl_sel().bits(p.quant));
        }
        let [dc0, dc1, ac0, ac1] = &plan.codes;
        for i in 0..16 {
            j.dht_totlen_dc0().write(|w| w.bits(dc0.total[i].into()));
            j.dht_codemin_dc0().write(|w| w.bits(dc0.least[i].into()));
            j.dht_totlen_dc1().write(|w| w.bits(dc1.total[i].into()));
            j.dht_codemin_dc1().write(|w| w.bits(dc1.least[i].into()));
            j.dht_totlen_ac0().write(|w| w.bits(ac0.total[i].into()));
            j.dht_codemin_ac0().write(|w| w.bits(ac0.least[i].into()));
            j.dht_totlen_ac1().write(|w| w.bits(ac1.total[i].into()));
            j.dht_codemin_ac1().write(|w| w.bits(ac1.least[i].into()));
            j.dht_val_dc0().write(|w| w.bits(dc0.values[i].into()));
            j.dht_val_dc1().write(|w| w.bits(dc1.values[i].into()));
        }
        for (a, b) in ac0.values.iter().zip(&ac1.values) {
            j.dht_val_ac0().write(|w| w.bits((*a).into()));
            j.dht_val_ac1().write(|w| w.bits((*b).into()));
        }
        let parts = if plan.sampling == GRAY { 1 } else { 3 };
        j.decode_conf().modify(|_, w| w.restart_interval().bits(plan.restart).component_num().bits(parts));
        j.int_clr().write(|w| w.bits(u32::MAX));
    }
}

/// Da luce e due differenze ai tre colori, in 256esimi, con mezzo livello per arrotondare.
///
/// Le foto JPEG usano tutti i 256 livelli (JFIF). I numeri di ESP-IDF sono quelli dei video, da 16 a 235: qui darebbero
/// ombre chiuse e luci bruciate, 11 livelli di scarto in media contro 2 (docs/bench/bench.md).
fn colors(gray: bool) {
    let d = pixels::dma();
    let two = |a: i32, b: i32| (a as u32 & 0x3FF) | (b as u32 & 0x7FF) << 10;
    let rest = |c: i32, add: i32| (c as u32 & 0x3FF) | (add as u32 & 0x3_FFFF) << 10;
    // SAFETY: valori di `dma2d_ll.h`: 7 e 1 lasciano i punti come sono, 0 è luce e differenze.
    unsafe {
        if gray {
            d.in_color_convert_ch0().write(|w| w.in_color_input_sel_ch().bits(7).in_color_output_sel_ch().bits(1));
            return;
        }
        d.in_color_param0_ch0().write(|w| w.bits(two(256, 0)));
        d.in_color_param1_ch0().write(|w| w.bits(rest(359, 128 - 128 * 359)));
        d.in_color_param2_ch0().write(|w| w.bits(two(256, -88)));
        d.in_color_param3_ch0().write(|w| w.bits(rest(-183, 128 + 128 * (88 + 183))));
        d.in_color_param4_ch0().write(|w| w.bits(two(256, 454)));
        d.in_color_param5_ch0().write(|w| w.bits(rest(0, 128 - 128 * 454)));
        d.in_color_convert_ch0().write(|w| w.in_color_input_sel_ch().bits(0).in_color_3b_proc_en_ch().set_bit().in_color_output_sel_ch().bits(0));
        d.in_scramble_ch0().write(|w| w.in_scramble_sel_pre_ch().bits(0).in_scramble_sel_post_ch().bits(0));
    }
}

//! Il codificatore H.264 del chip, scritto dai registri: manuale del P4 v1.3, capitolo 37 (verifica in
//! `docs/verifica-h264.md`). Nessuna libreria di Espressif.
//!
//! Il chip fa il calcolo (moto, trasformate, CAVLC, deblocco); noi gli diamo memoria, descrittori e intestazioni, e
//! decidiamo QP e tipo di quadro. Nove canali DMA suoi:
//! - TX0 legge il quadro da comprimere (PSRAM, a macroblocchi); TX1 il riferimento già portato in memoria interna;
//! - RX2 e TX2 scrivono e rileggono i dati a metà del deblocco (interna);
//! - RX0 e RX1 scrivono il quadro ricostruito, il riferimento del prossimo (PSRAM, a 12 e 4 righe per macroblocco);
//!   TX3 e TX4 lo rileggono e RX5 lo porta in memoria interna a strisce di macroblocchi;
//! - RX4 scrive il flusso compresso (PSRAM).
//!
//! I descrittori sono anelli di uno (manuale §37.5.2.5: "circular linked lists").

use core::sync::atomic::{Ordering, fence};
use esp_hal::{ram, time::Instant};
use esp32p4::{H264, H264_DMA, HP_SYS_CLKRST};

/// Macroblocchi in larghezza al più: lo schermo è 1024 pixel.
pub const MB_X: usize = 64;
/// Il riferimento in memoria interna: tre righe di macroblocchi interi, luma e croma, `MB_X × 16 × (16 + 8)` byte
/// l'una. Il manuale (§37.5.2.5, punto 2) dà solo la finestra letta da TX1, `16 × 16`; RX5 scrive anche la croma, e
/// la misura giusta è quella di Espressif (esp-h264-component, `max_refame_buffer_size`). Con `16 × 16` il primo quadro
/// P scriveva 24 KB oltre la fine e il chip si bloccava tutto: misurato col segnalino [`STEP`], al passo 209.
const REFS: usize = MB_X * 16 * (16 + 8) * 3;
/// I dati a metà del deblocco, una riga di macroblocchi (§37.5.2.5, punto 3).
const DB_TMP: usize = MB_X * (16 * 4 + 8 * 4 * 2);

/// Memoria interna che usa solo il codificatore: la CPU non la tocca, e passando dalla porta senza cache nessuna riga
/// di cache sporca può sovrascrivere ciò che scrive il DMA.
#[ram(unstable(uncached, zeroed))]
static mut REF_ROWS: [u64; REFS / 8] = [0; REFS / 8];
#[ram(unstable(uncached, zeroed))]
static mut DB_ROW: [u64; DB_TMP / 8] = [0; DB_TMP / 8];

/// Il passo in corso, in una memoria che resta dopo un riavvio del watchdog: se il chip si blocca tutto, all'avvio si
/// sa dove. 0 a riposo; 1xx nel quadro chiave, 2xx nel quadro P.
#[ram(unstable(rtc_fast, persistent))]
pub static STEP: portable_atomic::AtomicU32 = portable_atomic::AtomicU32::new(0);

fn step(n: u32) {
    STEP.store(n, Ordering::Relaxed);
}

/// Un descrittore per canale, quattro parole allineate a 8 byte: TX0..TX4, poi RX0..RX4.
#[ram(unstable(uncached, zeroed))]
static mut LINKS: [[u64; 2]; 10] = [[0; 2]; 10];

/// Dove il DMA vede la memoria interna: la porta senza cache (0x8FF0_0000) vista da quella normale (0x4FF0_0000).
fn for_dma(at: *const u8) -> u32 {
    let a = at as u32;
    if a >= 0x8000_0000 { a - 0x4000_0000 } else { a }
}

/// Le misure delle memorie esterne per un quadro di `mb_x × mb_y` macroblocchi (§37.5.2.5).
pub const fn outer_sizes(mb_x: usize, mb_y: usize) -> (usize, usize) {
    let db12 = mb_x * (mb_y - 1) * (16 * 12 + 8 * 4 * 2) + mb_x * 16 * 16 * 3 / 2;
    let db4 = mb_x * (mb_y - 1) * (16 * 4 + 8 * 4 * 2);
    (db12.next_multiple_of(128), db4.next_multiple_of(128))
}

/// Il flusso comincia tanto dopo l'inizio di `Outer::stream`: lo spazio prima è per le intestazioni nostre
/// ([`Encoder::framed`]), su una riga di cache tutta sua.
pub const LEAD: usize = 128;

/// Le memorie in PSRAM: il ricostruito (12 e 4 righe) e il flusso. Inizi e misure a righe di cache intere.
pub struct Outer {
    pub db12: &'static mut [u8],
    pub db4: &'static mut [u8],
    pub stream: &'static mut [u8],
}

/// Il punto in cui il chip non ha risposto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stuck {
    DbTmp,
    Rec,
    Move,
    Frame,
    /// Un canale del DMA non si lascia azzerare: in uscita o no, il numero, e il suo registro di stato.
    Reset { out: bool, ch: u8, state: u32 },
}

/// Che cosa comprimere.
#[derive(Clone, Copy)]
pub enum Source {
    /// Un colore solo, generato dal canale TX0 (modo di prova): non legge memoria.
    Test { y: u8, u: u8, v: u8 },
    /// Un quadro in PSRAM, `width × height` pixel RGB565, righe contigue. Ne legge `mb_y × 16` righe.
    Rgb565(*const u8),
}

/// Un quadro compresso.
#[derive(Clone, Copy, Debug)]
pub struct Done {
    /// Byte scritti in `stream` (solo i dati della fetta, dopo l'intestazione che abbiamo dato noi).
    pub bytes: usize,
    pub micros: u64,
    /// I bit e la somma dei QP che dice il chip, per il controllo del bitrate.
    pub bits: u32,
    pub qp_sum: u32,
}

pub struct Encoder {
    mb_x: usize,
    mb_y: usize,
    width: usize,
    outer: Outer,
}

/// Le parole di un descrittore 1D lungo `len` byte (figura 37.5-3).
fn line(buffer: u32, len: usize, eof: bool) -> [u32; 4] {
    let (lo, hi) = (len as u32 & 0x3fff, len as u32 >> 14 & 0x3fff);
    [1 << 31 | (eof as u32) << 30 | lo << 14 | lo, hi << 14 | hi, buffer, 0]
}

/// Un descrittore 2D: un'area `ha × va` letta a blocchi `hb × vb`, più volte (`mod` = 1).
fn area(buffer: u32, (ha, va): (usize, usize), (hb, vb): (usize, usize)) -> [u32; 4] {
    [1 << 31 | 1 << 30 | 1 << 29 | (hb as u32) << 14 | vb as u32, 1 << 29 | (ha as u32) << 14 | va as u32, buffer, 0]
}

fn h264() -> &'static esp32p4::h264::RegisterBlock {
    // SAFETY: registri del codificatore, che usa solo chi ha un `Encoder`.
    unsafe { &*H264::PTR }
}

fn dma() -> &'static esp32p4::h264_dma::RegisterBlock {
    // SAFETY: come sopra, il DMA è solo suo.
    unsafe { &*H264_DMA::PTR }
}

impl Encoder {
    /// Accende il codificatore per quadri `width × height`. Una volta sola: tiene la memoria interna.
    pub fn new(width: usize, height: usize, outer: Outer) -> Self {
        let (mb_x, mb_y) = (width.div_ceil(16), height.div_ceil(16));
        assert!(mb_x <= MB_X);
        let (db12, db4) = outer_sizes(mb_x, mb_y);
        assert!(outer.db12.len() >= db12 && outer.db4.len() >= db4);
        // SAFETY: bit dell'orologio e del reset del solo codificatore (manuale §10, `HP_SYS_CLKRST`): la sorgente è il
        // PLL a 240 MHz, senza divisore.
        unsafe {
            let c = &*HP_SYS_CLKRST::PTR;
            c.soc_clk_ctrl1().modify(|_, w| w.h264_sys_clk_en().set_bit());
            c.peri_clk_ctrl26().modify(|_, w| w.h264_clk_src_sel().set_bit().h264_clk_div_num().bits(0).h264_clk_en().set_bit());
            c.hp_rst_en2().modify(|_, w| w.rst_en_h264().set_bit());
            c.hp_rst_en2().modify(|_, w| w.rst_en_h264().clear_bit());
        }
        h264().conf().modify(|_, w| w.clk_en().set_bit());
        // Le finestre del DMA restano quelle d'avvio: da 0x3010_0000 a 0x8FFF_FFFF, memoria interna e PSRAM.
        Encoder { mb_x, mb_y, width, outer }
    }

    /// Ferma e azzera tutti i canali, nell'ordine del §37.5.2.4.
    fn reset_channels(&self) -> Result<(), Stuck> {
        for ch in 0..3 {
            Self::reset_out(ch)?;
        }
        for ch in 0..5 {
            Self::reset_in(ch)?;
        }
        // TX3, TX4 e RX5 vanno insieme, coi registri del canale 5.
        let i = dma().in_ch5();
        i.conf0().modify(|_, w| w.in_cmd_disable().set_bit());
        let since = Instant::now();
        while i.state().read().in_reset_avail().bit_is_clear() {
            if since.elapsed().as_micros() > 2_000 {
                let state = i.state().read().bits();
                i.conf0().modify(|_, w| w.in_cmd_disable().clear_bit());
                return Err(Stuck::Reset { out: false, ch: 5, state });
            }
        }
        i.conf0().modify(|_, w| w.in_rst().set_bit());
        i.conf0().modify(|_, w| w.in_rst().clear_bit().in_cmd_disable().clear_bit());
        Self::reset_counters(true);
        Ok(())
    }

    /// Se il canale non è pronto entro 2 ms lo si dice, invece di aspettare per sempre (il watchdog riavvierebbe la scheda).
    fn reset_out(ch: usize) -> Result<(), Stuck> {
        let o = dma().out_ch(ch);
        o.conf0().modify(|_, w| w.out_cmd_disable().set_bit());
        let since = Instant::now();
        while o.state().read().out_reset_avail().bit_is_clear() {
            if since.elapsed().as_micros() > 2_000 {
                let state = o.state().read().bits();
                o.conf0().modify(|_, w| w.out_cmd_disable().clear_bit());
                return Err(Stuck::Reset { out: true, ch: ch as u8, state });
            }
        }
        o.conf0().modify(|_, w| w.out_rst().set_bit());
        o.conf0().modify(|_, w| w.out_rst().clear_bit().out_cmd_disable().clear_bit());
        Ok(())
    }

    fn reset_in(ch: usize) -> Result<(), Stuck> {
        let i = dma().in_ch(ch);
        i.conf0().modify(|_, w| w.in_cmd_disable().set_bit());
        let since = Instant::now();
        while i.state().read().in_reset_avail().bit_is_clear() {
            if since.elapsed().as_micros() > 2_000 {
                let state = i.state().read().bits();
                i.conf0().modify(|_, w| w.in_cmd_disable().clear_bit());
                return Err(Stuck::Reset { out: false, ch: ch as u8, state });
            }
        }
        i.conf0().modify(|_, w| w.in_rst().set_bit());
        i.conf0().modify(|_, w| w.in_rst().clear_bit().in_cmd_disable().clear_bit());
        Ok(())
    }

    fn reset_counters(all: bool) {
        let d = dma();
        d.counter_rst().modify(|_, w| {
            w.rx_ch2_inter_counter_rst().set_bit();
            if all {
                w.rx_ch0_exter_counter_rst().set_bit().rx_ch1_exter_counter_rst().set_bit().rx_ch5_inter_counter_rst().set_bit();
            }
            w
        });
        d.counter_rst().modify(|_, w| {
            w.rx_ch2_inter_counter_rst().clear_bit().rx_ch0_exter_counter_rst().clear_bit();
            w.rx_ch1_exter_counter_rst().clear_bit().rx_ch5_inter_counter_rst().clear_bit()
        });
    }

    fn wait(what: impl Fn(&esp32p4::h264::int_raw::R) -> bool, stuck: Stuck, since: Instant, rest: impl Fn()) -> Result<(), Stuck> {
        while !what(&h264().int_raw().read()) {
            // Prima il registro, poi l'orologio: chi aspetta può essere rimasto fuori dal core a lungo, e il chip intanto
            // ha finito (misurato: 14 quadri buttati in 90 s con un gioco aperto).
            if since.elapsed().as_millis() > 200 {
                return if what(&h264().int_raw().read()) { Ok(()) } else { Err(stuck) };
            }
            rest();
        }
        Ok(())
    }

    /// Comprime un quadro chiave (GOP di un quadro: ognuno è I). `qp` da 10 a 51; `header` è l'intestazione della fetta
    /// (`rusty_cast::syntax::slice_header`), bit allineati in alto. `rest` si chiama mentre si aspetta la fine del
    /// quadro, i millisecondi lunghi: per esempio un breve sonno, per lasciare il core agli altri.
    pub fn intra(&mut self, source: Source, qp: u8, header: (u64, u32), rest: impl Fn()) -> Result<Done, Stuck> {
        self.encode(source, qp, header, true, rest)
    }

    /// Comprime un quadro: `idr` per un quadro chiave, che comincia un GOP nuovo; altrimenti un quadro P, che parte dal
    /// precedente (il ricostruito resta in PSRAM e i suoi canali, ad anello, continuano da soli: §37.7.1, passo 3). Dopo
    /// un errore il prossimo dev'essere `idr`. `header` è l'intestazione della fetta del tipo giusto.
    pub fn encode(&mut self, source: Source, qp: u8, header: (u64, u32), idr: bool, rest: impl Fn()) -> Result<Done, Stuck> {
        if !idr {
            return self.predicted(source, qp, header, rest);
        }
        let since = Instant::now();
        let (mb_x, mb_y) = (self.mb_x, self.mb_y);
        let (db12, db4) = outer_sizes(mb_x, mb_y);
        crate::cache::discard(&mut self.outer.db12[..db12]);
        crate::cache::discard(&mut self.outer.db4[..db4]);
        let stream_len = self.outer.stream.len().min((1 << 28) - 128);
        let lead = self.outer.stream.as_ptr() as u32 + LEAD as u32;
        crate::cache::discard(&mut self.outer.stream[..stream_len]);
        self.reset_channels()?;

        let (h, d) = (h264(), dma());
        // Solo indirizzi: la memoria interna è del solo codificatore e il DMA è fermo, appena azzerato.
        let (refs, db_tmp, links) = (for_dma((&raw const REF_ROWS).cast()), for_dma((&raw const DB_ROW).cast()), &raw mut LINKS);
        let input = match source {
            // Non si legge, ma il canale accetta solo indirizzi della PSRAM.
            Source::Test { .. } => self.outer.stream.as_ptr() as u32,
            Source::Rgb565(p) => p as u32,
        };
        let db_tmp_len = mb_x * (16 * 4 + 8 * 4 * 2);
        let hb = match source {
            Source::Test { .. } => 64,
            Source::Rgb565(_) => 48,
        };
        let descriptors: [[u32; 4]; 10] = [
            // Il blocco del riordino è largo 96 byte: HB = 96 / byte per pixel, 64 per YUV420 (il "16 × 4" del manuale),
            // 48 per RGB565 (dal codice aperto di Espressif, esp-h264-component). Con 64 e RGB565 il quadro non finisce.
            area(input, (self.width, mb_y * 16), (hb, 16)),
            area(refs, (mb_x * 256, 3), (256, 3)),
            line(db_tmp, db_tmp_len, true),
            line(self.outer.db12.as_ptr() as u32, db12, true),
            line(self.outer.db4.as_ptr() as u32, db4, true),
            line(self.outer.db12.as_ptr() as u32, db12, false),
            line(self.outer.db4.as_ptr() as u32, db4, false),
            line(db_tmp, db_tmp_len, false),
            [0; 4], // RX3: i vettori di moto, spenti
            line(lead, stream_len - LEAD, false),
        ];
        // SAFETY: i descrittori sono letti solo dal DMA fermo; ognuno punta a sé stesso, anelli di uno.
        unsafe {
            for (i, dsc) in descriptors.iter().enumerate() {
                let at = (&raw mut (*links)[i]).cast::<u32>();
                for (k, word) in dsc.iter().enumerate() {
                    at.add(k).write_volatile(*word);
                }
                at.add(3).write_volatile(for_dma(at.cast()));
            }
        }
        fence(Ordering::SeqCst);
        // SAFETY: solo l'indirizzo, nessuna lettura.
        let link = |i: usize| unsafe { for_dma((&raw const (*links)[i]).cast()) };

        // SAFETY: valori dal §37.5.2.5 e §37.7.1; gli indirizzi sono descrittori completi e memoria di questo codificatore.
        unsafe {
            for ch in 0..5 {
                // L'EOF quando il dato è uscito dalla FIFO: come Espressif (`H264_DMA_OUT_CONF0_EOF_EN`) su tutti.
                d.out_ch(ch).conf0().modify(|_, w| w.out_mem_burst_length().bits(4).out_eof_mode().set_bit().out_reorder_en().bit(ch == 0));
                d.out_ch(ch).link_addr().write(|w| w.outlink_addr().bits(link(ch)));
            }
            for ch in 0..5 {
                d.in_ch(ch).conf0().modify(|_, w| w.in_mem_burst_length().bits(4));
                d.in_ch(ch).link_addr().write(|w| w.inlink_addr().bits(link(5 + ch)));
            }
            d.in_ch5().conf0().modify(|_, w| w.in_mem_burst_length().bits(4));
            d.in_ch5().conf1().write(|w| w.block_start_addr().bits(refs));
            d.in_ch5().conf2().write(|w| {
                w.block_row_length_12line().bits((mb_x * (16 * 12 + 8 * 4 * 2)) as u16);
                w.block_row_length_4line().bits((mb_x * (16 * 4 + 8 * 4 * 2)) as u16)
            });
            d.in_ch5().conf3().write(|w| w.block_length_12line().bits(16 * 12 + 8 * 4 * 2).block_length_4line().bits(16 * 4 + 8 * 4 * 2));
            match source {
                Source::Test { y, u, v } => {
                    d.out_ch(0).mode_yuv().write(|w| w.out_test_y_value().bits(y).out_test_u_value().bits(u).out_test_v_value().bits(v));
                    d.out_ch(0).mode_enable().write(|w| w.out_test_mode_enable().set_bit());
                    h.a_ori_conf().write(|w| w.a_ori_color_space().bits(4));
                    // 1,5 byte per pixel, il valore d'avvio.
                    d.pbyte().write(|w| w.ori_pbyte().bits(2));
                }
                Source::Rgb565(_) => {
                    d.out_ch(0).mode_enable().write(|w| w.out_test_mode_enable().clear_bit());
                    h.a_ori_conf().write(|w| w.a_ori_color_space().bits(1));
                    // 2 byte per pixel (`H264_DMA_PBYTE`, nel PAC ma non nel manuale): col valore d'avvio, 1,5, il DMA
                    // leggeva l'RGB565 a righe sfalsate.
                    d.pbyte().write(|w| w.ori_pbyte().bits(3));
                }
            }

            h.sys_ctrl().write(|w| w.frame_mode().clear_bit());
            // GOP senza fine: il primo quadro I, poi sempre P finché un altro impulso di reset non ricomincia.
            h.gop_conf().write(|w| w.dual_stream_mode().clear_bit().gop_num().bits(0));
            h.a_sys_mb_res().write(|w| w.a_sys_total_mb_x().bits(mb_x as u8).a_sys_total_mb_y().bits(mb_y as u8));
            h.a_db_bypass().write(|w| w.a_bypass_db_filter().clear_bit());
            Self::slice(qp, header);

            // Quadro I (§37.7.1, passo 3).
            d.out_ch(0).link_conf().modify(|_, w| w.outlink_start().set_bit());
            for ch in [0usize, 1, 2, 4] {
                d.in_ch(ch).link_conf().modify(|_, w| w.inlink_start().set_bit());
            }
            h.int_clr().write(|w| w.bits(u32::MAX));
            // Il contatore del GOP torna al quadro I; la configurazione resta (come fa Espressif, `h264_hal_reset`).
            h.sys_ctrl().modify(|_, w| w.sys_rst_pulse().set_bit());
            h.sys_ctrl().modify(|_, w| w.frame_start().set_bit());
        }
        Self::wait(|r| r.db_tmp_ready().bit_is_set(), Stuck::DbTmp, since, || {})?;
        d.out_ch(2).link_conf().modify(|_, w| w.outlink_start().set_bit());
        Self::wait(|r| r.rec_ready().bit_is_set(), Stuck::Rec, since, || {})?;
        d.out_ch(3).link_conf().modify(|_, w| w.outlink_start().set_bit());
        d.out_ch(4).link_conf().modify(|_, w| w.outlink_start().set_bit());
        h.sys_ctrl().modify(|_, w| w.dma_move_start().set_bit());
        Self::wait(|r| r.dma_move_2mb_line_done().bit_is_set(), Stuck::Move, since, || {})?;
        d.out_ch(1).link_conf().modify(|_, w| w.outlink_start().set_bit());
        Self::wait(|r| r.frame_done().bit_is_set(), Stuck::Frame, since, rest)?;
        let micros = since.elapsed().as_micros();
        let bytes = h.frame_code_length().read().frame_code_length().bits() as usize;
        let bits = h.rc_status1().read().frame_enc_bits().bits();
        let qp_sum = h.rc_status2().read().frame_qp_sum().bits();
        // Solo i dati intermedi del deblocking (§37.7.1, passi m e n): gli altri canali servono ai quadri P.
        Self::finish()?;
        crate::cache::discard(&mut self.outer.stream[..stream_len]);
        Ok(Done { bytes, micros, bits, qp_sum })
    }

    fn finish() -> Result<(), Stuck> {
        Self::reset_out(2)?;
        Self::reset_in(2)?;
        Self::reset_counters(false);
        Ok(())
    }

    /// Le intestazioni della fetta e il QP, prima di ogni quadro.
    fn slice(qp: u8, (bits, len): (u64, u32)) {
        let h = h264();
        // L'intestazione: 32 bit alti, poi gli 8 dopo, poi i bit avanzati (esempio del §37.7.1, passo 2f).
        let bytes = len / 8;
        let remain = len % 8;
        // SAFETY: campi del solo codificatore, valori dentro le loro misure.
        unsafe {
            h.a_rc_conf0().write(|w| w.a_qp().bits(qp));
            h.slice_header_byte1().write(|w| w.slice_byte_msb().bits((bits >> 32) as u32));
            h.slice_header_byte0().write(|w| w.slice_byte_lsb().bits(bits as u32));
            h.slice_header_byte_length().write(|w| w.slice_byte_length().bits(bytes as u8));
            h.slice_header_remain().write(|w| {
                // I bit avanzati stanno in alto nel loro campo da 8: provato sulla scheda, col 17° bit messo in basso il
                // chip scriveva 0.
                let last = ((bits >> (64 - len)) as u32 & ((1 << remain) - 1)) << (8 - remain);
                w.slice_remain_bitlength().bits(remain as u8).slice_remain_bit().bits(last as u8)
            });
        }
    }

    /// Un quadro P (§37.7.1, passo 3, e la sequenza di Espressif): ripartono l'ingresso e il flusso, che cambiano
    /// indirizzo, i dati del deblocking, e il DMA intermedio; il riferimento continua da solo.
    fn predicted(&mut self, source: Source, qp: u8, header: (u64, u32), rest: impl Fn()) -> Result<Done, Stuck> {
        let since = Instant::now();
        let (h, d) = (h264(), dma());
        let stream_len = self.outer.stream.len().min((1 << 28) - 128);
        let lead = self.outer.stream.as_ptr() as u32 + LEAD as u32;
        crate::cache::discard(&mut self.outer.stream[..stream_len]);
        let input = match source {
            Source::Test { .. } => self.outer.stream.as_ptr() as u32,
            Source::Rgb565(p) => p as u32,
        };
        let hb = match source {
            Source::Test { .. } => 64,
            Source::Rgb565(_) => 48,
        };
        step(201);
        for ch in [0, 2] {
            Self::reset_out(ch)?;
        }
        for ch in [0, 1, 2, 4] {
            Self::reset_in(ch)?;
        }
        step(202);
        Self::reset_counters(false);
        let links = &raw mut LINKS;
        // SAFETY: i canali che leggono questi descrittori sono appena stati fermati; gli altri non li toccano.
        unsafe {
            for (i, dsc) in [(0, area(input, (self.width, self.mb_y * 16), (hb, 16))), (9, line(lead, stream_len - LEAD, false))] {
                let at = (&raw mut (*links)[i]).cast::<u32>();
                for (k, word) in dsc.iter().enumerate() {
                    at.add(k).write_volatile(*word);
                }
                at.add(3).write_volatile(for_dma(at.cast()));
            }
        }
        fence(Ordering::SeqCst);
        // SAFETY: solo l'indirizzo, nessuna lettura.
        let link = |i: usize| unsafe { for_dma((&raw const (*links)[i]).cast()) };
        step(203);
        Self::slice(qp, header);
        step(204);
        // SAFETY: indirizzi di descrittori completi del codificatore.
        unsafe {
            d.out_ch(0).link_addr().write(|w| w.outlink_addr().bits(link(0)));
            d.out_ch(2).link_addr().write(|w| w.outlink_addr().bits(link(2)));
            for ch in [0usize, 1, 2, 4] {
                d.in_ch(ch).link_addr().write(|w| w.inlink_addr().bits(link(5 + ch)));
            }
        }
        step(205);
        d.out_ch(0).link_conf().modify(|_, w| w.outlink_start().set_bit());
        for ch in [0usize, 1, 2, 4] {
            d.in_ch(ch).link_conf().modify(|_, w| w.inlink_start().set_bit());
        }
        step(206);
        h.int_clr().write(|w| unsafe { w.bits(u32::MAX) });
        h.sys_ctrl().modify(|_, w| w.frame_start().set_bit());
        step(207);
        Self::wait(|r| r.db_tmp_ready().bit_is_set(), Stuck::DbTmp, since, || {})?;
        step(208);
        d.out_ch(2).link_conf().modify(|_, w| w.outlink_start().set_bit());
        step(209);
        Self::wait(|r| r.frame_done().bit_is_set(), Stuck::Frame, since, rest)?;
        step(210);
        let micros = since.elapsed().as_micros();
        let bytes = h.frame_code_length().read().frame_code_length().bits() as usize;
        let bits = h.rc_status1().read().frame_enc_bits().bits();
        let qp_sum = h.rc_status2().read().frame_qp_sum().bits();
        step(211);
        Self::finish()?;
        crate::cache::discard(&mut self.outer.stream[..stream_len]);
        step(0);
        Ok(Done { bytes, micros, bits, qp_sum })
    }

    /// Il flusso dell'ultimo quadro.
    pub fn stream(&self, bytes: usize) -> &[u8] {
        &self.outer.stream[LEAD..(LEAD + bytes).min(self.outer.stream.len())]
    }

    /// Il quadro intero e contiguo, senza copie: `head` (al più [`LEAD`] byte: SPS, PPS, codice d'inizio e intestazione
    /// NAL, che il chip non scrive) appena prima del flusso.
    pub fn framed(&mut self, head: &[u8], bytes: usize) -> &[u8] {
        let from = LEAD - head.len();
        // La riga di cache del capo è solo della CPU: il DMA scrive da LEAD in poi, e `intra` la scarta prima di
        // cominciare.
        self.outer.stream[from..LEAD].copy_from_slice(head);
        &self.outer.stream[from..(LEAD + bytes).min(self.outer.stream.len())]
    }
}

/// I registri di stato, grezzi, per capire dove si è fermato: avvisi e stato del codificatore, poi gli avvisi dei canali
/// TX0..TX4, RX0..RX4 e RX5.
pub fn snapshot() -> [u32; 14] {
    let (h, d) = (h264(), dma());
    let mut s = [0; 14];
    s[0] = h.int_raw().read().bits();
    s[1] = h.sys_status().read().bits();
    s[2] = h.frame_code_length().read().bits();
    for ch in 0..5 {
        s[3 + ch] = d.out_ch(ch).int_raw().read().bits();
        s[8 + ch] = d.in_ch(ch).int_raw().read().bits();
    }
    s[13] = d.in_ch5().int_raw().read().bits();
    s
}

/// I descrittori come li vede il DMA, e le finestre di memoria rilette dai registri: per la diagnosi.
pub fn descriptors() -> ([[u32; 4]; 10], [u32; 8]) {
    let mut out = [[0; 4]; 10];
    // SAFETY: si leggono soltanto, dalla porta senza cache.
    unsafe {
        for (i, d) in out.iter_mut().enumerate() {
            let at = (&raw const LINKS[i]).cast::<u32>();
            for (k, w) in d.iter_mut().enumerate() {
                *w = at.add(k).read_volatile();
            }
        }
    }
    let d = dma();
    let windows = [
        d.inter_mem_start_addr0().read().bits(),
        d.inter_mem_end_addr0().read().bits(),
        d.inter_mem_start_addr1().read().bits(),
        d.inter_mem_end_addr1().read().bits(),
        d.exter_mem_start_addr0().read().bits(),
        d.exter_mem_end_addr0().read().bits(),
        d.exter_mem_start_addr1().read().bits(),
        d.exter_mem_end_addr1().read().bits(),
    ];
    (out, windows)
}

//! Un anello DMA per l'uscita I2S (canale 0 del DMA AHB): `BLOCKS` blocchi in cerchio, che il DMA suona per sempre.
//!
//! Come il driver I2S di ESP-IDF: i descrittori si scrivono una volta sola, prima di partire, e poi né la CPU né il DMA
//! li toccano più (niente controllo del proprietario, niente riscrittura dal DMA). Il flusso di esp-hal
//! (`DmaTxStreamBuf`) invece ripassa i descrittori a ogni blocco: con la cache del P4 la riga riscritta dalla CPU
//! cancellava il "finito" che il DMA aveva appena scritto sui vicini, e il suono si fermava (misurato sulla scheda).
//!
//! Dove è il DMA lo dice il manuale (TRM v1.0, registri del GDMA-AHB): `OUT_DSCR_BF0` è il descrittore "pre-letto
//! adesso", `OUT_DSCR_BF1` quello pre-letto prima, `OUT_DSCR` il successivo di quello adesso. Il DMA può pre-leggere un
//! descrittore mentre sposta ancora i dati del precedente: i dati in uscita sono di BF0 o di BF1. Chi scrive riempie
//! solo i due blocchi dopo BF0, mai BF0 né BF1. (La descrizione corta del PAC, "Current transmit descriptor address",
//! per `OUT_DSCR` non basta: è il manuale a dire che è il successivo.) Letti sulla scheda ogni 1,7 ms, i tre registri
//! sono sempre tre blocchi di fila (BF1, BF0, OUT_DSCR = 2, 3, 0 e poi 3, 0, 1): il manuale è confermato.

use esp_hal::dma::{BurstSize, DmaDescriptor, DmaRxBuffer, DmaTxBuffer, Owner, Preparation, aligned::DmaAlignedMut};

/// Blocchi nell'anello.
pub const BLOCKS: usize = 4;

pub struct Ring {
    links: DmaAlignedMut<'static, [DmaDescriptor]>,
    data: DmaAlignedMut<'static, [u8]>,
    block: usize,
}

impl Ring {
    /// `links` in memoria interna, `data` lunga `BLOCKS` blocchi uguali (in PSRAM va allineata alla riga della cache:
    /// lo controlla `DmaAlignedMut`).
    pub fn new(links: DmaAlignedMut<'static, [DmaDescriptor]>, data: DmaAlignedMut<'static, [u8]>) -> Self {
        assert!(links.len() == BLOCKS && data.len() % (BLOCKS * 64) == 0, "anello: misure sbagliate");
        let block = data.len() / BLOCKS;
        Ring { links, data, block }
    }

    /// Il blocco `i` da riempire. Va consegnato con [`Ring::done`].
    pub fn block(&mut self, i: usize) -> &mut [u8] {
        let b = self.block;
        &mut self.data[i % BLOCKS * b..][..b]
    }

    /// Scrive la cache in memoria, dove il DMA legge. Solo le righe sporche costano.
    pub fn done(&mut self) {
        self.data.writeback();
    }

    /// Il blocco del descrittore pre-letto adesso (`OUT_DSCR_BF0`), se è uno dei nostri. I dati in uscita sono suoi o
    /// del blocco prima.
    pub fn at(&self) -> Option<usize> {
        // SAFETY: lettura di un registro di sola lettura del canale 0, che usa solo l'uscita del suono.
        let dscr = unsafe { (*esp32p4::AHB_DMA::ptr()).ch(0).out_dscr_bf0().read().bits() } as usize;
        self.links.iter().position(|d| core::ptr::from_ref(d) as usize == dscr)
    }
}

// SAFETY: i descrittori puntano dentro `data`, che resta del `Ring` per tutto il trasferimento (lo tiene la vista), e
// formano un cerchio valido: ognuno ha misura, lunghezza e il successivo.
unsafe impl DmaTxBuffer for Ring {
    type View = Ring;
    type Final = Ring;

    fn prepare(&mut self) -> Preparation {
        let (data, block) = (self.data.as_mut_ptr(), self.block);
        let first = self.links.as_mut_ptr();
        for i in 0..BLOCKS {
            let d = &mut self.links[i];
            // SAFETY: `i * block` sta dentro `data`, lunga `BLOCKS * block`; `(i + 1) % BLOCKS` dentro `links`.
            unsafe {
                d.buffer = data.add(i * block);
                d.next = first.add((i + 1) % BLOCKS);
            }
            d.set_size(block);
            d.set_length(block);
            d.set_suc_eof(true);
            d.set_owner(Owner::Dma);
        }
        self.links.writeback();
        self.data.writeback();
        Preparation {
            start: first,
            accesses_psram: true,
            // I blocchi sono multipli di 64 byte e cominciano su un multiplo di 64.
            burst_align: Some(BurstSize::Size64),
            check_owner: Some(false),
            auto_write_back: false,
        }
    }

    fn into_view(self) -> Self::View {
        self
    }

    fn from_view(view: Self::View) -> Self::Final {
        view
    }
}
/// Blocchi nell'anello d'ingresso: 40 ms. Il task del suono lo guarda ogni 5 ms.
pub const IN_BLOCKS: usize = 8;

/// Un anello DMA per l'ingresso I2S (il microfono, dal codec su DIN): `IN_BLOCKS` blocchi in cerchio che il DMA
/// riempie per sempre, come [`Ring`] per l'uscita.
///
/// L'I2S chiude un descrittore quando arriva alla fine della misura, o prima se conta `RX_EOF_NUM` parole: con
/// [`esp_hal::i2s::master::I2sRx::read_with_eof`] e la fine lunga un blocco, ogni descrittore si riempie tutto e i
/// blocchi restano allineati. Quale blocco è finito l'ultimo lo dice il manuale (TRM v1.0, registri del GDMA-AHB):
/// `IN_SUC_EOF_DES_ADDR`, "l'indirizzo del descrittore di ricezione col bit EOF a 1".
pub struct InRing {
    links: DmaAlignedMut<'static, [DmaDescriptor]>,
    data: DmaAlignedMut<'static, [u8]>,
    block: usize,
}

impl InRing {
    /// `links` in memoria interna, `data` lunga `IN_BLOCKS` blocchi uguali, multipli di 64 byte.
    pub fn new(links: DmaAlignedMut<'static, [DmaDescriptor]>, data: DmaAlignedMut<'static, [u8]>) -> Self {
        assert!(links.len() == IN_BLOCKS && data.len() % (IN_BLOCKS * 64) == 0, "anello d'ingresso: misure sbagliate");
        let block = data.len() / IN_BLOCKS;
        InRing { links, data, block }
    }

    /// L'ultimo blocco che il DMA ha chiuso, se è uno dei nostri.
    pub fn last(&self) -> Option<usize> {
        // SAFETY: lettura di un registro di sola lettura del canale 0, la cui ricezione usa solo il microfono.
        let dscr = unsafe { (*esp32p4::AHB_DMA::ptr()).ch(0).in_suc_eof_des_addr().read().bits() } as usize;
        self.links.iter().position(|d| core::ptr::from_ref(d) as usize == dscr)
    }

    /// Il blocco `i`, come l'ha scritto il DMA: prima si buttano le righe di cache, che il processore non scrive mai.
    pub fn block(&mut self, i: usize) -> &[u8] {
        let b = self.block;
        self.data.invalidate();
        &self.data[i % IN_BLOCKS * b..][..b]
    }
}

// SAFETY: i descrittori puntano dentro `data`, che resta dell'`InRing` per tutto il trasferimento, e formano un cerchio
// valido: ognuno ha la misura di un blocco e il successivo. Il processore non scrive mai `data` mentre il DMA lavora.
unsafe impl DmaRxBuffer for InRing {
    type View = InRing;
    type Final = InRing;

    fn prepare(&mut self) -> Preparation {
        let (data, block) = (self.data.as_mut_ptr(), self.block);
        let first = self.links.as_mut_ptr();
        for i in 0..IN_BLOCKS {
            let d = &mut self.links[i];
            // SAFETY: `i * block` sta dentro `data`, lunga `IN_BLOCKS * block`; `(i + 1) % IN_BLOCKS` dentro `links`.
            unsafe {
                d.buffer = data.add(i * block);
                d.next = first.add((i + 1) % IN_BLOCKS);
            }
            d.set_size(block);
            d.set_length(0);
            d.set_suc_eof(false);
            d.set_owner(Owner::Dma);
        }
        self.links.writeback();
        self.data.invalidate();
        Preparation {
            start: first,
            accesses_psram: true,
            burst_align: Some(BurstSize::Size64),
            check_owner: Some(false),
            auto_write_back: false,
        }
    }

    fn into_view(self) -> Self::View {
        self
    }

    fn from_view(view: Self::View) -> Self::Final {
        view
    }
}

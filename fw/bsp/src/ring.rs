//! Un anello DMA per l'uscita I2S (canale 0 del DMA AHB): `BLOCKS` blocchi in cerchio, che il DMA suona per sempre.
//!
//! Come il driver I2S di ESP-IDF: i descrittori si scrivono una volta sola, prima di partire, e poi né la CPU né il DMA
//! li toccano più (niente controllo del proprietario, niente riscrittura dal DMA). Il flusso di esp-hal
//! (`DmaTxStreamBuf`) invece ripassa i descrittori a ogni blocco: con la cache del P4 la riga riscritta dalla CPU
//! cancellava il "finito" che il DMA aveva appena scritto sui vicini, e il suono si fermava (misurato sulla scheda).
//!
//! Dove è il DMA lo dice `OUT_DSCR` del canale ("Current transmit descriptor address", PAC `ahb_dma::ch::OUT_DSCR`).
//! Chi scrive riempie i blocchi davanti, mai quello indicato né quello prima (il DMA può aver già letto il descrittore
//! dopo, mentre suona ancora quello).

use esp_hal::dma::{BurstSize, DmaDescriptor, DmaTxBuffer, Owner, Preparation, aligned::DmaAlignedMut};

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

    /// Il blocco del descrittore che il DMA sta usando, se è uno dei nostri.
    pub fn at(&self) -> Option<usize> {
        // SAFETY: lettura di un registro di sola lettura del canale 0, che usa solo l'uscita del suono.
        let dscr = unsafe { (*esp32p4::AHB_DMA::ptr()).ch(0).out_dscr().read().bits() } as usize;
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

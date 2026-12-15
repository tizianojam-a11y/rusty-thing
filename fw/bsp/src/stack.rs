//! Quanto spazio resta nelle pile dei due core.
//!
//! La sorveglianza hardware di esp-hal rallenta ogni accesso in memoria (docs/bench/bench.md),
//! quindi è spenta. Al suo posto: la parte libera della pila si riempie di un valore noto, e si
//! guarda fin dove è stato sovrascritto. Non ferma uno sforamento, ma lo fa vedere prima.

const PAINT: u32 = 0x5AFE_57AC;

/// Una pila marcata. Il fondo è l'indirizzo più basso.
pub struct Watermark {
    bottom: *const u32,
    words: usize,
}

impl Watermark {
    /// Marca una pila non ancora in uso.
    ///
    /// # Safety
    /// `bottom..bottom + words` deve essere memoria valida per sempre, e nessuno deve usarla finché
    /// questa funzione non ritorna.
    pub unsafe fn paint(bottom: *mut u32, words: usize) -> Self {
        for i in 0..words {
            // SAFETY: dentro l'intervallo garantito da chi chiama.
            unsafe { bottom.add(i).write_volatile(PAINT) };
        }
        Self { bottom, words }
    }

    /// Marca la parte ancora libera della pila del core che la chiama (solo il core 0).
    #[inline(never)]
    pub fn paint_main() -> Self {
        // SAFETY: simbolo del linker. Se ne prende solo l'indirizzo, non si legge mai come variabile.
        unsafe extern "C" {
            static mut _stack_end_cpu0: u32;
        }
        let bottom = &raw mut _stack_end_cpu0;
        let sp: usize;
        // SAFETY: legge il puntatore di pila. Serve proprio quello: l'indirizzo di una variabile
        // può stare in mezzo al quadro di chi chiama, con altre variabili vive più in basso.
        unsafe { core::arch::asm!("mv {}, sp", out(reg) sp, options(nomem, nostack)) };
        // Un margine di 1 KB protegge un'interruzione che arrivi adesso.
        let words = sp.saturating_sub(bottom as usize + 1024) / 4;
        // SAFETY: tra il fondo della pila e il puntatore attuale, meno il margine, non c'è nulla.
        unsafe { Self::paint(bottom, words) }
    }

    /// Byte mai toccati finora.
    pub fn free(&self) -> usize {
        // SAFETY: sola lettura dell'intervallo marcato.
        // In fondo alla pila del secondo core esp-hal appoggia la funzione da avviare (80 byte nella
        // demo) e la sua sentinella: non sono pila usata.
        (64..self.words).take_while(|&i| unsafe { self.bottom.add(i).read_volatile() } == PAINT).count() * 4
    }
}

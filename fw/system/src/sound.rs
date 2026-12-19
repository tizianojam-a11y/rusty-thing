//! Il suono del sistema: un task che ogni 5 ms calcola un blocco con `rusty-audio` e lo consegna a chi ascolta, la
//! trasmissione e (quando ci sarà) la cassa. Nel silenzio non calcola e non spedisce niente (DTX): sigillare e spedire
//! un blocco costa circa 140 us e un giro della rete (misurato), e il sistema sta zitto quasi sempre.
//!
//! Gli altri chiedono un effetto con [`effect`]: entra in una coda corta e suona al blocco dopo. Lo stato del mixer sta
//! in PSRAM: la RAM interna è delle app.

use core::cell::RefCell;
use critical_section::Mutex;
use log::info;
use rusty_audio::{Audio, BLOCK, seq::Sfx, sounds};
use rusty_rt as rt;

/// Un blocco: 5 ms.
const PERIOD: u64 = BLOCK as u64 * 1_000_000 / rusty_audio::RATE as u64;

static ASKED: Mutex<RefCell<heapless::Deque<&'static Sfx, 8>>> = Mutex::new(RefCell::new(heapless::Deque::new()));

/// Suona un effetto (`rusty_audio::sounds`). Se ne arrivano troppi insieme, i più vecchi della coda cedono il posto.
pub fn effect(sfx: &'static Sfx) {
    critical_section::with(|cs| {
        let mut q = ASKED.borrow_ref_mut(cs);
        if q.is_full() {
            q.pop_front();
        }
        _ = q.push_back(sfx);
    });
}

const SAMPLES: usize = 2 * BLOCK;
/// La memoria del mixer e del blocco, in PSRAM.
pub const MEMORY: usize = size_of::<Audio>().next_multiple_of(8) + SAMPLES * 2;

pub fn run(memory: &'static mut [u8]) -> ! {
    assert!(memory.len() >= MEMORY && memory.as_ptr().align_offset(align_of::<Audio>().max(8)) == 0);
    let (audio, block) = memory.split_at_mut(size_of::<Audio>().next_multiple_of(8));
    // SAFETY: memoria tutta di questo task, grande e allineata abbastanza (controllato qui sopra); si scrive prima di leggerla.
    let audio = unsafe {
        let audio = audio.as_mut_ptr().cast::<Audio>();
        audio.write(Audio::new());
        &mut *audio
    };
    // SAFETY: allineata a 8 (dopo il mixer, che finisce su un multiplo di 8) e lunga `SAMPLES` campioni; i byte qualunque
    // sono campioni validi.
    let block = unsafe { core::slice::from_raw_parts_mut(block.as_mut_ptr().cast::<i16>(), SAMPLES) };
    audio.effect(&sounds::BOOT);
    let mut next = rt::now();
    #[cfg(feature = "cast")]
    let mut casting = false;
    let (mut busy, mut worst, mut blocks, mut since) = (0u64, 0u64, 0u32, rt::now());
    // L'ultimo blocco era tutto zero e niente suona: si dorme fino al prossimo effetto.
    let mut quiet = true;
    loop {
        while let Some(sfx) = critical_section::with(|cs| ASKED.borrow_ref_mut(cs).pop_front()) {
            audio.effect(sfx);
        }
        #[cfg(feature = "cast")]
        {
            let now = rusty_net::cast::watching();
            if now && !casting {
                audio.effect(&sounds::CAST);
            }
            casting = now;
        }
        if !quiet || audio.busy() {
            let start = rt::now();
            audio.render(block);
            let took = rt::now() - start;
            (busy, worst, blocks) = (busy + took, worst.max(took), blocks + 1);
            #[cfg(feature = "cast")]
            let was = quiet;
            // La coda del filtro che toglie la continua si spegne in circa 170 ms: poi i campioni sono zero.
            quiet = !audio.busy() && block.iter().all(|&s| s == 0);
            #[cfg(feature = "cast")]
            if !quiet {
                rusty_net::cast::send_sound(block, next, was);
            }
        }
        if blocks > 0 && rt::now() >= since + 10_000_000 {
            info!("suono: {} us a blocco da 5 ms ({} per mille di un core), il più caro {worst} us", busy / blocks as u64, busy / blocks as u64 * 1000 / PERIOD);
            (busy, worst, blocks, since) = (0, 0, 0, rt::now());
        }
        // Il passo è l'orologio: chi resta indietro più di 50 ms riparte da adesso, invece di correre per recuperare.
        next += PERIOD;
        let now = rt::now();
        if now > next + 50_000 {
            next = now;
        } else if now < next {
            rt::sleep(next - now);
        }
    }
}

//! Decodificatore H.264 (Rec. ITU-T H.264) in Rust senza `std`: profilo Main a quadri interi col CABAC, come i video di
//! YouTube fino a 480p (quadri B, predizione pesata, modo diretto spaziale e temporale, filtro dei bordi). Niente
//! CAVLC, campi, MBAFF, trasformata 8x8 né matrici proprie: danno [`Error::Unsupported`].
//!
//! Le tabelle vengono dalla norma (edizione 06/2026), ognuna col suo numero; il resto segue i suoi capitoli.
//!
//! Si danno le NAL una per una con [`Decoder::nal`]; i quadri escono nell'ordine in cui si mostrano da
//! [`Decoder::take`].

#![cfg_attr(not(feature = "trace"), no_std)]

// I blocchi si contano per indice come nella norma.
#![allow(clippy::needless_range_loop)]

extern crate alloc;

mod bits;
mod cabac;
mod deblock;
pub mod blocks;
pub mod center;
pub mod edges;
mod init;
pub mod inter;
mod mb;
pub mod packed;
pub mod pie;
pub mod params;
mod recon;
pub mod relay;
mod slice;
mod tables;

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;

use mb::Mb;
use params::{Header, Kind, Pps, Sps};
pub use slice::Frame;
use slice::{Picture, Slice};

pub use inter::Plane;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Mancano byte.
    Short,
    /// Il flusso non torna.
    Broken,
    /// Manca un parametro (SPS o PPS) o un riferimento.
    Missing,
    /// Una parte della norma che qui non c'è.
    Unsupported,
}

/// Per misurare il costo di ogni fase (opzione `profile`).
#[cfg(feature = "profile")]
pub mod profile {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    /// 1: niente filtro; 2: niente compensazione del moto; 4: niente residuo (si legge ma non si somma); 8: niente
    /// predizione intra; 16: niente moto della croma; 32: moto della luma solo a pixel interi; 64: il moto non si scrive
    /// nell'immagine.
    pub static SKIP: AtomicU32 = AtomicU32::new(0);
    #[inline(always)]
    pub fn off(bit: u32) -> bool {
        SKIP.load(Relaxed) & bit != 0
    }
}

/// Conta i blocchi della compensazione del moto: area, quante coordinate frazionarie, se è bipredetto (solo `trace`).
#[cfg(feature = "trace")]
pub static COUNTS: std::sync::Mutex<std::collections::BTreeMap<(usize, usize, bool), u64>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
#[cfg(feature = "trace")]
pub(crate) fn count(area: usize, frac: usize, bi: bool) {
    *COUNTS.lock().unwrap().entry((area, frac, bi)).or_default() += 1;
}

/// Nanosecondi passati a predire ogni piano (solo `trace`).
#[cfg(feature = "trace")]
pub static PLANE_NS: [core::sync::atomic::AtomicU64; 6] = [const { core::sync::atomic::AtomicU64::new(0) }; 6];
#[cfg(feature = "trace")]
pub(crate) struct Timer(pub usize, pub std::time::Instant);
#[cfg(feature = "trace")]
impl Drop for Timer {
    fn drop(&mut self) {
        PLANE_NS[self.0].fetch_add(self.1.elapsed().as_nanos() as u64, core::sync::atomic::Ordering::Relaxed);
    }
}

macro_rules! skip {
    ($bit:expr) => {
        #[cfg(feature = "profile")]
        if crate::profile::off($bit) {
            return;
        }
    };
}
pub(crate) use skip;

/// Un quadro decodificato, o uno che un altro filo sta decodificando ([`Job`]).
#[derive(Clone)]
enum Slot {
    Ready(Arc<Frame>),
    Pending { id: u32, poc: i32 },
}

impl Slot {
    fn poc(&self) -> i32 {
        match self {
            Slot::Ready(f) => f.poc,
            Slot::Pending { poc, .. } => *poc,
        }
    }

    /// Il quadro, se è pronto. Quelli in lavorazione non sono mai riferimenti: è un errore chiederli.
    fn frame(&self) -> &Frame {
        match self {
            Slot::Ready(f) => f,
            Slot::Pending { .. } => unreachable!("un quadro non di riferimento non si usa per predire"),
        }
    }

    fn arc(&self) -> Arc<Frame> {
        match self {
            Slot::Ready(f) => f.clone(),
            Slot::Pending { .. } => unreachable!("un quadro non di riferimento non si usa per predire"),
        }
    }
}

/// Una slice da decodificare in un [`Job`]: i suoi parametri, i suoi byte e i suoi riferimenti, già in ordine di lista.
struct Part {
    header: Header,
    pps: Pps,
    sps: Sps,
    data: Vec<u8>,
    at: usize,
    refs: [Vec<Arc<Frame>>; 2],
}

/// Un'immagine da decodificare altrove (per esempio sull'altro core). [`Job::run`] la decodifica, [`Decoder::done`] la
/// riporta. Di solito nessun'altra immagine ne dipende e i suoi riferimenti sono già pronti; con [`Decoder::relay`] no: i
/// lavori si cominciano allora nell'ordine in cui [`Decoder::job`] li dà.
pub struct Job {
    id: u32,
    poc: i32,
    pic: Picture,
    parts: Vec<Part>,
    chroma_qp_offset: [i32; 2],
    /// Il quadro di riferimento che si sta scrivendo: `pic` ne usa i piani e i macroblocchi, che restano suoi.
    target: Option<Arc<Frame>>,
    /// Che cosa fare mentre si aspettano le righe di un riferimento (di base, niente).
    pub idle: fn(),
}

/// Ciò che si chiama a ogni fila di macroblocchi: quante sono finite, e chi porta le righe in PSRAM.
pub type Each<'e> = dyn FnMut(usize, Option<&mut packed::Mover>) + 'e;

impl Drop for Job {
    fn drop(&mut self) {
        if let Some(t) = &self.target {
            for p in &mut self.pic.planes {
                let hollow = p.hollow();
                core::mem::forget(core::mem::replace(p, hollow));
            }
            core::mem::forget(core::mem::take(&mut self.pic.mbs));
            // Anche se nessuno l'ha decodificata: chi l'aspetta deve andare avanti.
            t.rows.finish();
        }
    }
}

/// Un [`Job`] finito.
pub struct Done {
    id: u32,
    frame: Frame,
    /// I riferimenti che ha usato: se intanto sono usciti dal buffer, la loro memoria torna da riusare e non al sistema.
    refs: Vec<Arc<Frame>>,
}

impl Job {
    /// Decodifica le slice e filtra i bordi. Le slice rotte lasciano i loro macroblocchi come sono.
    pub fn run(self) -> Done {
        self.run_with(None)
    }

    /// Come [`Self::run`], col [`packed::Mover`] del filo che lo fa.
    pub fn run_with(self, mover: Option<&mut packed::Mover>) -> Done {
        self.run_between(mover, &mut |_, _| {})
    }

    /// Come [`Self::run_with`]; fra una fila di macroblocchi e l'altra, un paio di millisecondi, chiama `each`: per fare
    /// intanto ciò che non aspetta.
    pub fn run_between(mut self, mut mover: Option<&mut packed::Mover>, each: &mut Each) -> Done {
        let target = self.target.clone();
        let mut each = |rows: usize, m: Option<&mut packed::Mover>| {
            if let Some(t) = &target {
                t.rows.set(rows);
            }
            each(rows, m);
        };
        for p in &self.parts {
            let refs: [Vec<&Frame>; 2] = [p.refs[0].iter().map(|f| &**f).collect(), p.refs[1].iter().map(|f| &**f).collect()];
            if let Ok(mut s) = Slice::new(&p.header, &p.pps, &p.sps, [&refs[0], &refs[1]], &mut self.pic, &p.data, p.at) {
                s.idle = self.idle;
                let _ = s.run_with(mover.as_deref_mut(), &mut each);
            }
        }
        deblock::filter(&mut self.pic, self.chroma_qp_offset, mover);
        self.end(false)
    }

    /// Nessuna immagine la usa come riferimento: si può saltare.
    pub fn spare(&self) -> bool {
        self.target.is_none()
    }

    /// Decodifica senza filtrare i bordi dei blocchi: un quarto di lavoro in meno, per chi è in ritardo. Solo se [`Job::spare`]:
    /// l'immagine è un po' diversa (su un video vero, PSNR 50 dB di mediana e 42 al peggio), ma nessuna predice da lei e
    /// l'errore finisce lì. È il `skip_loop_filter noref` di ffmpeg.
    pub fn light(&mut self) {
        assert!(self.spare(), "un'immagine di riferimento va filtrata");
        self.pic.light = true;
    }

    /// Non la decodifica: torna subito, segnata come [`Frame::dropped`]. Per chi è in ritardo e la salterebbe comunque; solo
    /// se [`Job::spare`].
    pub fn skip(self) -> Done {
        assert!(self.spare(), "un'immagine di riferimento non si salta");
        self.end(true)
    }

    fn end(mut self, dropped: bool) -> Done {
        let (id, poc) = (self.id, self.poc);
        let packed = self.pic.packed.take();
        let hollow = self.pic.planes.each_ref().map(Plane::hollow);
        let (planes, col) = if self.target.is_some() { (hollow, Vec::new()) } else { (core::mem::replace(&mut self.pic.planes, hollow), core::mem::take(&mut self.pic.mbs)) };
        let frame = Frame { planes, poc, id, long_term: false, col, packed, dropped, rows: relay::Rows::all() };
        let refs = core::mem::take(&mut self.parts).into_iter().flat_map(|p| p.refs).flatten().chain(self.target.clone()).collect();
        // Qui finisce `self`, che lascia al quadro i suoi piani e lo segna finito.
        Done { id, frame, refs }
    }
}

/// Un quadro nel buffer dei quadri decodificati.
struct Stored {
    frame: Slot,
    frame_num: u32,
    /// Riferimento a breve termine, a lungo termine (con l'indice), o nessuno.
    short: bool,
    long: Option<u32>,
    /// Ancora da mostrare.
    waiting: bool,
    /// Con [`Decoder::slim`], ciò che si mostrerà di un riferimento: il solo formato del PPA. Così i piani vivono finché
    /// servono a predire, e la copia finché non è stata mostrata. Con [`Decoder::relay`] arriva quando è decodificato.
    face: Option<Slot>,
}

/// L'immagine in corso, con ciò che serve per chiuderla.
struct Current {
    pic: Picture,
    header: Header,
    sps: Sps,
    pps: Pps,
    frame_num: u32,
    poc_msb: i32,
    frame_num_offset: i32,
    /// Le slice tenute per un [`Job`], se l'immagine si decodifica altrove.
    parts: Option<Vec<Part>>,
}

/// Quanti quadri tiene il buffer per livello (Tabella A-1, MaxDpbMbs).
fn max_dpb_mbs(level: u8) -> u32 {
    match level {
        0..=10 => 396,
        11 => 900,
        12 | 13 | 20 => 2376,
        21 => 4752,
        22 | 30 => 8100,
        31 => 18000,
        32 => 20480,
        40 | 41 => 32768,
        42 => 34816,
        50 => 110_400,
        _ => 184_320,
    }
}

/// Quanti quadri finiti si tengono da riusare. Abbastanza da non liberarne mai durante un video: liberati e riallocati,
/// i blocchi grandi si spezzano fra le allocazioni piccole e la memoria si frammenta (misurato sulla scheda).
const POOL: usize = 10;

pub struct Decoder {
    sps: Vec<Option<Sps>>,
    pps: Vec<Option<Pps>>,
    dpb: Vec<Stored>,
    cur: Option<Current>,
    out: VecDeque<Slot>,
    jobs: VecDeque<Job>,
    /// Memoria di quadri finiti, da riusare: piani e macroblocchi. Riusarla evita di allocare e azzerare mezzo MB a
    /// quadro, e di svuotare la cache.
    pool: Vec<([Plane; 3], Vec<Mb>)>,
    /// Lo stesso per il formato del PPA.
    packs: Vec<packed::Packed>,
    /// Le slice decodificate finora: i numeri delle prossime partono da qui.
    slices: u32,
    /// Le immagini non di riferimento diventano [`Job`] da decodificare altrove, invece di decodificarle subito.
    pub parallel: bool,
    /// Ogni quadro anche nel formato del PPA ([`Frame::packed`]): lo scrive il filtro dei bordi, a righe ancora in cache.
    pub packed: bool,
    /// Con `packed`, i quadri che nessuno usa come riferimento tengono solo il formato del PPA: piani e macroblocchi
    /// tornano subito da riusare (circa 600 KB a quadro in 360p). Per chi li mostra soltanto: i piani restano vuoti.
    pub slim: bool,
    /// Chi porta il formato del PPA in PSRAM per i quadri decodificati qui; senza, lo scrive la CPU.
    pub mover: Option<packed::Mover>,
    /// Con `parallel`, `packed` e `slim`: anche le immagini di riferimento diventano [`Job`] ([`relay`]).
    pub relay: bool,
    next_id: u32,
    prev_msb: i32,
    prev_lsb: i32,
    prev_frame_num: u32,
    prev_frame_num_offset: i32,
    max_long: Option<u32>,
    /// Il ritaglio e la gamma dell'ultimo SPS usato.
    pub crop: [u32; 4],
    pub full_range: bool,
    pub bt709: bool,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub fn new() -> Self {
        Self {
            sps: alloc::vec![None; 32],
            pps: alloc::vec![None; 256],
            dpb: Vec::new(),
            cur: None,
            out: VecDeque::new(),
            jobs: VecDeque::new(),
            pool: Vec::new(),
            packs: Vec::new(),
            slim: false,
            slices: 0,
            parallel: false,
            next_id: 0,
            prev_msb: 0,
            prev_lsb: 0,
            prev_frame_num: 0,
            prev_frame_num_offset: 0,
            max_long: None,
            crop: [0; 4],
            full_range: false,
            bt709: false,
            packed: false,
            mover: None,
            relay: false,
        }
    }

    /// Una NAL senza il codice d'inizio né la lunghezza.
    pub fn nal(&mut self, nal: &[u8]) -> Result<(), Error> {
        let (&head, body) = nal.split_first().ok_or(Error::Short)?;
        let (ref_idc, kind) = ((head >> 5) & 3, head & 31);
        match kind {
            1 | 5 => {
                let data = bits::rbsp(body);
                self.slice(&data, kind, ref_idc as u32)
            }
            7 => {
                let s = params::sps(&bits::rbsp(body))?;
                let id = s.id as usize;
                *self.sps.get_mut(id).ok_or(Error::Broken)? = Some(s);
                Ok(())
            }
            8 => {
                let p = params::pps(&bits::rbsp(body))?;
                let id = p.id as usize;
                *self.pps.get_mut(id).ok_or(Error::Broken)? = Some(p);
                Ok(())
            }
            // Fine della sequenza o del flusso: tutto fuori.
            10 | 11 => {
                self.flush();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Prepara la memoria di `sets` quadri (piani e macroblocchi) e di `packs` copie nel formato del PPA, per il primo SPS
    /// arrivato. Presa tutta all'inizio, una dopo l'altra, e poi solo riusata: chi scarica intanto non la può frammentare.
    /// Torna quanti byte ha preso; si ferma alla prima che non c'è.
    pub fn reserve(&mut self, sets: usize, packs: usize) -> usize {
        let Some(sps) = self.sps.iter().flatten().next() else { return 0 };
        let (w, h) = (sps.width_mbs as usize, sps.height_mbs as usize);
        let mut bytes = 0;
        for _ in 0..sets.min(POOL) {
            let planes = [Plane::new(w * 16, h * 16), Plane::new(w * 8, h * 8), Plane::new(w * 8, h * 8)];
            bytes += planes.iter().map(|p| p.data.len()).sum::<usize>() + w * h * core::mem::size_of::<Mb>();
            self.pool.push((planes, alloc::vec![Mb::default(); w * h]));
        }
        if self.packed {
            for _ in 0..packs.min(POOL) {
                self.packs.push(packed::Packed::new(w * 16, h * 16));
                bytes += w * 16 * h * 16 * 3 / 2;
            }
        }
        bytes
    }

    /// Byte di un quadro (piani e macroblocchi) e della sua copia per il PPA, per il primo SPS arrivato.
    pub fn frame_bytes(&self) -> Option<(usize, usize)> {
        let sps = self.sps.iter().flatten().next()?;
        let (w, h) = (sps.width_mbs as usize, sps.height_mbs as usize);
        Some((w * h * (384 + core::mem::size_of::<Mb>()) + 3 * inter::MARGIN, w * h * 384))
    }

    /// Quanti quadri di riferimento tiene il flusso, secondo il primo SPS arrivato.
    pub fn references(&self) -> usize {
        self.sps.iter().flatten().next().map_or(0, |s| s.max_num_ref_frames.max(1) as usize)
    }

    /// Quadri (piani e macroblocchi, e con `packed` le copie) da riusare: con nessuno, la prossima immagine ne prende di nuovi
    /// dalla memoria.
    pub fn spare(&self) -> usize {
        if self.packed { self.pool.len().min(self.packs.len()) } else { self.pool.len() }
    }

    /// Quadri che il decodificatore tiene: nel buffer delle immagini, in uscita, e da riusare.
    pub fn held(&self) -> (usize, usize, usize) {
        (self.dpb.len(), self.out.len(), self.pool.len() + self.packs.len())
    }

    /// Il prossimo quadro da mostrare, se è pronto.
    pub fn take(&mut self) -> Option<Arc<Frame>> {
        match self.out.front()? {
            Slot::Ready(_) => match self.out.pop_front() {
                Some(Slot::Ready(f)) => Some(f),
                _ => None,
            },
            Slot::Pending { .. } => None,
        }
    }

    /// Restituisce un quadro mostrato: se nessun altro lo tiene, la sua memoria serve per i prossimi.
    pub fn recycle(&mut self, f: Arc<Frame>) {
        if let Ok(f) = Arc::try_unwrap(f) {
            self.keep(f);
        }
    }

    /// Mette da parte la memoria di un quadro che nessuno tiene più.
    fn keep(&mut self, f: Frame) {
        if !f.planes[0].data.is_empty() && self.pool.len() < POOL {
            self.pool.push((f.planes, f.col));
        }
        if let Some(k) = f.packed
            && self.packs.len() < POOL
        {
            self.packs.push(k);
        }
    }

    /// Con `slim`, un quadro non di riferimento lascia piani e macroblocchi e tiene il formato del PPA.
    fn thin(&mut self, f: Frame) -> Frame {
        if !self.slim || f.packed.is_none() || f.planes[0].data.is_empty() {
            return f;
        }
        let planes = f.planes.each_ref().map(Plane::hollow);
        let thin = Frame { planes, poc: f.poc, id: f.id, long_term: false, col: Vec::new(), packed: f.packed, dropped: f.dropped, rows: relay::Rows::all() };
        if self.pool.len() < POOL {
            self.pool.push((f.planes, f.col));
        }
        thin
    }

    /// Toglie dal buffer i quadri che non servono più, riusandone la memoria.
    fn prune(&mut self) {
        let mut i = 0;
        while i < self.dpb.len() {
            let s = &mut self.dpb[i];
            if s.short || s.long.is_some() {
                i += 1;
            } else if s.waiting {
                // Non serve più a predire: finché non si mostra, basta la copia.
                if let Some(f) = s.face.take()
                    && let Slot::Ready(old) = core::mem::replace(&mut s.frame, f)
                {
                    self.recycle(old);
                }
                i += 1;
            } else if let Slot::Ready(f) = self.dpb.remove(i).frame {
                self.recycle(f);
            }
        }
    }

    /// Un'immagine da decodificare altrove (con `parallel`).
    pub fn job(&mut self) -> Option<Job> {
        self.jobs.pop_front()
    }

    /// Quante immagini sono state date via e non sono ancora tornate.
    pub fn pending(&self) -> usize {
        self.out.iter().chain(self.dpb.iter().map(|s| s.face.as_ref().unwrap_or(&s.frame))).filter(|s| matches!(s, Slot::Pending { .. })).count() + self.jobs.len()
    }

    /// Riporta un'immagine decodificata altrove.
    pub fn done(&mut self, d: Done) {
        let f = Arc::new(self.thin(d.frame));
        for s in self.out.iter_mut().chain(self.dpb.iter_mut().flat_map(|s| [Some(&mut s.frame), s.face.as_mut()]).flatten()) {
            if matches!(s, Slot::Pending { id, .. } if *id == d.id) {
                *s = Slot::Ready(f.clone());
            }
        }
        for r in d.refs {
            self.recycle(r);
        }
    }

    /// L'immagine in corso è completa: la chiude subito, invece di aspettare che cominci la prossima. Per chi sa dove finisce,
    /// come i campioni di un MP4.
    pub fn close_picture(&mut self) {
        self.finish();
    }

    /// Fine del flusso: chiude l'immagine in corso e fa uscire tutto.
    pub fn flush(&mut self) {
        self.finish();
        self.bump(0);
    }

    fn slice(&mut self, data: &[u8], nal_type: u8, ref_idc: u32) -> Result<(), Error> {
        let (h, pps, sps, at) = {
            let (spss, ppss) = (&self.sps, &self.pps);
            params::header(data, nal_type, ref_idc, |id| {
                let p = ppss.get(id as usize)?.clone()?;
                let s = spss.get(p.sps as usize)?.clone()?;
                Some((p, s))
            })?
        };
        if h.first_mb == 0 {
            self.finish();
            self.start(&h, &pps, &sps)?;
        }
        let Some(cur) = self.cur.as_mut() else { return Err(Error::Missing) };
        if cur.pic.w != sps.width_mbs as usize || cur.pic.h != sps.height_mbs as usize {
            return Err(Error::Broken);
        }
        let lists = lists(&self.dpb, &h, cur, &sps);
        // Un riferimento perso: si prova lo stesso, i blocchi che lo usano restano come sono.
        if let Some(parts) = cur.parts.as_mut() {
            let refs = [lists[0].iter().map(|&i| self.dpb[i].frame.arc()).collect(), lists[1].iter().map(|&i| self.dpb[i].frame.arc()).collect()];
            parts.push(Part { header: h, pps, sps, data: data.to_vec(), at, refs });
            return Ok(());
        }
        let refs: [Vec<&Frame>; 2] = [lists[0].iter().map(|&i| self.dpb[i].frame.frame()).collect(), lists[1].iter().map(|&i| self.dpb[i].frame.frame()).collect()];
        let mut s = Slice::new(&h, &pps, &sps, [&refs[0], &refs[1]], &mut cur.pic, data, at)?;
        s.run_with(self.mover.as_mut(), &mut |_, _| {})
    }

    /// La prima slice di un'immagine: ordine di uscita (8.2.1) e immagine vuota.
    fn start(&mut self, h: &Header, pps: &Pps, sps: &Sps) -> Result<(), Error> {
        let max_frame_num = 1i32 << sps.log2_max_frame_num;
        if h.idr {
            self.prev_msb = 0;
            self.prev_lsb = 0;
            self.prev_frame_num_offset = 0;
            self.prev_frame_num = 0;
        }
        let frame_num_offset = if h.idr {
            0
        } else if self.prev_frame_num > h.frame_num {
            self.prev_frame_num_offset + max_frame_num
        } else {
            self.prev_frame_num_offset
        };
        let (poc, msb) = match sps.poc_type {
            0 => {
                let max = 1i32 << sps.log2_max_poc_lsb;
                let lsb = h.poc_lsb as i32;
                let msb = if lsb < self.prev_lsb && self.prev_lsb - lsb >= max / 2 {
                    self.prev_msb + max
                } else if lsb > self.prev_lsb && lsb - self.prev_lsb > max / 2 {
                    self.prev_msb - max
                } else {
                    self.prev_msb
                };
                let top = msb + lsb;
                (top.min(top + h.delta_poc_bottom), msb)
            }
            1 => {
                let n = sps.offset_for_ref_frame.len() as i32;
                let mut abs = if n != 0 { frame_num_offset + h.frame_num as i32 } else { 0 };
                if h.nal_ref_idc == 0 && abs > 0 {
                    abs -= 1;
                }
                let mut expected = 0;
                if abs > 0 {
                    let delta: i32 = sps.offset_for_ref_frame.iter().sum();
                    let (cycle, inside) = ((abs - 1) / n, (abs - 1) % n);
                    expected = cycle * delta + sps.offset_for_ref_frame[..=inside as usize].iter().sum::<i32>();
                }
                if h.nal_ref_idc == 0 {
                    expected += sps.offset_for_non_ref_pic;
                }
                let top = expected + h.delta_poc[0];
                let bottom = top + sps.offset_for_top_to_bottom_field + h.delta_poc[1];
                (top.min(bottom), 0)
            }
            _ => {
                let t = if h.idr {
                    0
                } else if h.nal_ref_idc == 0 {
                    2 * (frame_num_offset + h.frame_num as i32) - 1
                } else {
                    2 * (frame_num_offset + h.frame_num as i32)
                };
                (t, 0)
            }
        };
        if h.idr {
            // Tutti i quadri di prima escono, e nessuno resta riferimento.
            self.bump(0);
            for s in &mut self.dpb {
                s.short = false;
                s.long = None;
            }
            self.prune();
        }
        let (w, hh) = (sps.width_mbs as usize, sps.height_mbs as usize);
        let (planes, mbs) = match self.pool.pop() {
            Some((p, m)) if p[0].width == w * 16 && p[0].height == hh * 16 && m.len() == w * hh => (p, m),
            _ => ([Plane::new(w * 16, hh * 16), Plane::new(w * 8, hh * 8), Plane::new(w * 8, hh * 8)], alloc::vec![Mb::default(); w * hh]),
        };
        let packed = self.packs.pop();
        let packed = self.packed.then(|| packed.filter(|k| (k.width, k.height) == (w * 16, hh * 16)).unwrap_or_else(|| packed::Packed::new(w * 16, hh * 16)));
        let pic = Picture { planes, mbs, w, h: hh, poc, base: self.slices, filter: Vec::new(), packed, filtered: 0, copied: 0, light: false };
        self.crop = sps.crop;
        self.full_range = sps.full_range;
        self.bt709 = sps.bt709;
        let relay = self.relay && self.packed && self.slim;
        let parts = (self.parallel && (h.nal_ref_idc == 0 || relay)).then(Vec::new);
        self.cur = Some(Current { pic, header: h.clone(), sps: sps.clone(), pps: pps.clone(), frame_num: h.frame_num, poc_msb: msb, frame_num_offset, parts });
        Ok(())
    }

    /// Chiude l'immagine in corso: filtro, marcatura dei riferimenti (8.2.5), buffer e uscita.
    fn finish(&mut self) {
        let Some(mut cur) = self.cur.take() else { return };
        // Le slice tenute per un lavoro avranno i loro numeri quando si decodificano: si contano già adesso.
        self.slices = cur.pic.base + cur.pic.filter.len() as u32 + cur.parts.as_ref().map_or(0, |p| p.len() as u32);
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let mut parts = cur.parts.take();
        if cur.header.nal_ref_idc == 0
            && let Some(parts) = parts.take()
        {
            // Non di riferimento: niente marcatura, e nessuno la userà per predire. Va altrove; nel buffer resta il posto
            // per l'ordine di uscita.
            let poc = cur.pic.poc;
            self.prev_frame_num = cur.frame_num;
            self.prev_frame_num_offset = cur.frame_num_offset;
            self.jobs.push_back(Job { id, poc, pic: cur.pic, parts, chroma_qp_offset: cur.pps.chroma_qp_offset, target: None, idle: core::hint::spin_loop });
            self.dpb.push(Stored { frame: Slot::Pending { id, poc }, frame_num: cur.frame_num, short: false, long: None, waiting: true, face: None });
            self.bump(Self::reorder(&cur.sps));
            return;
        }
        // Con la staffetta il filtro lo fa chi decodifica.
        if parts.is_none() {
            deblock::filter(&mut cur.pic, cur.pps.chroma_qp_offset, self.mover.as_mut());
        }
        let h = &cur.header;
        let mut poc = cur.pic.poc;
        let max_frame_num = 1i32 << cur.sps.log2_max_frame_num;
        let pic_num = |s: &Stored| if s.frame_num > cur.frame_num { s.frame_num as i32 - max_frame_num } else { s.frame_num as i32 };
        let mut long = None;
        let mut mmco5 = false;
        if h.nal_ref_idc != 0 {
            if h.idr {
                self.max_long = if h.long_term_reference { Some(0) } else { None };
                if h.long_term_reference {
                    long = Some(0);
                }
            } else if let Some(ops) = &h.mmco {
                for &(op, a, c) in ops {
                    match op {
                        1 => {
                            let x = cur.frame_num as i32 - (a as i32 + 1);
                            for s in self.dpb.iter_mut().filter(|s| s.short) {
                                if pic_num(s) == x {
                                    s.short = false;
                                }
                            }
                        }
                        2 => self.dpb.iter_mut().filter(|s| s.long == Some(a)).for_each(|s| s.long = None),
                        3 => {
                            let x = cur.frame_num as i32 - (a as i32 + 1);
                            self.dpb.iter_mut().filter(|s| s.long == Some(c)).for_each(|s| s.long = None);
                            for s in self.dpb.iter_mut().filter(|s| s.short) {
                                if pic_num(s) == x {
                                    s.short = false;
                                    s.long = Some(c);
                                }
                            }
                        }
                        4 => {
                            self.max_long = a.checked_sub(1);
                            let max = self.max_long;
                            self.dpb.iter_mut().filter(|s| s.long.is_some_and(|l| max.is_none_or(|m| l > m))).for_each(|s| s.long = None);
                        }
                        5 => {
                            self.dpb.iter_mut().for_each(|s| {
                                s.short = false;
                                s.long = None;
                            });
                            self.max_long = None;
                            mmco5 = true;
                        }
                        6 => {
                            self.dpb.iter_mut().filter(|s| s.long == Some(a)).for_each(|s| s.long = None);
                            long = Some(a);
                        }
                        _ => {}
                    }
                }
            } else {
                let used = self.dpb.iter().filter(|s| s.short || s.long.is_some()).count();
                if used >= cur.sps.max_num_ref_frames.max(1) as usize
                    && let Some(old) = self.dpb.iter_mut().filter(|s| s.short).min_by_key(|s| pic_num(s))
                {
                    old.short = false;
                }
            }
        }
        if mmco5 {
            // Dopo la 5 il quadro conta come primo (8.2.1).
            self.bump(0);
            for f in &mut self.out {
                let _ = f;
            }
            poc = 0;
        }
        let rows = if parts.is_some() { relay::Rows::none() } else { relay::Rows::all() };
        let hollow = cur.pic.planes.each_ref().map(Plane::hollow);
        let planes = core::mem::replace(&mut cur.pic.planes, hollow.clone());
        let mut frame = Frame { planes, poc, id, long_term: long.is_some(), col: core::mem::take(&mut cur.pic.mbs), packed: None, dropped: false, rows };
        let (frame, face) = if let Some(parts) = parts {
            let mut pic = cur.pic;
            let target = Arc::new(frame);
            // SAFETY: `pic` prende in prestito i piani e i macroblocchi di `target` come doppioni che non si liberano mai: lo
            // fa `Job::drop`, che li dimentica, e ogni lavoro tiene `target` finché vive. Li scrive solo il filo del lavoro,
            // e gli altri ne leggono solo le file che `Rows` dice finite.
            pic.planes = unsafe { core::ptr::read(&target.planes) };
            // SAFETY: come sopra. Il vettore vuoto che c'era non ha memoria da liberare.
            pic.mbs = unsafe { core::ptr::read(&target.col) };
            self.jobs.push_back(Job { id, poc, pic, parts, chroma_qp_offset: cur.pps.chroma_qp_offset, target: Some(target.clone()), idle: core::hint::spin_loop });
            (Slot::Ready(target), Some(Slot::Pending { id, poc }))
        } else {
            let packed = cur.pic.packed.take();
            if self.slim && h.nal_ref_idc != 0 && packed.is_some() {
                let face = Frame { planes: hollow, poc, id, long_term: false, col: Vec::new(), packed, dropped: false, rows: relay::Rows::all() };
                (Slot::Ready(Arc::new(frame)), Some(Slot::Ready(Arc::new(face))))
            } else {
                frame.packed = packed;
                (Slot::Ready(Arc::new(if h.nal_ref_idc == 0 { self.thin(frame) } else { frame })), None)
            }
        };
        if h.nal_ref_idc != 0 {
            self.prev_msb = if mmco5 { 0 } else { cur.poc_msb };
            self.prev_lsb = if mmco5 { 0 } else { h.poc_lsb as i32 };
        }
        self.prev_frame_num = if mmco5 { 0 } else { cur.frame_num };
        self.prev_frame_num_offset = if mmco5 { 0 } else { cur.frame_num_offset };
        self.prune();
        self.dpb.push(Stored { frame, frame_num: if mmco5 { 0 } else { cur.frame_num }, short: h.nal_ref_idc != 0 && long.is_none(), long, waiting: true, face });
        self.bump(Self::reorder(&cur.sps));
    }

    /// Quanti quadri possono aspettare prima di uscire (vedi `bump`).
    fn reorder(sps: &Sps) -> usize {
        let size = (max_dpb_mbs(sps.level) / (sps.width_mbs * sps.height_mbs)).clamp(1, 16);
        sps.max_num_reorder_frames.unwrap_or(sps.max_dec_frame_buffering.unwrap_or(size)) as usize
    }

    /// Fa uscire, in ordine, i quadri in attesa finché ne restano al più `keep`.
    fn bump(&mut self, keep: usize) {
        loop {
            let waiting: Vec<usize> = (0..self.dpb.len()).filter(|&i| self.dpb[i].waiting).collect();
            if waiting.len() <= keep {
                break;
            }
            let i = *waiting.iter().min_by_key(|&&i| self.dpb[i].frame.poc()).unwrap();
            self.dpb[i].waiting = false;
            let face = self.dpb[i].face.take();
            let slot = face.unwrap_or_else(|| self.dpb[i].frame.clone());
            self.out.push_back(slot);
        }
        self.prune();
    }
}

/// Le liste dei riferimenti (8.2.4): indici nel buffer.
fn lists(dpb: &[Stored], h: &Header, cur: &Current, sps: &Sps) -> [Vec<usize>; 2] {
    let max = 1i32 << sps.log2_max_frame_num;
    let pic_num = |s: &Stored| if s.frame_num > cur.frame_num { s.frame_num as i32 - max } else { s.frame_num as i32 };
    let short: Vec<usize> = (0..dpb.len()).filter(|&i| dpb[i].short).collect();
    let mut long: Vec<usize> = (0..dpb.len()).filter(|&i| dpb[i].long.is_some()).collect();
    long.sort_by_key(|&i| dpb[i].long);
    let poc = cur.pic.poc;
    let mut out = [Vec::new(), Vec::new()];
    match h.kind {
        Kind::I => return out,
        Kind::P => {
            let mut s = short.clone();
            s.sort_by_key(|&i| -pic_num(&dpb[i]));
            out[0] = s;
            out[0].extend(&long);
        }
        Kind::B => {
            let mut before: Vec<usize> = short.iter().copied().filter(|&i| dpb[i].frame.poc() < poc).collect();
            let mut after: Vec<usize> = short.iter().copied().filter(|&i| dpb[i].frame.poc() > poc).collect();
            before.sort_by_key(|&i| -dpb[i].frame.poc());
            after.sort_by_key(|&i| dpb[i].frame.poc());
            out[0] = before.iter().chain(&after).chain(&long).copied().collect();
            out[1] = after.iter().chain(&before).chain(&long).copied().collect();
            if out[1].len() > 1 && out[0] == out[1] {
                out[1].swap(0, 1);
            }
        }
    }
    for (list, o) in out.iter_mut().enumerate() {
        let n = h.num_ref_idx[list] as usize;
        let mut pred = cur.frame_num as i32;
        for (k, &(idc, v)) in h.modification[list].iter().enumerate() {
            let pick = match idc {
                0 | 1 => {
                    let d = v as i32 + 1;
                    let mut no_wrap = if idc == 0 { pred - d } else { pred + d };
                    if no_wrap < 0 {
                        no_wrap += max;
                    } else if no_wrap >= max {
                        no_wrap -= max;
                    }
                    pred = no_wrap;
                    let num = if no_wrap > cur.frame_num as i32 { no_wrap - max } else { no_wrap };
                    short.iter().copied().find(|&i| pic_num(&dpb[i]) == num)
                }
                2 => long.iter().copied().find(|&i| dpb[i].long == Some(v)),
                _ => None,
            };
            let Some(p) = pick else { continue };
            o.insert(k.min(o.len()), p);
            if let Some(dup) = (k + 1..o.len()).find(|&j| o[j] == p) {
                o.remove(dup);
            }
        }
        o.truncate(n);
    }
    out
}

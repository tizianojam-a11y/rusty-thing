//! Percorso veloce dei layer di tile: tile già convertiti in RGB565, composti a blocchi di 8 pixel.
//!
//! La tavolozza costa una lettura per pixel e nessuna istruzione vettoriale la evita. Con i tile
//! già in RGB565 comporre una riga diventa "carica otto pixel, maschera, unisci, scrivi": il lavoro
//! adatto a un registro da 128 bit. In cambio ogni tile occupa 128 byte invece di 64, e chi cambia
//! la tavolozza deve riconvertire (`convert`).

use core::mem::MaybeUninit;

#[cfg(all(target_arch = "riscv32", feature = "esp32p4"))]
use crate::pie::compose;

use crate::{Layer, MapEntry, Rgb565, TILE, TILE_BYTES, Tileset};

/// Colore che nei tile convertiti vuol dire "trasparente" (magenta puro). Se la tavolozza lo
/// contiene come colore vero, si disegna [`KEY_REPLACEMENT`], la tinta più vicina.
pub const KEY: Rgb565 = 0xF81F;
pub const KEY_REPLACEMENT: Rgb565 = 0xF81E;

/// Larghezza massima di una riga, in blocchi da 8 pixel: oltre si usa il percorso normale.
pub const MAX_BLOCKS: usize = 128;

/// Un tile convertito. L'allineamento è quello dei registri vettoriali.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
pub struct DirectTile {
    pub rows: [[Rgb565; TILE]; TILE],
}

impl DirectTile {
    pub const EMPTY: Self = Self { rows: [[KEY; TILE]; TILE] };
}

static TRANSPARENT: DirectTile = DirectTile::EMPTY;

/// Per ogni riga di un tile (bit 0 = riga 0): non ha pixel trasparenti, non ha pixel visibili.
#[derive(Clone, Copy, Default)]
pub struct TileInfo {
    pub opaque: u8,
    pub empty: u8,
}

/// Un tileset convertito con una certa tavolozza.
#[derive(Clone, Copy)]
pub struct DirectTiles<'a> {
    pub(crate) tiles: &'a [DirectTile],
    pub(crate) info: &'a [TileInfo],
}

impl<'a> DirectTiles<'a> {
    pub const NONE: Self = Self { tiles: &[], info: &[] };

    /// Rimette insieme due buffer già riempiti da [`convert`](Self::convert).
    pub fn from_parts(tiles: &'a [DirectTile], info: &'a [TileInfo]) -> Self {
        assert_eq!(tiles.len(), info.len());
        Self { tiles, info }
    }

    /// Converte `src` nei buffer dati, che devono bastare per tutti i suoi tile.
    pub fn convert(src: &Tileset, pal: &[Rgb565; 256], tiles: &'a mut [DirectTile], info: &'a mut [TileInfo]) -> Self {
        let n = src.count();
        let (tiles, info) = (&mut tiles[..n], &mut info[..n]);
        for (i, (tile, info)) in tiles.iter_mut().zip(info.iter_mut()).enumerate() {
            *info = TileInfo::default();
            for (r, row) in tile.rows.iter_mut().enumerate() {
                let idx = &src.pixels[i * TILE_BYTES + r * TILE..][..TILE];
                for (d, &c) in row.iter_mut().zip(idx) {
                    *d = match (c, pal[c as usize]) {
                        (0, _) => KEY,
                        (_, KEY) => KEY_REPLACEMENT,
                        (_, color) => color,
                    };
                }
                info.opaque |= (idx.iter().all(|&c| c != 0) as u8) << r;
                info.empty |= (idx.iter().all(|&c| c == 0) as u8) << r;
            }
        }
        Self { tiles, info }
    }
}

/// I puntatori ai tile di un layer su una fila. Non si inizializzano in blocco: azzerare 4 KB a
/// fascia costava 0,9 ms a frame.
pub(crate) type TilePtrs = [MaybeUninit<*const DirectTile>; MAX_BLOCKS + 1];

/// Cosa si sa di una fila di tile che attraversa lo schermo. Nelle maschere il bit `r` è la riga
/// `r` dei tile.
#[derive(Clone, Copy)]
struct TileRun {
    /// Righe in cui tutti i tile sono opachi.
    opaque: u8,
    /// Intervallo di tile con qualcosa da disegnare, `first >= last` se nessuno.
    first: usize,
    last: usize,
    has_flips: bool,
    has_prio: bool,
}

impl TileRun {
    const NONE: Self = Self { opaque: 0, first: 0, last: 0, has_flips: false, has_prio: false };

    fn scan(ptrs: &mut TilePtrs, direct: &DirectTiles, map_row: &[MapEntry], mut tx: usize, n: usize) -> Self {
        let mut run = Self { opaque: 0xFF, first: n, ..Self::NONE };
        if n <= MAX_BLOCKS {
            ptrs[n].write(&raw const TRANSPARENT);
        }
        for (i, slot) in ptrs[..n].iter_mut().enumerate() {
            let slot = slot.write(&raw const TRANSPARENT);
            let entry = map_row[tx];
            tx += 1;
            if tx == map_row.len() {
                tx = 0;
            }
            // Priorità e tile specchiati sono rari: li disegna il percorso normale.
            if entry.0 > 0x0FFF && (entry.prio() || entry.flip_x() || entry.flip_y()) {
                run.has_prio |= entry.prio();
                run.has_flips |= !entry.prio();
                run.opaque = 0;
                continue;
            }
            let mut tile = entry.tile();
            if tile >= direct.tiles.len() {
                tile %= direct.tiles.len();
            }
            let info = direct.info[tile];
            run.opaque &= info.opaque;
            if info.empty != 0xFF {
                *slot = &direct.tiles[tile];
                run.first = run.first.min(i);
                run.last = i + 1;
            }
        }
        run
    }
}

/// Un layer di tile pronto per le [`BAND`] righe di una fascia, che toccano al massimo due file di
/// tile. Nelle maschere pubbliche il bit `l` è la riga `l` della fascia.
pub(crate) struct Strip<'p> {
    ptrs: &'p [TilePtrs; 2],
    runs: [TileRun; 2],
    /// Riga dentro il tile della prima riga della fascia.
    in_y: usize,
    skip: usize,
    pub opaque: u8,
    pub prio: u8,
    pub flips: u8,
}

impl<'p> Strip<'p> {
    /// Prepara il layer per le righe da `y` in poi. `layer` e `w` devono essere adatti ([`usable`]).
    pub(crate) fn new(layer: &Layer, ptrs: &'p mut [TilePtrs; 2], w: usize, y: i32) -> Self {
        let sy = wrap(y + layer.scroll_y, layer.map_h * TILE);
        let sx = wrap(layer.scroll_x, layer.map_w * TILE);
        let (ty, in_y, skip) = (sy / TILE, sy % TILE, sx % TILE);
        // Con lo scroll a metà tile la riga tocca un tile in più.
        let n = w / TILE + (skip != 0) as usize;
        let mut runs = [TileRun::NONE; 2];
        for (k, (run, ptrs)) in runs.iter_mut().zip(ptrs.iter_mut()).enumerate() {
            if k == 1 && in_y == 0 {
                break;
            }
            let ty = if ty + k == layer.map_h { 0 } else { ty + k };
            *run = TileRun::scan(ptrs, &layer.tiles.direct, &layer.map[ty * layer.map_w..][..layer.map_w], sx / TILE, n);
        }
        // Le righe della fascia: prima quelle della fila 0 da `in_y` in poi, dopo quelle della 1.
        let lines = |a: u8, b: u8| a >> in_y | ((b as u32) << (TILE - in_y)) as u8;
        let all = |b: bool| if b { 0xFF } else { 0 };
        Self {
            ptrs,
            in_y,
            skip,
            opaque: lines(runs[0].opaque, runs[1].opaque),
            prio: lines(all(runs[0].has_prio), all(runs[1].has_prio)),
            flips: lines(all(runs[0].has_flips), all(runs[1].has_flips)),
            runs,
        }
    }

    /// Disegna la riga `line` della fascia, tranne i tile con priorità o specchiati.
    pub(crate) fn draw(&self, row: &mut [u16], line: usize) {
        let k = (self.in_y + line) / TILE;
        let run = &self.runs[k];
        if run.first >= run.last {
            return;
        }
        // Con `skip` il blocco `i` prende pixel dai tile `i` e `i + 1`.
        let from = run.first.saturating_sub((self.skip > 0) as usize);
        let to = run.last.min(row.len() / TILE);
        if from >= to {
            return;
        }
        let dst = &mut row.as_chunks_mut::<TILE>().0[from..to];
        let src = &self.ptrs[k][from..to + 1];
        // SAFETY: `scan` ha scritto le prime `blocks + 1` voci, e `to <= blocks`.
        let src = unsafe { core::slice::from_raw_parts(src.as_ptr().cast::<*const DirectTile>(), src.len()) };
        // SAFETY: ogni puntatore viene dai tile del layer, vivo quanto la scena, o da
        // `TRANSPARENT`; gli indici sono minori di 8; `usable` ha verificato l'allineamento.
        unsafe { compose(dst, src, (self.in_y + line) % TILE, self.skip, self.opaque >> line & 1 == 1) };
    }
}

/// Resto positivo, senza divisione quando il lato è una potenza di due.
#[inline]
fn wrap(v: i32, side: usize) -> usize {
    if side.is_power_of_two() { v as usize & (side - 1) } else { v.rem_euclid(side as i32) as usize }
}

/// `true` se il percorso veloce sa disegnare questo layer su righe come `row`.
#[inline]
pub(crate) fn usable(layer: &Layer, row: &[u16]) -> bool {
    layer.affine.is_none() && layer.map_w > 0 && layer.map_h > 0 && row_fits(&layer.tiles.direct, row)
}

/// `true` se la riga è adatta al percorso veloce e i tile sono convertiti.
#[inline]
pub(crate) fn row_fits(tiles: &DirectTiles, row: &[u16]) -> bool {
    !tiles.tiles.is_empty() && row.len() % TILE == 0 && row.len() <= MAX_BLOCKS * TILE && row.as_ptr() as usize % 16 == 0
}

/// Uno sprite (o una sua fila di tile) pronto da disegnare su più righe.
pub(crate) struct SpriteRow {
    src: [*const DirectTile; 5],
    base: usize,
    block: usize,
    blocks: usize,
    skip: usize,
}

impl SpriteRow {
    /// `across` tile affiancati (1 o 2) a partire da `first`, con il bordo sinistro in `x`, su una
    /// riga larga `w`. `None` se è tutto fuori.
    #[inline]
    pub(crate) fn new(tiles: &DirectTiles, first: usize, across: usize, x: i32, w: usize) -> Option<Self> {
        let (block, shift) = (x >> 3, (x & 7) as usize);
        // Fuori griglia lo sprite tocca un blocco in più: comincia a metà del tile vuoto a sinistra.
        let (base, blocks, skip) = if shift == 0 { (1, across as i32, 0) } else { (0, across as i32 + 1, TILE - shift) };
        let (from, to) = ((-block).max(0), blocks.min((w / TILE) as i32 - block));
        if from >= to {
            return None;
        }
        let mut src: [*const DirectTile; 5] = [&raw const TRANSPARENT; 5];
        for (k, slot) in src[1..].iter_mut().take(across).enumerate() {
            let mut t = first + k;
            if t >= tiles.tiles.len() {
                t %= tiles.tiles.len();
            }
            *slot = &tiles.tiles[t];
        }
        Some(Self { src, base: base + from as usize, block: (block + from) as usize, blocks: (to - from) as usize, skip })
    }

    /// `row` deve aver superato [`row_fits`] ed essere larga quanto il `w` dato a `new`.
    #[inline]
    pub(crate) fn draw(&self, in_y: usize, row: &mut [u16]) {
        let dst = &mut row.as_chunks_mut::<TILE>().0[self.block..self.block + self.blocks];
        let src = &self.src[self.base..self.base + self.blocks + 1];
        // SAFETY: puntatori a tile vivi quanto la scena o a `TRANSPARENT`; `src` ha un elemento più
        // di `dst`; `in_y` e `skip` sono minori di 8; l'allineamento è garantito da `row_fits`.
        unsafe { compose(dst, src, in_y, self.skip, false) };
    }
}

/// Sovrappone a `dst` la riga `in_y` dei tile `src`, spostata di `skip` pixel verso sinistra.
///
/// # Safety
/// `src.len() == dst.len() + 1`, puntatori validi, `in_y < 8`, `skip < 8`, `dst` allineato a 16.
/// Con `opaque` nessun pixel usato può essere trasparente.
#[cfg(not(all(target_arch = "riscv32", feature = "esp32p4")))]
unsafe fn compose(dst: &mut [[u16; TILE]], src: &[*const DirectTile], in_y: usize, skip: usize, opaque: bool) {
    for (i, d) in dst.iter_mut().enumerate() {
        // SAFETY: garantito da chi chiama.
        let (a, b) = unsafe { (&(*src[i]).rows[in_y], &(*src[i + 1]).rows[in_y]) };
        for (x, d) in d.iter_mut().enumerate() {
            let at = x + skip;
            let c = if at < TILE { a[at] } else { b[at - TILE] };
            if opaque || c != KEY {
                *d = c;
            }
        }
    }
}

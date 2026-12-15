//! Percorso veloce dei layer di tile: tile già convertiti in RGB565, composti a blocchi di 8 pixel.
//!
//! La tavolozza costa una lettura per pixel e nessuna istruzione vettoriale la evita. Con i tile
//! già in RGB565 comporre una riga diventa "carica otto pixel, maschera, unisci, scrivi": il lavoro
//! adatto a un registro da 128 bit. In cambio ogni tile occupa 128 byte invece di 64, e chi cambia
//! la tavolozza deve riconvertire (`convert`).

use core::mem::MaybeUninit;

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

/// I puntatori ai tile di un layer su una riga. Stanno a parte da [`TileRun`] perché non si
/// inizializzano: azzerare 4 KB a fascia costava 0,9 ms a frame. Validi i primi `n` di `prepare`, più uno.
pub(crate) type TilePtrs = [MaybeUninit<*const DirectTile>; MAX_BLOCKS + 1];

/// Cosa si sa dei tile di un layer che toccano una riga di schermo. Vale per tutte le righe della stessa fila
/// di tile, quindi di solito si prepara una volta ogni otto righe.
pub(crate) struct TileRun {
    key: (usize, usize),
    /// Righe in cui tutti i tile sono opachi.
    opaque: u8,
    /// Intervallo di tile con qualcosa da disegnare, `first >= last` se nessuno.
    first: usize,
    last: usize,
    has_flips: bool,
    has_prio: bool,
}

impl TileRun {
    pub(crate) const NEW: Self = Self {
        key: (usize::MAX, 0),
        opaque: 0,
        first: 0,
        last: 0,
        has_flips: false,
        has_prio: false,
    };

    fn prepare(&mut self, tiles: &mut TilePtrs, direct: &DirectTiles, map_row: &[MapEntry], key: (usize, usize), n: usize) {
        if self.key == key {
            return;
        }
        (self.key, self.opaque, self.first, self.last) = (key, 0xFF, n, 0);
        (self.has_flips, self.has_prio) = (false, false);
        if n <= MAX_BLOCKS {
            tiles[n].write(&raw const TRANSPARENT);
        }
        let mut tx = key.1;
        for (i, slot) in tiles[..n].iter_mut().enumerate() {
            let slot = slot.write(&raw const TRANSPARENT);
            let entry = map_row[tx];
            tx += 1;
            if tx == map_row.len() {
                tx = 0;
            }
            if entry.0 > 0x0FFF {
                // Priorità e tile specchiati sono rari: li disegna il percorso normale.
                self.has_prio |= entry.prio();
                self.has_flips |= !entry.prio() && (entry.flip_x() || entry.flip_y());
                if entry.prio() || entry.flip_x() || entry.flip_y() {
                    self.opaque = 0;
                    continue;
                }
            }
            let mut tile = entry.tile();
            if tile >= direct.tiles.len() {
                tile %= direct.tiles.len();
            }
            let info = direct.info[tile];
            self.opaque &= info.opaque;
            if info.empty != 0xFF {
                *slot = &direct.tiles[tile];
                self.first = self.first.min(i);
                self.last = i + 1;
            }
        }
    }
}

/// Cosa resta da fare dopo il percorso veloce.
pub(crate) struct Outcome {
    pub has_prio: bool,
    pub has_flips: bool,
}

/// `true` se il percorso veloce sa disegnare questo layer su righe come `row`.
pub(crate) fn usable(layer: &Layer, row: &[u16]) -> bool {
    layer.affine.is_none()
        && !layer.tiles.direct.tiles.is_empty()
        && layer.map_w > 0
        && layer.map_h > 0
        && row.len() % TILE == 0
        && row.len() <= MAX_BLOCKS * TILE
        && row.as_ptr() as usize % 16 == 0
}

/// Cosa si sa di una riga del layer prima di disegnarla.
pub(crate) struct Look {
    /// Copre tutta la riga: quello che sta sotto non si vede.
    pub covers: bool,
    pub has_prio: bool,
}

pub(crate) fn look(layer: &Layer, run: &mut TileRun, tiles: &mut TilePtrs, w: usize, y: i32) -> Look {
    let (in_y, _) = locate(layer, run, tiles, w, y);
    Look { covers: run.opaque >> in_y & 1 == 1, has_prio: run.has_prio }
}

/// Prepara l'elenco dei tile. Restituisce la riga dentro il tile e i pixel da saltare a sinistra.
fn locate(layer: &Layer, run: &mut TileRun, tiles: &mut TilePtrs, w: usize, y: i32) -> (usize, usize) {
    let sy = wrap(y + layer.scroll_y, layer.map_h * TILE);
    let sx = wrap(layer.scroll_x, layer.map_w * TILE);
    let map_row = &layer.map[sy / TILE * layer.map_w..][..layer.map_w];
    // Con lo scroll a metà tile la riga tocca un tile in più.
    let n = w / TILE + (sx % TILE != 0) as usize;
    run.prepare(tiles, &layer.tiles.direct, map_row, (sy / TILE, sx / TILE), n);
    (sy % TILE, sx % TILE)
}

/// Resto positivo, senza divisione quando il lato è una potenza di due.
#[inline]
fn wrap(v: i32, side: usize) -> usize {
    if side.is_power_of_two() { v as usize & (side - 1) } else { v.rem_euclid(side as i32) as usize }
}

/// Disegna una riga del layer, tranne i tile con priorità o specchiati.
pub(crate) fn draw(layer: &Layer, run: &mut TileRun, tiles: &mut TilePtrs, row: &mut [u16], y: i32) -> Outcome {
    let blocks = row.len() / TILE;
    let (in_y, skip) = locate(layer, run, tiles, row.len(), y);
    let (mut from, mut to) = (run.first, run.last.min(blocks));
    if skip > 0 {
        // Il blocco `i` prende pixel dai tile `i` e `i + 1`.
        from = from.saturating_sub(1);
    }
    to = to.max(from);
    if run.first < run.last && from < to {
        let opaque = run.opaque >> in_y & 1 == 1;
        let dst = row[from * TILE..to * TILE].as_chunks_mut::<TILE>().0;
        // Un puntatore in più del numero di blocchi: con `skip` zero l'ultimo non viene usato, ma
        // può essere letto, e punta comunque a un tile valido.
        let src = &tiles[from..to + 1];
        // SAFETY: `to <= blocks`, e `prepare` ha scritto almeno le prime `blocks + 1` voci.
        let src = unsafe { core::slice::from_raw_parts(src.as_ptr().cast::<*const DirectTile>(), src.len()) };
        // SAFETY: ogni puntatore viene da `direct.tiles`, vivo quanto `layer`, o da `TRANSPARENT`;
        // `in_y` e `skip` sono minori di 8; `usable` ha verificato l'allineamento di `row`.
        unsafe { compose(dst, src, in_y, skip, opaque) };
    }
    Outcome { has_prio: run.has_prio, has_flips: run.has_flips }
}

/// Sovrappone a `dst` la riga `in_y` dei tile `src`, spostata di `skip` pixel verso sinistra.
///
/// # Safety
/// `src.len() == dst.len() + 1`, puntatori validi, `in_y < 8`, `skip < 8`, `dst` allineato a 16.
/// Con `opaque` nessun pixel usato può essere trasparente.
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

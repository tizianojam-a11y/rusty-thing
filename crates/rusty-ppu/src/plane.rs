//! Percorso veloce dei layer affini (Mode 7): mappa e tile convertiti in tabelle di u32.
//!
//! Il costo per pixel non dipende più da quanti tile si attraversano: coordinate, voce di mappa e
//! colore si calcolano con le stesse operazioni per ogni pixel, otto alla volta sul P4. Le tabelle
//! sono di u32 perché le letture indicizzate del P4 (`esp.ldxq.32`) lavorano solo a 32 bit.

use crate::{Affine, AffineLine, DirectTiles, Layer, TILE, TILE_BYTES, direct::KEY};

/// Larghezza minima della mappa convertita, in tile: quelle più strette si ripetono.
const MIN_W: usize = 64;
/// La voce convertita sta in 16 bit: 10 di tile, 6 di posizione dentro il tile.
const MAX_TILES: usize = 1023;

/// Mappa e tile di un layer affine, già convertiti. Se cambiano mappa, tile o tavolozza, va rifatta.
#[derive(Clone, Copy)]
pub struct PlaneTiles<'a> {
    /// `tile * 64`, con i 6 bit bassi da combinare in XOR con la posizione nel tile: così
    /// specchiare un tile non costa nulla.
    pub(crate) map: &'a [u32],
    /// I colori, 64 per tile. In fondo c'è un tile trasparente, per le voci con priorità.
    pub(crate) texels: &'a [u32],
    pub(crate) info: PlaneInfo,
}

/// Ciò che `convert` ha scoperto della mappa: serve a ricomporre i buffer con
/// [`PlaneTiles::from_parts`].
#[derive(Clone, Copy)]
pub struct PlaneInfo {
    /// Logaritmo della larghezza in tile.
    pub(crate) log2_w: u32,
    pub(crate) h: usize,
    pub(crate) has_prio: bool,
    /// Nessun pixel trasparente in tutta la mappa.
    pub(crate) opaque: bool,
}

impl<'a> PlaneTiles<'a> {
    /// Elementi che servono nei due buffer (mappa, colori) per [`convert`](Self::convert).
    pub fn sizes(layer: &Layer) -> (usize, usize) {
        (layer.map_w.max(MIN_W) * layer.map_h, (layer.tiles.direct.tiles.len() + 1) * TILE_BYTES)
    }

    /// Converte `layer`, che deve avere i tile già in RGB565. `None` se la mappa non si presta: lati
    /// non potenza di due, oltre 65.536 voci o oltre 1023 tile.
    pub fn convert(layer: &Layer, map: &'a mut [u32], texels: &'a mut [u32]) -> Option<Self> {
        let direct: &DirectTiles = &layer.tiles.direct;
        let n = direct.tiles.len();
        let (map_len, texel_len) = Self::sizes(layer);
        if n == 0 || n > MAX_TILES || !layer.map_w.is_power_of_two() || !layer.map_h.is_power_of_two() || map_len > 1 << 16 {
            return None;
        }
        let w = layer.map_w.max(MIN_W);
        let (map, texels) = (map.get_mut(..map_len)?, texels.get_mut(..texel_len)?);
        let (colors, empty) = texels.split_at_mut(n * TILE_BYTES);
        for (d, s) in colors.iter_mut().zip(direct.tiles.iter().flat_map(|t| t.rows.as_flattened())) {
            *d = *s as u32;
        }
        empty.fill(KEY as u32);

        let (mut has_prio, mut opaque) = (false, true);
        for (y, row) in map.chunks_exact_mut(w).enumerate() {
            for (x, d) in row.iter_mut().enumerate() {
                let e = layer.map[y * layer.map_w + x % layer.map_w];
                if e.prio() {
                    has_prio = true;
                    opaque = false;
                    *d = (n * TILE_BYTES) as u32;
                    continue;
                }
                let tile = e.tile() % n;
                opaque &= direct.info[tile].opaque == 0xFF;
                let flip = if e.flip_x() { TILE - 1 } else { 0 } | if e.flip_y() { TILE_BYTES - TILE } else { 0 };
                *d = (tile * TILE_BYTES | flip) as u32;
            }
        }
        Some(Self { map, texels, info: PlaneInfo { log2_w: w.trailing_zeros(), h: layer.map_h, has_prio, opaque } })
    }

    pub fn info(&self) -> PlaneInfo {
        self.info
    }

    /// Rimette insieme due buffer riempiti da [`convert`](Self::convert), con le sue informazioni.
    ///
    /// # Safety
    /// `map` e `texels` devono essere i buffer passati a *quella* chiamata di `convert`, non più
    /// modificati: il ciclo vettoriale legge dalle tabelle senza controllare gli indici.
    pub unsafe fn from_parts(map: &'a [u32], texels: &'a [u32], info: PlaneInfo) -> Self {
        debug_assert_eq!(map.len(), info.h << info.log2_w);
        Self { map, texels, info }
    }
}

/// `true` se `row` è adatta al percorso veloce.
pub(crate) fn usable<'a>(aff: &Affine<'a>, row: &[u16]) -> Option<PlaneTiles<'a>> {
    aff.plane.filter(|_| aff.wrap && row.len() % TILE == 0 && row.len() <= crate::MAX_ROW && row.as_ptr() as usize % 16 == 0)
}

/// Disegna una riga, tranne i tile con priorità.
pub(crate) fn draw(p: &PlaneTiles, line: &AffineLine, row: &mut [u16]) {
    #[cfg(all(target_arch = "riscv32", feature = "esp32p4"))]
    // SAFETY: `usable` ha verificato allineamento e lunghezza di `row`; gli indici sono mascherati
    // sulle dimensioni delle tabelle costruite da `convert`.
    unsafe {
        crate::pie::plane_row(p, line, row)
    };
    #[cfg(not(all(target_arch = "riscv32", feature = "esp32p4")))]
    {
        use crate::FP_SHIFT;
        const SHIFT: u32 = FP_SHIFT + TILE.trailing_zeros();
        let (mut u, mut v) = (line.u0, line.v0);
        for d in row {
            let (tx, ty) = ((u >> SHIFT) as usize & ((1 << p.info.log2_w) - 1), (v >> SHIFT) as usize & (p.info.h - 1));
            let inside = ((v >> FP_SHIFT) as usize & (TILE - 1)) * TILE | ((u >> FP_SHIFT) as usize & (TILE - 1));
            let c = p.texels[p.map[ty << p.info.log2_w | tx] as usize ^ inside] as u16;
            if c != KEY {
                *d = c;
            }
            u = u.wrapping_add(line.du);
            v = v.wrapping_add(line.dv);
        }
    }
}

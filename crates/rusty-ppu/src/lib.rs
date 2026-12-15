//! rusty-ppu: la PPU software di Rusty-thing.
//!
//! Modello in stile console a 16 bit: layer di tile con scroll, sprite con
//! priorità, una palette globale RGB565. Tutto `no_std`, nessuna allocazione:
//! l'app possiede tileset, tilemap e OAM, la PPU li legge e scrive righe nel
//! framebuffer. Questo stesso codice gira sul simulatore (host) e sul P4; sul
//! P4 i cicli interni verranno sostituiti da versioni PIE/SIMD con lo stesso
//! contratto.
//!
//! Formato pixel: RGB565 little-endian, come il pannello via DSI/2D-DMA.
//! Tile: 8×8, 8 bit per pixel (indice nella palette), 64 byte per tile.
//! Indice 0 = trasparente nei layer e negli sprite.

#![cfg_attr(not(feature = "std"), no_std)]

#[cfg(test)]
mod reference;

pub const TILE: usize = 8;
pub const TILE_BYTES: usize = TILE * TILE;
pub const MAX_LAYERS: usize = 8;
pub const MAX_SPRITES: usize = 512;
/// Limite di sprite per scanline (come i 32 del SNES, ma più generoso).
pub const SPRITES_PER_LINE: usize = 64;

/// Un pixel RGB565.
pub type Rgb565 = u16;

#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> Rgb565 {
    (((r as u16) & 0xF8) << 8) | (((g as u16) & 0xFC) << 3) | ((b as u16) >> 3)
}

/// Voce di tilemap: 12 bit indice tile, bit 12 priorità, bit 14 flip X, bit 15 flip Y.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
#[repr(transparent)]
pub struct MapEntry(pub u16);

impl MapEntry {
    pub const FLIP_X: u16 = 1 << 14;
    pub const FLIP_Y: u16 = 1 << 15;
    pub const PRIO: u16 = 1 << 12;

    #[inline]
    pub const fn new(tile: u16) -> Self {
        Self(tile & 0x0FFF)
    }
    #[inline]
    pub const fn with_flags(tile: u16, flags: u16) -> Self {
        Self((tile & 0x0FFF) | flags)
    }
    #[inline]
    pub const fn tile(self) -> usize {
        (self.0 & 0x0FFF) as usize
    }
    #[inline]
    pub const fn flip_x(self) -> bool {
        self.0 & Self::FLIP_X != 0
    }
    #[inline]
    pub const fn flip_y(self) -> bool {
        self.0 & Self::FLIP_Y != 0
    }
    #[inline]
    pub const fn prio(self) -> bool {
        self.0 & Self::PRIO != 0
    }
}

/// Un tileset: `count` tile da 64 byte consecutivi.
#[derive(Clone, Copy)]
pub struct Tileset<'a> {
    pub pixels: &'a [u8],
}

impl<'a> Tileset<'a> {
    pub const fn new(pixels: &'a [u8]) -> Self {
        Self { pixels }
    }
    #[inline]
    pub fn count(&self) -> usize {
        self.pixels.len() / TILE_BYTES
    }
    /// Riga `row` (0..8) del tile `idx`: 8 indici di palette.
    #[inline]
    pub fn row(&self, idx: usize, row: usize) -> &'a [u8] {
        let base = (idx % self.count().max(1)) * TILE_BYTES + row * TILE;
        &self.pixels[base..base + TILE]
    }
}

/// Bit frazionari della virgola fissa usata dai layer affini (16.16).
pub const FP_SHIFT: u32 = 16;
/// 1.0 in virgola fissa 16.16.
pub const FP_ONE: i32 = 1 << FP_SHIFT;

/// Parametri affini di una scanline (Mode 7), in virgola fissa 16.16 e in
/// pixel della mappa: il texel del pixel `x` della riga è `(u0 + x·du, v0 + x·dv)`.
///
/// Le coordinate vivono in un `i32` 16.16, quindi valgono entro ±32767 pixel
/// di mappa; oltre fanno wrap (innocuo sulle mappe con lato potenza di due).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct AffineLine {
    pub u0: i32,
    pub v0: i32,
    pub du: i32,
    pub dv: i32,
}

impl AffineLine {
    /// Nessuna trasformazione: la riga `y` dello schermo legge la riga `y` della mappa.
    #[inline]
    pub const fn identity(y: i32) -> Self {
        Self { u0: 0, v0: y << FP_SHIFT, du: FP_ONE, dv: 0 }
    }

    /// Riga `y` della trasformazione `u = a·x + b·y + tx`, `v = c·x + d·y + ty`
    /// (tutti i coefficienti in 16.16): rotazione e zoom uniformi su tutto lo schermo.
    #[inline]
    pub const fn from_matrix(a: i32, b: i32, c: i32, d: i32, tx: i32, ty: i32, y: i32) -> Self {
        Self {
            u0: b.wrapping_mul(y).wrapping_add(tx),
            v0: d.wrapping_mul(y).wrapping_add(ty),
            du: a,
            dv: c,
        }
    }

    /// Riga di un pavimento in prospettiva (stile F-Zero).
    ///
    /// La camera sta in `(cam_x, cam_y)` pixel di mappa, guarda nella direzione
    /// `(cos, sin)`, è alta `height` pixel sul piano e ha focale `focal` pixel.
    /// `row` è la distanza in righe sotto l'orizzonte (>= 1), `screen_w` la
    /// larghezza dello schermo. Seno e coseno li calcola il chiamante: `core`
    /// non ha trigonometria e la PPU non vuole dipendenze.
    #[inline]
    pub fn floor(cam_x: f32, cam_y: f32, cos: f32, sin: f32, height: f32, focal: f32, screen_w: usize, row: i32) -> Self {
        let r = if row < 1 { 1.0 } else { row as f32 };
        let scale = height / r; // pixel di mappa per pixel di schermo, su questa riga
        let dist = scale * focal; // distanza della riga lungo lo sguardo
        // Con y verso il basso, la destra di chi guarda (cos, sin) è (-sin, cos).
        let du = -sin * scale;
        let dv = cos * scale;
        let half = screen_w as f32 * 0.5;
        let u0 = cam_x + cos * dist - half * du;
        let v0 = cam_y + sin * dist - half * dv;
        Self { u0: to_fixed(u0), v0: to_fixed(v0), du: to_fixed(du), dv: to_fixed(dv) }
    }
}

/// Da `f32` a 16.16 con wrap: vicino all'orizzonte le coordinate superano i 16 bit interi e devono
/// fare il giro, non saturare. Parte intera e frazione si convertono a 32 bit, perché passare da
/// `i64` sul P4 chiama una routine software (costava 2,4 ms a frame). Il risultato è lo stesso.
#[inline]
fn to_fixed(v: f32) -> i32 {
    let whole = v as i32;
    (whole << FP_SHIFT).wrapping_add(((v - whole as f32) * FP_ONE as f32) as i32)
}

/// Trasformazione affine per riga di un layer: `lines[i]` vale per la riga
/// `y0 + i` dello schermo; fuori da quell'intervallo il layer non disegna
/// (così un pavimento parte dall'orizzonte e non copre il cielo).
#[derive(Clone, Copy)]
pub struct Affine<'a> {
    pub lines: &'a [AffineLine],
    pub y0: i32,
    /// `true`: la mappa si ripete all'infinito. `false`: fuori dalla mappa è trasparente.
    pub wrap: bool,
}

/// Un layer di tile: tilemap `w×h` tile, scroll con wrap. Con `affine`
/// impostato diventa un layer Mode 7 e lo scroll è ignorato.
#[derive(Clone, Copy)]
pub struct Layer<'a> {
    pub tiles: Tileset<'a>,
    pub map: &'a [MapEntry],
    pub map_w: usize,
    pub map_h: usize,
    pub scroll_x: i32,
    pub scroll_y: i32,
    pub enabled: bool,
    /// Righe dello schermo in cui il layer disegna, `rows.0 <= y < rows.1`: tutte, se non detto
    /// altrimenti. Evita di comporre ciò che un altro layer coprirà (il cielo sotto il pavimento).
    pub rows: (i32, i32),
    pub affine: Option<Affine<'a>>,
}

impl<'a> Layer<'a> {
    pub const fn new(tiles: Tileset<'a>, map: &'a [MapEntry], map_w: usize, map_h: usize) -> Self {
        Self { tiles, map, map_w, map_h, scroll_x: 0, scroll_y: 0, enabled: true, rows: (i32::MIN, i32::MAX), affine: None }
    }
}

/// Uno sprite: posizione, tile di partenza, dimensione in tile (1 o 2), flag.
#[derive(Clone, Copy, Default, Debug)]
pub struct Sprite {
    pub x: i16,
    pub y: i16,
    pub tile: u16,
    /// 0 = 8×8, 1 = 16×16 (quattro tile consecutivi: TL, TR, BL, BR).
    pub size: u8,
    pub flags: u8,
}

impl Sprite {
    pub const FLIP_X: u8 = 1 << 0;
    pub const FLIP_Y: u8 = 1 << 1;
    /// Sopra i layer con priorità.
    pub const PRIO: u8 = 1 << 2;
    pub const VISIBLE: u8 = 1 << 7;

    #[inline]
    pub const fn px(&self) -> i32 {
        if self.size == 0 { 8 } else { 16 }
    }
    #[inline]
    pub const fn visible(&self) -> bool {
        self.flags & Self::VISIBLE != 0
    }
}

/// Stato completo che la PPU legge per comporre un frame.
pub struct Scene<'a> {
    pub palette: &'a [Rgb565; 256],
    pub backdrop: Rgb565,
    pub layers: [Option<Layer<'a>>; MAX_LAYERS],
    pub sprites: &'a [Sprite],
    pub sprite_tiles: Tileset<'a>,
}

/// Contatori di un frame: quello che l'overlay di debug mostra.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct FrameStats {
    pub lines: u32,
    pub sprites_drawn: u32,
    pub sprites_dropped: u32,
}

impl core::ops::AddAssign for FrameStats {
    fn add_assign(&mut self, o: Self) {
        self.lines += o.lines;
        self.sprites_drawn += o.sprites_drawn;
        self.sprites_dropped += o.sprites_dropped;
    }
}

/// Compone l'intero frame in `fb` (`w×h`, RGB565, stride = w).
pub fn render(scene: &Scene, fb: &mut [u16], w: usize, h: usize) -> FrameStats {
    debug_assert!(fb.len() >= w * h);
    render_band(scene, &mut fb[..w * h], w, 0)
}

/// Compone le righe consecutive contenute in `rows`, la prima delle quali è la riga `y0` dello
/// schermo. Non tocca altro stato: due core possono comporre insieme fasce diverse.
pub fn render_band(scene: &Scene, rows: &mut [u16], w: usize, y0: usize) -> FrameStats {
    let mut stats = FrameStats::default();
    // Gli sprite che toccano la fascia si scelgono una volta, non a ogni riga.
    let (top, bottom) = (y0 as i32, (y0 + rows.len() / w) as i32);
    let mut active = [0u16; MAX_SPRITES];
    let mut n = 0;
    for (i, s) in scene.sprites.iter().take(MAX_SPRITES).enumerate() {
        let y = s.y as i32;
        if s.visible() && y < bottom && y + s.px() > top {
            active[n] = i as u16;
            n += 1;
        }
    }
    for (i, row) in rows.chunks_exact_mut(w).enumerate() {
        render_line(scene, row, y0 as i32 + i as i32, &active[..n], &mut stats);
        stats.lines += 1;
    }
    stats
}

/// Compone una sola scanline. Ordine: backdrop, layer prio 0 (dal fondo),
/// sprite normali, layer prio 1, sprite prio.
///
/// `active` elenca, in ordine OAM, gli sprite visibili che possono toccare questa riga.
fn render_line(scene: &Scene, row: &mut [u16], y: i32, active: &[u16], stats: &mut FrameStats) {
    fill(row, scene.backdrop);

    // I tile con priorità sono rari: alla prima passata ogni layer dice se su questa riga ne ha,
    // e la seconda visita solo quelli.
    let mut with_prio = 0u32;
    for (li, layer) in scene.layers.iter().enumerate().rev() {
        if let Some(layer) = layer.as_ref().filter(|l| l.enabled && l.rows.0 <= y && y < l.rows.1) {
            with_prio |= (draw_layer(layer, scene.palette, row, y, false) as u32) << li;
        }
    }
    draw_sprites_line(scene, active, row, y, false, stats);
    if with_prio != 0 {
        for (li, layer) in scene.layers.iter().enumerate().rev() {
            if let (Some(layer), true) = (layer, with_prio >> li & 1 == 1) {
                draw_layer(layer, scene.palette, row, y, true);
            }
        }
    }
    draw_sprites_line(scene, active, row, y, true, stats);
}

/// Disegna i tile con la priorità richiesta. Restituisce `true` se ne ha saltati per priorità alta.
#[inline]
fn draw_layer(layer: &Layer, pal: &[Rgb565; 256], row: &mut [u16], y: i32, want_prio: bool) -> bool {
    if layer.map_w == 0 || layer.map_h == 0 {
        return false;
    }
    match &layer.affine {
        Some(aff) => draw_affine_line(layer, aff, pal, row, y, want_prio),
        None => draw_layer_line(layer, pal, row, y, want_prio),
    }
}

/// Otto indici di palette in due parole da 32 bit, il primo pixel nel byte basso di `.0`.
/// Le scorciatoie di [`blit8`] si decidono con un paio di operazioni su queste due parole.
type Row8 = (u32, u32);

/// I pixel di un tileset, letti a parole da 32 bit quando la memoria è allineata: sul P4 comporre
/// otto byte uno alla volta costa più che disegnare il tile.
#[derive(Clone, Copy)]
struct Rows<'a> {
    words: &'a [u32],
    bytes: &'a [u8],
    count: usize,
}

impl<'a> Rows<'a> {
    #[inline]
    fn new(tiles: &Tileset<'a>) -> Self {
        // SAFETY: qualsiasi gruppo di quattro byte è un u32 valido.
        let (before, words, _) = unsafe { tiles.pixels.align_to::<u32>() };
        let words = if before.is_empty() { words } else { &[] };
        Self { words, bytes: tiles.pixels, count: tiles.count() }
    }

    /// Riga `row` del tile `tile`, specchiata se `flip_x`.
    #[inline(always)]
    fn get(&self, mut tile: usize, row: usize, flip_x: bool) -> Row8 {
        if tile >= self.count {
            // Fuori dal tileset si riparte da capo. Il resto costa caro: si calcola solo se serve.
            tile %= self.count.max(1);
        }
        let at = tile * TILE + row;
        let (lo, hi) = match self.words.get(at * 2..at * 2 + 2) {
            Some(w) => (u32::from_le(w[0]), u32::from_le(w[1])),
            None => {
                let b: &[u8; TILE] = self.bytes[at * TILE..at * TILE + TILE].first_chunk().unwrap();
                (u32::from_le_bytes([b[0], b[1], b[2], b[3]]), u32::from_le_bytes([b[4], b[5], b[6], b[7]]))
            }
        };
        if flip_x { (hi.swap_bytes(), lo.swap_bytes()) } else { (lo, hi) }
    }
}

/// Riempie una riga a parole da 32 bit, due pixel per scrittura.
#[inline]
fn fill(row: &mut [u16], color: Rgb565) {
    // SAFETY: due u16 qualsiasi formano un u32 valido, e viceversa.
    let (before, words, after) = unsafe { row.align_to_mut::<u32>() };
    before.fill(color);
    after.fill(color);
    let pair = (color as u32) << 16 | color as u32;
    let (groups, rest) = words.as_chunks_mut::<8>();
    for g in groups {
        *g = [pair; 8];
    }
    rest.fill(pair);
}

/// `true` se almeno uno dei quattro byte è zero, cioè se c'è un pixel trasparente.
#[inline(always)]
const fn has_zero_byte(v: u32) -> bool {
    v.wrapping_sub(0x0101_0101) & !v & 0x8080_8080 != 0
}

/// Otto pixel di un tile intero. Tre casi frequenti evitano il lavoro pixel per pixel:
/// riga trasparente, riga di un colore solo, riga senza trasparenze.
#[inline(always)]
fn blit8(dst: &mut [u16; TILE], (lo, hi): Row8, pal: &[Rgb565; 256]) {
    if lo | hi == 0 {
        return;
    }
    if lo == hi && lo == lo.rotate_left(8) {
        *dst = [pal[(lo & 0xFF) as usize]; TILE];
        return;
    }
    let (d_lo, d_hi) = dst.split_at_mut(4);
    for (d, v) in [(d_lo, lo), (d_hi, hi)] {
        let d: &mut [u16; 4] = d.try_into().unwrap();
        let idx = [v & 0xFF, v >> 8 & 0xFF, v >> 16 & 0xFF, v >> 24];
        if !has_zero_byte(v) {
            *d = idx.map(|i| pal[i as usize]);
        } else {
            for (d, i) in d.iter_mut().zip(idx) {
                if i != 0 {
                    *d = pal[i as usize];
                }
            }
        }
    }
}

/// Come [`blit8`] per una parte di riga: `dst` riceve i pixel da `skip` in poi.
fn blit_part(dst: &mut [u16], (lo, hi): Row8, skip: usize, pal: &[Rgb565; 256]) {
    let mut v = (hi as u64) << 32 | lo as u64;
    v >>= 8 * skip;
    for d in dst {
        let i = (v & 0xFF) as usize;
        if i != 0 {
            *d = pal[i];
        }
        v >>= 8;
    }
}

#[inline]
fn draw_layer_line(layer: &Layer, pal: &[Rgb565; 256], row: &mut [u16], y: i32, want_prio: bool) -> bool {
    let sy = (y + layer.scroll_y).rem_euclid((layer.map_h * TILE) as i32) as usize;
    let sx = layer.scroll_x.rem_euclid((layer.map_w * TILE) as i32) as usize;
    let map_row = &layer.map[sy / TILE * layer.map_w..][..layer.map_w];
    let in_y = sy % TILE;
    let tiles = Rows::new(&layer.tiles);
    let mut skipped_prio = false;

    // Un pezzo di tile a sinistra, i tile interi, un pezzo a destra.
    let skip = sx % TILE;
    let head = if skip == 0 { 0 } else { (TILE - skip).min(row.len()) };
    let (left, rest) = row.split_at_mut(head);
    let mut tx = sx / TILE;
    if head > 0 {
        skipped_prio |= part(left, &tiles, map_row[tx], in_y, skip, pal, want_prio);
        tx = (tx + 1) % map_row.len();
    }
    let (mut whole, right) = rest.as_chunks_mut::<TILE>();
    // La mappa si percorre a tratti contigui: il ritorno a capo si decide una volta per tratto.
    while !whole.is_empty() {
        let n = whole.len().min(map_row.len() - tx);
        let (now, later) = whole.split_at_mut(n);
        for (dst, &entry) in now.iter_mut().zip(&map_row[tx..tx + n]) {
            if entry.prio() != want_prio {
                skipped_prio |= entry.prio();
                continue;
            }
            let r = if entry.flip_y() { TILE - 1 - in_y } else { in_y };
            blit8(dst, tiles.get(entry.tile(), r, entry.flip_x()), pal);
        }
        whole = later;
        tx += n;
        if tx == map_row.len() {
            tx = 0;
        }
    }
    if !right.is_empty() {
        skipped_prio |= part(right, &tiles, map_row[tx], in_y, 0, pal, want_prio);
    }
    skipped_prio
}

/// Un tile tagliato dal bordo: `dst` riceve i pixel da `skip` in poi. `true` se saltato per priorità.
fn part(
    dst: &mut [u16],
    tiles: &Rows,
    entry: MapEntry,
    in_y: usize,
    skip: usize,
    pal: &[Rgb565; 256],
    want_prio: bool,
) -> bool {
    if entry.prio() != want_prio {
        return entry.prio();
    }
    let r = if entry.flip_y() { TILE - 1 - in_y } else { in_y };
    blit_part(dst, tiles.get(entry.tile(), r, entry.flip_x()), skip, pal);
    false
}

/// Una scanline di un layer affine: un texel per pixel, campionamento al più
/// vicino (nessun filtro, come vuole la PPU).
#[inline]
fn draw_affine_line(
    layer: &Layer,
    aff: &Affine,
    pal: &[Rgb565; 256],
    row: &mut [u16],
    y: i32,
    want_prio: bool,
) -> bool {
    let i = y.wrapping_sub(aff.y0);
    if i < 0 || i as usize >= aff.lines.len() {
        return false;
    }
    let line = aff.lines[i as usize];
    let map = &layer.map[..layer.map_w * layer.map_h];
    let (map_px_w, map_px_h) = ((layer.map_w * TILE) as i32, (layer.map_h * TILE) as i32);
    let pow2 = layer.map_w.is_power_of_two() && layer.map_h.is_power_of_two();
    let (mut u, mut v) = (line.u0, line.v0);
    let mut skipped_prio = false;

    if aff.wrap && pow2 {
        // Lati potenza di due: il wrap è una maschera invece di una divisione per pixel.
        let (mask_x, mask_y) = (layer.map_w - 1, layer.map_h - 1);
        let pixels = layer.tiles.pixels;
        let wrap_at = (layer.tiles.count() * TILE_BYTES).max(1);
        const TILE_SHIFT: u32 = FP_SHIFT + TILE.trailing_zeros();
        const IN_TILE: u32 = (1 << TILE_SHIFT) - 1;
        // Verso l'orizzonte si cambia tile ogni paio di pixel: il calcolo dei tratti costerebbe più
        // dei pixel, quindi si passa dalla mappa a ogni pixel, quattro alla volta.
        if !want_prio && line.du.unsigned_abs().max(line.dv.unsigned_abs()) > FP_ONE as u32 * 5 / 4 {
            let shift = layer.map_w.trailing_zeros();
            let mut step = || {
                let at = (u, v);
                u = u.wrapping_add(line.du);
                v = v.wrapping_add(line.dv);
                at
            };
            let cell = |(u, v): (i32, i32)| map[((v >> TILE_SHIFT) as usize & mask_y) << shift | ((u >> TILE_SHIFT) as usize & mask_x)];
            let inside = |(u, v): (i32, i32)| {
                (v >> (FP_SHIFT - TILE.trailing_zeros())) as usize & (TILE_BYTES - TILE) | (u >> FP_SHIFT) as usize & (TILE - 1)
            };
            let mut one = |d: &mut u16, e: MapEntry, (u, v): (i32, i32)| {
                let (px, py) = ((u >> FP_SHIFT) as usize & (TILE - 1), (v >> FP_SHIFT) as usize & (TILE - 1));
                skipped_prio |= plot_texel(d, layer, e, px, py, pal, false);
            };
            let (groups, rest) = row.as_chunks_mut::<4>();
            for d in groups {
                let p = [step(), step(), step(), step()];
                let e = p.map(cell);
                // Voci senza flag e dentro il tileset: basta un confronto per tutte e quattro.
                if (e[0].0 | e[1].0 | e[2].0 | e[3].0) > 0x0FFF {
                    for k in 0..4 {
                        one(&mut d[k], e[k], p[k]);
                    }
                    continue;
                }
                let at = [0, 1, 2, 3].map(|k| (e[k].0 as usize) << 6 | inside(p[k]));
                if at.iter().any(|&a| a >= pixels.len()) {
                    for k in 0..4 {
                        one(&mut d[k], e[k], p[k]);
                    }
                    continue;
                }
                let c = at.map(|a| pixels[a] as usize);
                for (d, c) in d.iter_mut().zip(c) {
                    if c != 0 {
                        *d = pal[c];
                    }
                }
            }
            for d in rest {
                let p = step();
                one(d, cell(p), p);
            }
            return skipped_prio;
        }
        // Reciproci dei passi in 0.32, arrotondati per difetto: una divisione per riga, non per tile.
        let inverse = |d: i32| u32::try_from((1u64 << 32) / d.unsigned_abs().max(1) as u64).unwrap_or(u32::MAX);
        let (inv_u, inv_v) = (inverse(line.du), inverse(line.dv));
        // Passi ancora possibili prima di uscire dal tile. Può dirne qualcuno in meno, mai in più:
        // in quel caso si rientra semplicemente nello stesso tile.
        let steps = |c: i32, d: i32, inv: u32| {
            let c = c as u32 & IN_TILE;
            let dist = if d < 0 { c } else { IN_TILE - c };
            ((dist as u64 * inv as u64) >> 32) as usize
        };
        let mut rest = row;
        while !rest.is_empty() {
            let n = steps(u, line.du, inv_u).min(steps(v, line.dv, inv_v)) + 1;
            let len = n.min(rest.len());
            let (run, later) = core::mem::take(&mut rest).split_at_mut(len);
            rest = later;
            let (tx, ty) = ((u >> TILE_SHIFT) as usize & mask_x, (v >> TILE_SHIFT) as usize & mask_y);
            let entry = map[ty * layer.map_w + tx];
            if entry.prio() == want_prio {
                let mut at = entry.tile() * TILE_BYTES;
                if at >= wrap_at {
                    at %= wrap_at;
                }
                let tile: &[u8; TILE_BYTES] = pixels[at..at + TILE_BYTES].first_chunk().unwrap();
                // Solo la parte interna al tile, portata in cima alla parola. Specchiare 7-x è
                // negare i bit, e il passo cambia segno.
                let local = |c: i32, d: i32, flip: bool| {
                    let (c, d) = ((c as u32) << (32 - TILE_SHIFT), (d as u32) << (32 - TILE_SHIFT));
                    if flip { (!c, d.wrapping_neg()) } else { (c, d) }
                };
                let (cu, du) = local(u, line.du, entry.flip_x());
                let (cv, dv) = local(v, line.dv, entry.flip_y());
                draw_run(run, tile, pal, (cu, cv), (du, dv));
            } else {
                skipped_prio |= entry.prio();
            }
            u = u.wrapping_add(line.du.wrapping_mul(run.len() as i32));
            v = v.wrapping_add(line.dv.wrapping_mul(run.len() as i32));
        }
        return skipped_prio;
    }
    for d in row {
        let (mut px, mut py) = (u >> FP_SHIFT, v >> FP_SHIFT);
        u = u.wrapping_add(line.du);
        v = v.wrapping_add(line.dv);
        if aff.wrap {
            px = px.rem_euclid(map_px_w);
            py = py.rem_euclid(map_px_h);
        } else if px < 0 || px >= map_px_w || py < 0 || py >= map_px_h {
            continue;
        }
        let (px, py) = (px as usize, py as usize);
        let entry = map[py / TILE * layer.map_w + px / TILE];
        skipped_prio |= plot_texel(d, layer, entry, px, py, pal, want_prio);
    }
    skipped_prio
}

/// Pixel consecutivi di una riga affine che cadono tutti nello stesso tile. Le coordinate hanno i
/// tre bit interi in cima alla parola. A gruppi di quattro: le letture in fila non si aspettano.
#[inline(always)]
fn draw_run(
    run: &mut [u16],
    tile: &[u8; TILE_BYTES],
    pal: &[Rgb565; 256],
    (mut u, mut v): (u32, u32),
    (du, dv): (u32, u32),
) {
    const TOP: u32 = 32 - TILE.trailing_zeros();
    let mut texel = || {
        let at = (v >> (TOP - TILE.trailing_zeros()) & (TILE_BYTES - TILE) as u32) | u >> TOP;
        u = u.wrapping_add(du);
        v = v.wrapping_add(dv);
        tile[at as usize] as usize
    };
    let (groups, rest) = run.as_chunks_mut::<4>();
    for d in groups {
        let c = [texel(), texel(), texel(), texel()];
        if c[0] != 0 && c[1] != 0 && c[2] != 0 && c[3] != 0 {
            *d = c.map(|c| pal[c]);
        } else {
            for (d, c) in d.iter_mut().zip(c) {
                if c != 0 {
                    *d = pal[c];
                }
            }
        }
    }
    for d in rest {
        let c = texel();
        if c != 0 {
            *d = pal[c];
        }
    }
}

/// Scrive in `d` il texel `(px, py)` della mappa. `true` se l'ha saltato per priorità alta.
#[inline(always)]
fn plot_texel(
    d: &mut u16,
    layer: &Layer,
    entry: MapEntry,
    px: usize,
    py: usize,
    pal: &[Rgb565; 256],
    want_prio: bool,
) -> bool {
    let (mut tile, mut in_x, mut in_y) = (entry.0 as usize, px % TILE, py % TILE);
    // Voce senza alcun flag (il caso normale): un solo confronto.
    if tile > 0x0FFF || want_prio {
        if entry.prio() != want_prio {
            return entry.prio();
        }
        tile = entry.tile();
        if entry.flip_x() {
            in_x = TILE - 1 - in_x;
        }
        if entry.flip_y() {
            in_y = TILE - 1 - in_y;
        }
    }
    let mut at = tile * TILE_BYTES + in_y * TILE + in_x;
    let pixels = layer.tiles.pixels;
    if at >= pixels.len() {
        at %= (layer.tiles.count() * TILE_BYTES).max(1);
    }
    let idx = pixels[at];
    if idx != 0 {
        *d = pal[idx as usize];
    }
    false
}

#[inline]
fn draw_sprites_line(scene: &Scene, active: &[u16], row: &mut [u16], y: i32, want_prio: bool, stats: &mut FrameStats) {
    let tiles = Rows::new(&scene.sprite_tiles);
    let mut on_line = 0usize;
    // Ordine OAM: lo sprite 0 è davanti a tutti, quindi si disegna per ultimo.
    for &i in active.iter().rev() {
        let s = &scene.sprites[i as usize];
        let size = s.px();
        let sy = y - s.y as i32;
        if sy < 0 || sy >= size || (s.flags & Sprite::PRIO != 0) != want_prio {
            continue;
        }
        if on_line >= SPRITES_PER_LINE {
            stats.sprites_dropped += 1;
            continue;
        }
        on_line += 1;
        // Conta una volta per sprite visibile, alla sua prima riga.
        stats.sprites_drawn += (sy == 0) as u32;

        let ly = if s.flags & Sprite::FLIP_Y != 0 { size - 1 - sy } else { sy } as usize;
        let flip_x = s.flags & Sprite::FLIP_X != 0;
        let across = size as usize / TILE;
        for tcol in 0..across {
            let tile = s.tile as usize + ly / TILE * across + tcol;
            let r = tiles.get(tile, ly % TILE, flip_x);
            let col = if flip_x { across - 1 - tcol } else { tcol };
            let x = s.x as i32 + (col * TILE) as i32;
            if x <= -(TILE as i32) || x >= row.len() as i32 {
                continue;
            }
            if x < 0 {
                let skip = -x as usize;
                let n = (TILE - skip).min(row.len());
                blit_part(&mut row[..n], r, skip, scene.palette);
            } else {
                let dst = &mut row[x as usize..];
                match dst.first_chunk_mut::<TILE>() {
                    Some(dst) => blit8(dst, r, scene.palette),
                    None => blit_part(dst, r, 0, scene.palette),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_tile(idx: u8) -> [u8; 64] {
        [idx; 64]
    }

    #[test]
    fn backdrop_only() {
        let pal = [0u16; 256];
        let scene = Scene { palette: &pal, backdrop: rgb(255, 0, 0), layers: [None; 8], sprites: &[], sprite_tiles: Tileset::new(&[]) };
        let mut fb = [0u16; 16 * 2];
        let st = render(&scene, &mut fb, 16, 2);
        assert!(fb.iter().all(|&p| p == rgb(255, 0, 0)));
        assert_eq!(st.lines, 2);
    }

    #[test]
    fn layer_scroll_wraps_and_transparent_index_zero() {
        let mut pal = [0u16; 256];
        pal[1] = rgb(0, 255, 0);
        let mut tiles = [0u8; 128];
        tiles[64..].copy_from_slice(&solid_tile(1)); // tile 1 = verde pieno, tile 0 = trasparente
        let map = [MapEntry::new(0), MapEntry::new(1)]; // 2×1 tile = 16 px
        let mut layer = Layer::new(Tileset::new(&tiles), &map, 2, 1);
        layer.scroll_x = 4;
        let mut layers = [None; 8];
        layers[0] = Some(layer);
        let scene = Scene { palette: &pal, backdrop: 0x1234, layers, sprites: &[], sprite_tiles: Tileset::new(&[]) };
        let mut fb = [0u16; 16];
        render(&scene, &mut fb, 16, 1);
        // Con scroll 4: px 0..4 = tile0 (trasp.), 4..12 = tile1 (verde), 12..16 = tile0 (wrap)
        assert!(fb[0..4].iter().all(|&p| p == 0x1234));
        assert!(fb[4..12].iter().all(|&p| p == rgb(0, 255, 0)));
        assert!(fb[12..16].iter().all(|&p| p == 0x1234));
    }

    #[test]
    fn sprite_draws_and_flips() {
        let mut pal = [0u16; 256];
        pal[2] = rgb(0, 0, 255);
        let mut tile = [0u8; 64];
        tile[0] = 2; // solo il pixel in alto a sinistra
        let sprites = [Sprite { x: 3, y: 0, tile: 0, size: 0, flags: Sprite::VISIBLE | Sprite::FLIP_X }];
        let scene = Scene { palette: &pal, backdrop: 0, layers: [None; 8], sprites: &sprites, sprite_tiles: Tileset::new(&tile) };
        let mut fb = [0u16; 16];
        let st = render(&scene, &mut fb, 16, 1);
        // flip X: il pixel finisce a x = 3 + 7
        assert_eq!(fb[10], rgb(0, 0, 255));
        assert_eq!(fb.iter().filter(|&&p| p != 0).count(), 1);
        assert_eq!(st.sprites_drawn, 1);
    }

    /// Mappa 4×4 tile (32×32 px) in cui ogni tile è pieno del proprio indice + 1.
    fn numbered_map() -> ([u8; 17 * 64], [MapEntry; 16], [u16; 256]) {
        let mut tiles = [0u8; 17 * 64];
        let mut map = [MapEntry::new(0); 16];
        let mut pal = [0u16; 256];
        for t in 1..17 {
            tiles[t * 64..(t + 1) * 64].fill(t as u8);
            map[t - 1] = MapEntry::new(t as u16);
            pal[t] = 0x100 + t as u16;
        }
        (tiles, map, pal)
    }

    fn render_one(layer: Layer, pal: &[u16; 256], w: usize, h: usize) -> [u16; 32 * 32] {
        let mut layers = [None; 8];
        layers[0] = Some(layer);
        let scene = Scene { palette: pal, backdrop: 0xBEEF, layers, sprites: &[], sprite_tiles: Tileset::new(&[]) };
        let mut fb = [0u16; 32 * 32];
        render(&scene, &mut fb[..w * h], w, h);
        fb
    }

    #[test]
    fn affine_identity_matches_plain_layer() {
        let (tiles, map, pal) = numbered_map();
        let plain = Layer::new(Tileset::new(&tiles), &map, 4, 4);
        let mut lines = [AffineLine::default(); 32];
        for (y, l) in lines.iter_mut().enumerate() {
            *l = AffineLine::identity(y as i32);
        }
        let mut affine = plain;
        affine.affine = Some(Affine { lines: &lines, y0: 0, wrap: true });
        assert_eq!(render_one(plain, &pal, 32, 32), render_one(affine, &pal, 32, 32));
    }

    #[test]
    fn affine_zoom_and_rotation() {
        let (tiles, map, pal) = numbered_map();
        let base = Layer::new(Tileset::new(&tiles), &map, 4, 4);

        // Zoom 2×: mezzo texel per pixel, quindi il primo tile copre 16 pixel.
        let zoom = [AffineLine::from_matrix(FP_ONE / 2, 0, 0, FP_ONE / 2, 0, 0, 0)];
        let mut l = base;
        l.affine = Some(Affine { lines: &zoom, y0: 0, wrap: true });
        let fb = render_one(l, &pal, 32, 1);
        assert!(fb[0..16].iter().all(|&p| p == pal[1]));
        assert!(fb[16..32].iter().all(|&p| p == pal[2]));

        // Rotazione di 90°: lungo la riga dello schermo si scende nella mappa (tile 1, 5, 9, 13).
        let rot = [AffineLine::from_matrix(0, -FP_ONE, FP_ONE, 0, 0, 0, 0)];
        let mut l = base;
        l.affine = Some(Affine { lines: &rot, y0: 0, wrap: true });
        let fb = render_one(l, &pal, 32, 1);
        for (col, tile) in [1usize, 5, 9, 13].into_iter().enumerate() {
            assert!(fb[col * 8..col * 8 + 8].iter().all(|&p| p == pal[tile]));
        }
    }

    #[test]
    fn affine_clips_outside_map_and_outside_lines() {
        let (tiles, map, pal) = numbered_map();
        let mut l = Layer::new(Tileset::new(&tiles), &map, 4, 4);
        // Una sola riga affine, valida per y = 1, spostata di 8 px a sinistra della mappa.
        let lines = [AffineLine { u0: -8 * FP_ONE, v0: 0, du: FP_ONE, dv: 0 }];
        l.affine = Some(Affine { lines: &lines, y0: 1, wrap: false });
        let fb = render_one(l, &pal, 32, 3);
        // Righe 0 e 2: fuori dall'intervallo delle righe affini, resta il backdrop.
        assert!(fb[0..32].iter().all(|&p| p == 0xBEEF));
        assert!(fb[64..96].iter().all(|&p| p == 0xBEEF));
        // Riga 1: 8 px fuori mappa (backdrop), poi i tile 1, 2, 3.
        assert!(fb[32..40].iter().all(|&p| p == 0xBEEF));
        assert!(fb[40..48].iter().all(|&p| p == pal[1]));
        assert!(fb[56..64].iter().all(|&p| p == pal[3]));
    }

    #[test]
    fn floor_line_looks_ahead_of_the_camera() {
        // Camera in (100, 100) che guarda verso +x, alta 32 px, focale 64: alla
        // riga 8 sotto l'orizzonte la distanza è 32·64/8 = 256 px e ogni pixel
        // di schermo copre 4 px di mappa, verso +y (la destra di chi guarda).
        let l = AffineLine::floor(100.0, 100.0, 1.0, 0.0, 32.0, 64.0, 64, 8);
        assert_eq!(l.du, 0);
        assert_eq!(l.dv, 4 * FP_ONE);
        assert_eq!(l.u0, 356 * FP_ONE);
        assert_eq!(l.v0, (100 - 32 * 4) * FP_ONE);
    }

    #[test]
    fn per_line_sprite_limit_drops() {
        let pal = [0u16; 256];
        let tile = [1u8; 64];
        let sprites = [Sprite { x: 0, y: 0, tile: 0, size: 0, flags: Sprite::VISIBLE }; SPRITES_PER_LINE + 5];
        let scene = Scene { palette: &pal, backdrop: 0, layers: [None; 8], sprites: &sprites, sprite_tiles: Tileset::new(&tile) };
        let mut fb = [0u16; 8];
        let st = render(&scene, &mut fb, 8, 1);
        assert_eq!(st.sprites_dropped, 5);
    }

    /// Generatore pseudo-casuale per i test: scene diverse ma sempre le stesse.
    struct Rng(u32);
    impl Rng {
        fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0
        }
        fn below(&mut self, n: u32) -> u32 {
            self.next() % n
        }
        fn range(&mut self, lo: i32, hi: i32) -> i32 {
            lo + self.below((hi - lo) as u32) as i32
        }
    }

    #[test]
    fn to_fixed_matches_64_bit_conversion() {
        let mut g = Rng(99);
        for _ in 0..200_000 {
            let v = g.range(-2_000_000, 2_000_000) as f32 / (1 << g.below(20)) as f32;
            assert_eq!(to_fixed(v), (v * FP_ONE as f32) as i64 as i32, "{v}");
        }
    }

    /// 400 scene casuali (scroll, flip, priorità, affine, sprite fuori schermo e oltre il limite
    /// per riga, tile oltre il tileset): la versione veloce deve dare gli stessi pixel e gli stessi
    /// contatori di quella di riferimento.
    #[test]
    fn fast_path_matches_reference() {
        let mut g = Rng(0x1234_5678);
        let mut pal = [0u16; 256];
        for p in pal.iter_mut() {
            *p = g.next() as u16;
        }
        for case in 0..400 {
            // Metà dei casi parte da un indirizzo dispari: si provano entrambe le letture dei tile.
            #[repr(align(4))]
            struct Aligned([u8; 12 * TILE_BYTES + 1]);
            let mut store = Aligned([0; 12 * TILE_BYTES + 1]);
            let shift = case % 2;
            let tiles = &mut store.0[shift..shift + 12 * TILE_BYTES];
            for tile in tiles.chunks_exact_mut(TILE_BYTES) {
                let kind = g.below(5);
                let solid = g.next() as u8;
                for p in tile.iter_mut() {
                    *p = match kind {
                        0 => 0,
                        1 => solid,
                        2 => g.next() as u8 | 1,
                        _ => if g.below(2) == 0 { 0 } else { g.next() as u8 },
                    };
                }
            }
            let (map_w, map_h) = if g.below(2) == 0 { (8, 4) } else { (7, 5) };
            let mut map = [MapEntry::default(); 35];
            for e in map.iter_mut() {
                let flags = if g.below(3) == 0 { g.next() as u16 & 0xF000 } else { 0 };
                *e = MapEntry::with_flags(g.below(16) as u16, flags);
            }
            let w = g.range(1, 120) as usize;
            let h = g.range(1, 40) as usize;
            // Passi da un quarto di pixel (zoom) a trenta pixel (orizzonte).
            let step = [1, 4, 12, 120][g.below(4) as usize];
            let mut lines = [AffineLine::default(); 40];
            for l in lines.iter_mut() {
                *l = AffineLine {
                    u0: g.next() as i32,
                    v0: g.next() as i32,
                    du: g.range(-FP_ONE, FP_ONE) * step / 4,
                    dv: g.range(-FP_ONE, FP_ONE) * step / 4,
                };
            }
            let mut layers = [None; MAX_LAYERS];
            for slot in layers.iter_mut().take(g.below(5) as usize) {
                let mut l = Layer::new(Tileset::new(tiles), &map, map_w, map_h);
                l.scroll_x = g.range(-300, 300);
                l.scroll_y = g.range(-300, 300);
                l.enabled = g.below(8) != 0;
                if g.below(4) == 0 {
                    l.rows = (g.range(-5, 20), g.range(0, 45));
                }
                if g.below(3) == 0 {
                    let n = g.range(1, 41) as usize;
                    l.affine = Some(Affine { lines: &lines[..n], y0: g.range(-5, 20), wrap: g.below(3) != 0 });
                }
                *slot = Some(l);
            }
            let mut sprites = [Sprite::default(); 150];
            for s in sprites.iter_mut() {
                *s = Sprite {
                    x: g.range(-20, 130) as i16,
                    y: g.range(-20, 45) as i16,
                    tile: g.below(14) as u16,
                    size: g.below(2) as u8,
                    flags: g.next() as u8,
                };
            }
            let scene = Scene {
                palette: &pal,
                backdrop: g.next() as u16,
                layers,
                sprites: &sprites[..g.below(151) as usize],
                sprite_tiles: Tileset::new(tiles),
            };
            let (mut a, mut b) = ([0u16; 120 * 40], [0u16; 120 * 40]);
            let sa = reference::render(&scene, &mut a[..w * h], w, h);
            let sb = render(&scene, &mut b[..w * h], w, h);
            assert_eq!(sa, sb, "contatori diversi nel caso {case}");
            assert!(a == b, "pixel diversi nel caso {case} ({w}x{h})");
        }
    }
}

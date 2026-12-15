//! La PPU scritta nel modo più diretto, un pixel alla volta: è lenta e serve solo ai test, che
//! confrontano con questa ogni frame della versione veloce.

use crate::*;

pub fn render(scene: &Scene, fb: &mut [u16], w: usize, h: usize) -> FrameStats {
    let mut stats = FrameStats { lines: h as u32, ..Default::default() };
    for y in 0..h {
        render_line(scene, &mut fb[y * w..(y + 1) * w], y as i32, &mut stats);
    }
    stats
}

/// Compone una sola scanline. Ordine: backdrop, layer prio 0 (dal fondo),
/// sprite normali, layer prio 1, sprite prio.
fn render_line(scene: &Scene, row: &mut [u16], y: i32, stats: &mut FrameStats) {
    let w = row.len();
    row.fill(scene.backdrop);

    // Passo 1: tile a priorità bassa, dal layer più in fondo (indice alto) a quello davanti.
    for pass in 0..2u8 {
        let want_prio = pass == 1;
        for li in (0..MAX_LAYERS).rev() {
            if let Some(layer) = &scene.layers[li] {
                if layer.enabled && (layer.rows.0..layer.rows.1).contains(&y) {
                    match &layer.affine {
                        Some(aff) => draw_affine_line(layer, aff, scene.palette, row, y, want_prio),
                        None => draw_layer_line(layer, scene.palette, row, y, want_prio),
                    }
                }
            }
        }
        draw_sprites_line(scene, row, y, want_prio, stats, w);
    }
}

fn draw_layer_line(layer: &Layer, pal: &[Rgb565; 256], row: &mut [u16], y: i32, want_prio: bool) {
    if layer.map_w == 0 || layer.map_h == 0 {
        return;
    }
    let w = row.len() as i32;
    let map_px_w = (layer.map_w * TILE) as i32;
    let map_px_h = (layer.map_h * TILE) as i32;
    let sy = (y + layer.scroll_y).rem_euclid(map_px_h);
    let ty = (sy / TILE as i32) as usize;
    let in_tile_y = (sy % TILE as i32) as usize;

    let mut x = 0i32;
    while x < w {
        let sx = (x + layer.scroll_x).rem_euclid(map_px_w);
        let tx = (sx / TILE as i32) as usize;
        let in_tile_x = (sx % TILE as i32) as usize;
        let entry = layer.map[ty * layer.map_w + tx];
        let run = (TILE - in_tile_x).min((w - x) as usize);
        if entry.prio() == want_prio {
            let r = if entry.flip_y() { TILE - 1 - in_tile_y } else { in_tile_y };
            let src = layer.tiles.row(entry.tile(), r);
            let dst = &mut row[x as usize..x as usize + run];
            if entry.flip_x() {
                for (i, d) in dst.iter_mut().enumerate() {
                    let idx = src[TILE - 1 - (in_tile_x + i)];
                    if idx != 0 {
                        *d = pal[idx as usize];
                    }
                }
            } else {
                for (d, &idx) in dst.iter_mut().zip(&src[in_tile_x..in_tile_x + run]) {
                    if idx != 0 {
                        *d = pal[idx as usize];
                    }
                }
            }
        }
        x += run as i32;
    }
}

/// Una scanline di un layer affine: un texel per pixel, campionamento al più
/// vicino (nessun filtro, come vuole la PPU).
fn draw_affine_line(layer: &Layer, aff: &Affine, pal: &[Rgb565; 256], row: &mut [u16], y: i32, want_prio: bool) {
    if layer.map_w == 0 || layer.map_h == 0 {
        return;
    }
    let i = y - aff.y0;
    if i < 0 || i as usize >= aff.lines.len() {
        return;
    }
    let line = aff.lines[i as usize];
    let map_px_w = (layer.map_w * TILE) as i32;
    let map_px_h = (layer.map_h * TILE) as i32;
    // Lato potenza di due: il wrap è una maschera invece di una divisione per pixel.
    let pow2 = (map_px_w as u32).is_power_of_two() && (map_px_h as u32).is_power_of_two();
    let (mut u, mut v) = (line.u0, line.v0);
    for d in row.iter_mut() {
        let mut px = u >> FP_SHIFT;
        let mut py = v >> FP_SHIFT;
        u = u.wrapping_add(line.du);
        v = v.wrapping_add(line.dv);
        if aff.wrap {
            if pow2 {
                px &= map_px_w - 1;
                py &= map_px_h - 1;
            } else {
                px = px.rem_euclid(map_px_w);
                py = py.rem_euclid(map_px_h);
            }
        } else if px < 0 || px >= map_px_w || py < 0 || py >= map_px_h {
            continue;
        }
        let (px, py) = (px as usize, py as usize);
        let entry = layer.map[(py / TILE) * layer.map_w + px / TILE];
        if entry.prio() != want_prio {
            continue;
        }
        let in_x = if entry.flip_x() { TILE - 1 - px % TILE } else { px % TILE };
        let in_y = if entry.flip_y() { TILE - 1 - py % TILE } else { py % TILE };
        let idx = layer.tiles.row(entry.tile(), in_y)[in_x];
        if idx != 0 {
            *d = pal[idx as usize];
        }
    }
}

fn draw_sprites_line(scene: &Scene, row: &mut [u16], y: i32, want_prio: bool, stats: &mut FrameStats, w: usize) {
    let mut on_line = 0usize;
    // Ordine OAM: lo sprite 0 è davanti a tutti, quindi si disegna per ultimo.
    for s in scene.sprites.iter().rev() {
        if !s.visible() {
            continue;
        }
        let size = s.px();
        let sy = y - s.y as i32;
        if sy < 0 || sy >= size {
            continue;
        }
        if (s.flags & Sprite::PRIO != 0) != want_prio {
            continue;
        }
        if on_line >= SPRITES_PER_LINE {
            stats.sprites_dropped += 1;
            continue;
        }
        on_line += 1;
        if want_prio || sy == 0 {
            // conta una volta per sprite visibile (alla sua prima riga)
            if sy == 0 {
                stats.sprites_drawn += 1;
            }
        }
        let flip_x = s.flags & Sprite::FLIP_X != 0;
        let flip_y = s.flags & Sprite::FLIP_Y != 0;
        let ly = if flip_y { size - 1 - sy } else { sy };
        let tiles_across = (size / TILE as i32) as usize;
        for tcol in 0..tiles_across {
            let tile_row = (ly / TILE as i32) as usize;
            let in_row = (ly % TILE as i32) as usize;
            let tile_idx = s.tile as usize + tile_row * tiles_across + tcol;
            let src = scene.sprite_tiles.row(tile_idx, in_row);
            let col_x0 = if flip_x { tiles_across - 1 - tcol } else { tcol } as i32 * TILE as i32;
            for i in 0..TILE {
                let px = if flip_x { TILE - 1 - i } else { i };
                let idx = src[px];
                if idx == 0 {
                    continue;
                }
                let x = s.x as i32 + col_x0 + i as i32;
                if x >= 0 && (x as usize) < w {
                    row[x as usize] = scene.palette[idx as usize];
                }
            }
        }
    }
}

//! La scintilla sopra il menu vero delle impostazioni: alcune foto di un passaggio da una voce all'altra, in una striscia.

use rusty_hal::{SCREEN_H, SCREEN_W};
use rusty_ui::{Painter, Rect, settings::SettingsScreen, spark::Spark, strings::Lang, theme::DARK};
use std::path::PathBuf;

/// Come `entry` in `rusty-ui/src/settings.rs`.
fn entry(i: i32) -> Rect {
    Rect::new(24 + 496 * (i % 2), 92 + 71 * (i / 2), 480, 64)
}

#[test]
fn la_scintilla_nel_menu() {
    let s = SettingsScreen::new(Lang::It, 80);
    let mut clean = vec![0u16; SCREEN_W * SCREEN_H];
    s.paint(&mut Painter::new(&mut clean, SCREEN_W, 0, &DARK));
    let screen = clean[SCREEN_W * 590 + 2];
    // Dalla voce "Schermo" a "Lingua", che sta una riga sotto e a destra.
    let (a, b) = (entry(0), entry(3));
    let mut spark = Spark::new();
    spark.to(Some(a), 0);
    let shots = [400_000u64, 2_000_000 + 60_000, 2_000_000 + 130_000, 2_000_000 + 220_000, 2_000_000 + 700_000];
    let (top, rows) = (80, 170);
    let mut strip = Vec::new();
    for t in shots {
        if t > 2_000_000 {
            spark.to(Some(b), 2_000_000);
        }
        spark.tick(t);
        let mut fb = clean.clone();
        spark.paint(&mut Painter::new(&mut fb, SCREEN_W, 0, &DARK), screen);
        strip.extend_from_slice(&fb[SCREEN_W * top..SCREEN_W * (top + rows)]);
        strip.extend(std::iter::repeat_n(0x4208u16, SCREEN_W * 4));
    }
    let h = strip.len() / SCREEN_W;
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/sim");
    std::fs::create_dir_all(&dir).unwrap();
    let rgb: Vec<u8> = strip.iter().flat_map(|p| [(p >> 11 << 3) as u8, (p >> 5 << 2) as u8, (p << 3) as u8]).collect();
    let mut e = png::Encoder::new(std::fs::File::create(dir.join("scintilla.png")).unwrap(), SCREEN_W as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    e.write_header().unwrap().write_image_data(&rgb).unwrap();
}

//! Le lettere delle sette lingue nei tre corpi dell'interfaccia: una foto per controllarle a occhio.

use rusty_hal::{SCREEN_H, SCREEN_W};
use rusty_ui::{
    Painter,
    font::{BODY, SMALL, TITLE},
    theme::{Color, DARK},
};
use std::path::PathBuf;

#[test]
fn le_lettere_delle_lingue() {
    let mut fb = vec![0u16; SCREEN_W * SCREEN_H];
    let mut p = Painter::new(&mut fb, SCREEN_W, 0, &DARK);
    let lines = [
        "Größe Übermäßig „Anführung“ Straße",
        "Où êtes-vous ? « Cœur » Ça déçoit",
        "¿Qué pasó? ¡Año niño! Mañana",
        "Привет, мир! Ёжик Съешь щей",
        "Zażółć gęślą jaźń · Příliš žluťoučký",
    ];
    let mut base = 50;
    for font in [&SMALL, &BODY, &TITLE] {
        for line in lines {
            p.text(font, 20, base, line.chars(), Color::Text, Color::Screen);
            base += font.cap * 2;
        }
        base += 10;
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/sim");
    std::fs::create_dir_all(&dir).unwrap();
    let rgb: Vec<u8> = fb.iter().flat_map(|p| [(p >> 11 << 3) as u8, (p >> 5 << 2) as u8, (p << 3) as u8]).collect();
    let mut e = png::Encoder::new(std::fs::File::create(dir.join("lettere.png")).unwrap(), SCREEN_W as u32, SCREEN_H as u32);
    e.set_color(png::ColorType::Rgb);
    e.write_header().unwrap().write_image_data(&rgb).unwrap();
}

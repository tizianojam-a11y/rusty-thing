//! Disegna le diapositive di una presentazione: `render <file> <cartella> [larghezza]` scrive `<nome>-<n>.ppm`.
use rusty_image::{Want, decode};
use rusty_pen::{Area, ink::from_565};
use rusty_show::{
    deck::Deck,
    scene::{Choice, Photo, Photos, Tools, View},
};
use rusty_type::faces::Faces;
use std::{collections::HashMap, time::Instant};

struct All(HashMap<u32, Photo>);

impl Photos for All {
    fn photo(&self, n: u32) -> Option<&Photo> {
        self.0.get(&n)
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let name = std::path::Path::new(&a[1]).file_stem().unwrap().to_string_lossy().into_owned();
    let wide: usize = a.get(3).map_or(1024, |w| w.parse().unwrap());
    let t = Instant::now();
    let mut deck = Deck::open(std::fs::read(&a[1]).unwrap()).unwrap();
    println!("{name}: {} diapositive, aperta in {:?}", deck.len(), t.elapsed());
    let faces = Faces::new();
    for i in 0..deck.len() {
        let t = Instant::now();
        let s = deck.scene(&faces, i, false);
        let made = t.elapsed();
        let scale = wide as f32 / s.size[0];
        let high = (s.size[1] * scale).round() as usize;
        let mut all = All(HashMap::new());
        for (n, width, height) in s.photos(scale) {
            let Some(data) = deck.photo(n) else { continue };
            let one = |under| decode(&data, Want { width, height, under, as_is: true });
            match (one([0; 3]), one([255; 3])) {
                (Ok(b), Ok(w)) => _ = all.0.insert(n, Photo::new(b.width, b.height, b.pixels, &w.pixels)),
                _ => println!("  {i}: immagine {n} illeggibile ({:?})", &data[..4.min(data.len())]),
            }
        }
        let t = Instant::now();
        let mut px = vec![0u16; wide * high];
        s.paint(View { scale, left: 0.0, top: 0.0 }, Area::new(0, 0, wide as i32, high as i32), &mut px, &mut Tools::default(), &faces, &all, Choice::default());
        println!("  {}: {} segni, letta in {made:?}, disegnata in {:?}", i + 1, s.marks.len(), t.elapsed());
        let mut out = format!("P6 {wide} {high} 255\n").into_bytes();
        px.iter().for_each(|p| out.extend(&from_565(*p).to_le_bytes()[..3]));
        std::fs::write(format!("{}/{name}-{}.ppm", a[2], i + 1), out).unwrap();
    }
}

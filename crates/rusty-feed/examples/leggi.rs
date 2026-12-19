//! Scarica un feed vero dal PC e dice che cosa ci ha letto: `cargo run -p rusty-feed --example leggi -- https://…`.
//! Il collegamento è quello dell'esempio di `rusty-web`.

#[path = "../../rusty-web/examples/prendi.rs"]
#[allow(dead_code)]
mod prendi;

use rusty_web::{Options, get};
use std::time::Instant;

fn main() {
    let url = std::env::args().nth(1).expect("un indirizzo");
    let mut pc = prendi::pc();
    let t = Instant::now();
    let r = prendi::futures_lite(get(&mut pc, &url, &Options::default())).expect("scaricato");
    let fetched = t.elapsed();
    let t = Instant::now();
    let f = rusty_feed::parse(&r.body).expect("un feed");
    let read = t.elapsed();
    println!("{:?} «{}», {} voci, {} byte: scaricato in {fetched:?}, letto in {read:?}", f.kind, f.title, f.items.len(), r.body.len());
    let dated = f.items.iter().filter(|i| i.published.is_some()).count();
    let images = f.items.iter().filter(|i| i.image.is_some()).count();
    let summaries = f.items.iter().filter(|i| !i.summary.is_empty()).count();
    println!("con data {dated}, con immagine {images}, con testo {summaries}");
    if let Some(i) = f.items.first() {
        let summary: String = i.summary.chars().take(80).collect();
        println!("prima: «{}» {:?} video {:?} viste {:?}\n  {}\n  {summary}", i.title, i.published, i.video, i.views, i.image.as_deref().unwrap_or("-"));
    }
}

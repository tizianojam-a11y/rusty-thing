//! Cerca su YouTube dal PC e legge il canale del primo risultato:
//! `cargo run -p rusty-tube --example cerca --release -- "parole"`. Stampa solo titoli, canali e numeri.

#[path = "../../rusty-web/examples/prendi.rs"]
#[allow(dead_code)]
mod prendi;

use std::time::Instant;

fn main() {
    let query = std::env::args().nth(1).expect("che cosa cercare");
    let mut pc = prendi::pc();
    let mut next = None;
    let mut first_channel = String::new();
    for page in 1..=2 {
        let t = Instant::now();
        let p = prendi::futures_lite(rusty_tube::search(&mut pc, &query, next.as_deref(), "it", "IT")).expect("ricerca");
        println!("pagina {page}: {} video in {:?}, pagina dopo: {}", p.videos.len(), t.elapsed(), p.next.is_some());
        for v in p.videos.iter().take(3) {
            println!("  {} | {} ({}) | {:?} s | {:?} viste | {}", v.title, v.channel, v.channel_id, v.length, v.views, v.age);
        }
        let complete = p.videos.iter().filter(|v| !v.title.is_empty() && v.channel_id.starts_with("UC") && v.views.is_some()).count();
        println!("  completi {complete} su {}", p.videos.len());
        if first_channel.is_empty() {
            first_channel = p.videos.first().map(|v| v.channel_id.clone()).unwrap_or_default();
        }
        next = p.next;
    }
    let t = Instant::now();
    let (feed, _) = prendi::futures_lite(rusty_tube::channel(&mut pc, &first_channel, true, None)).expect("canale").expect("feed");
    let last = feed.items.first().map(|i| i.title.as_str()).unwrap_or("-");
    println!("canale «{}»: {} video lunghi in {:?}, l'ultimo «{last}»", feed.title, feed.items.len(), t.elapsed());
    let body = rusty_tube::search_body(&query, None, "it", "IT");
    let r = prendi::futures_lite(rusty_web::post(&mut pc, "https://www.youtube.com/youtubei/v1/search?prettyPrint=false", "application/json", body.as_bytes(), &Default::default())).unwrap();
    let text = std::str::from_utf8(&r.body).unwrap();
    let t = Instant::now();
    for _ in 0..100 {
        std::hint::black_box(rusty_tube::parse_search(std::hint::black_box(text)));
    }
    println!("lettura di {} byte: {:?} a volta", text.len(), t.elapsed() / 100);
}

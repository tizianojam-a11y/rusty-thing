//! Apre un video dal PC con le richieste di `rusty-tube` e scarica i primi pezzi dei flussi scelti:
//! `cargo run -p rusty-tube --example guarda --release -- ID`. Stampa solo numeri e formati, mai gli indirizzi (portano
//! l'IP di chi chiede).

#[path = "../../rusty-web/examples/prendi.rs"]
#[allow(dead_code)]
mod prendi;

use std::time::Instant;

fn main() {
    let id = std::env::args().nth(1).expect("l'ID del video");
    let mut pc = prendi::pc();
    let t = Instant::now();
    let d = prendi::futures_lite(rusty_tube::watch::details(&mut pc, &id, 0)).expect("dettagli");
    println!("«{}» di {} | {:?} s | {:?} viste | {:?} | in {:?}", d.video.title, d.video.channel, d.video.length, d.video.views, d.playable, t.elapsed());
    println!("descrizione: {} caratteri, {} flussi", d.description.chars().count(), d.streams.len());
    for s in &d.streams {
        println!("  {} {} {} {}x{} {} fps {} bit/s {} byte", s.itag, s.mime, s.codecs, s.width, s.height, s.fps, s.bitrate, s.size);
    }
    let (v, a) = d.pick(360);
    for s in [v, a].into_iter().flatten() {
        let (_, end) = s.index.expect("indice");
        let t = Instant::now();
        let o = rusty_web::Options { most: 4 << 20, ..Default::default() };
        let r = prendi::futures_lite(rusty_web::get(&mut prendi::pc(), &s.piece(0, end + 500_000), &o)).expect("pezzo");
        println!("itag {}: {} {} byte in {:?}, comincia con {:?}", s.itag, r.status(), r.body.len(), t.elapsed(), String::from_utf8_lossy(&r.body[4..8]));
    }
}

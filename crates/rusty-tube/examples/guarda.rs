//! Apre un video dal PC con le richieste di `rusty-tube` e scarica i primi pezzi dei flussi scelti:
//! `cargo run -p rusty-tube --example guarda --release -- ID`. Stampa solo numeri e formati, mai gli indirizzi (portano
//! l'IP di chi chiede). Con `GUARDA_SALVA=cartella` scrive i byte scaricati lì (per provare i decodificatori sul PC:
//! mai nel progetto), `GUARDA_BYTE` quanti dopo l'indice (di solito 500000), `GUARDA_ALTEZZA` l'altezza (360).

#[path = "../../rusty-web/examples/prendi.rs"]
#[allow(dead_code)]
mod prendi;

use std::time::Instant;

fn main() {
    let id = std::env::args().nth(1).expect("l'ID del video");
    let mut pc = prendi::pc();
    if std::env::var("GUARDA_CHIAVI").is_ok() {
        // Solo i nomi delle voci di `streamingData` e quanti flussi ha: i valori portano indirizzi e IP.
        let body = rusty_tube::watch::player_body(&id, 0);
        let o = rusty_web::Options { accept: "application/json", most: 2 << 20, ..Default::default() };
        let r = prendi::futures_lite(rusty_web::post(&mut pc, rusty_tube::watch::PLAYER, "application/json", body.as_bytes(), &o)).expect("player");
        let text = String::from_utf8_lossy(&r.body);
        for key in ["hlsManifestUrl", "dashManifestUrl", "serverAbrStreamingUrl", "adaptiveFormats", "formats", "expiresInSeconds"] {
            println!("{key}: {}", text.contains(&format!("\"{key}\"")));
        }
        return;
    }
    let t = Instant::now();
    let d = prendi::futures_lite(rusty_tube::watch::details(&mut pc, &id, 0)).expect("dettagli");
    println!("«{}» di {} | {:?} s | {:?} viste | {:?} | in {:?}", d.video.title, d.video.channel, d.video.length, d.video.views, d.playable, t.elapsed());
    println!("descrizione: {} caratteri, {} flussi", d.description.chars().count(), d.streams.len());
    for s in &d.streams {
        println!("  {} {} {} {}x{} {} fps {} bit/s {} byte", s.itag, s.mime, s.codecs, s.width, s.height, s.fps, s.bitrate, s.size);
    }
    let env = |k: &str, d: u32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let (v, a) = d.pick(env("GUARDA_ALTEZZA", 360));
    for s in [v, a].into_iter().flatten() {
        let (_, end) = s.index.expect("indice");
        let t = Instant::now();
        let o = rusty_web::Options { most: 64 << 20, ..Default::default() };
        let r = prendi::futures_lite(rusty_web::get(&mut prendi::pc(), &s.piece(0, end + env("GUARDA_BYTE", 500_000) as u64), &o)).expect("pezzo");
        if let Ok(dir) = std::env::var("GUARDA_SALVA") {
            std::fs::write(std::path::Path::new(&dir).join(format!("{}.mp4", s.itag)), &r.body).expect("salva");
        }
        println!("itag {}: {} {} byte in {:?}, comincia con {:?}", s.itag, r.status(), r.body.len(), t.elapsed(), String::from_utf8_lossy(&r.body[4..8]));
    }
}

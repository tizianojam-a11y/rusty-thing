//! Le pagine di una ricerca si susseguono, piene e senza ripetersi? Stampa solo numeri:
//! `cargo run -p rusty-tube --example pagine --release -- "parole"`.

#[path = "../../rusty-web/examples/prendi.rs"]
#[allow(dead_code)]
mod prendi;

fn main() {
    let query = std::env::args().nth(1).expect("che cosa cercare");
    let mut pc = prendi::pc();
    let (mut next, mut seen) = (None::<String>, Vec::<String>::new());
    for page in 1..=6 {
        let p = prendi::futures_lite(rusty_tube::search(&mut pc, &query, next.as_deref(), 0)).expect("ricerca");
        let again = p.videos.iter().filter(|v| seen.contains(&v.id)).count();
        println!("pagina {page}: {} video, {again} già visti, pagina dopo: {}", p.videos.len(), p.next.is_some());
        seen.extend(p.videos.into_iter().map(|v| v.id));
        next = p.next;
        if next.is_none() {
            break;
        }
    }
}

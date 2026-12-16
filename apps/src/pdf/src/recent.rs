//! Gli ultimi documenti letti, e dove si era rimasti.

use crate::pages::Spot;
use alloc::{format, string::String, vec::Vec};
use rusty_sdk::{abi, keep, kept};

#[derive(Clone, PartialEq, Debug)]
pub struct Recent {
    pub path: String,
    pub spot: Spot,
    pub pages: usize,
    pub zoom: f32,
}

const MOST: usize = 12;

/// Una riga per documento: pagina, punto, ingrandimento, quante pagine, percorso. Il percorso per ultimo: può avere spazi.
fn pack(all: &[Recent]) -> String {
    let mut out = String::new();
    for r in all {
        let line = format!("{} {} {} {} {} {}\n", r.spot.page, r.spot.x as i32, r.spot.y as i32, (r.zoom * 1000.0) as i32, r.pages, r.path);
        if out.len() + line.len() > abi::KEPT {
            break;
        }
        out.push_str(&line);
    }
    out
}

fn unpack(text: &str) -> Vec<Recent> {
    let read = |line: &str| {
        let mut p = line.splitn(6, ' ');
        let mut number = || p.next()?.parse::<i32>().ok();
        let (page, x, y, zoom, pages) = (number()?, number()?, number()?, number()?, number()?);
        let spot = Spot { page: usize::try_from(page).ok()?, x: x as f32, y: y as f32 };
        Some(Recent { spot, pages: usize::try_from(pages).ok()?, zoom: (zoom as f32 / 1000.0).clamp(0.01, 10.0), path: p.next()?.into() })
    };
    text.lines().filter_map(read).take(MOST).collect()
}

pub fn load() -> Vec<Recent> {
    let mut room = alloc::vec![0; abi::KEPT];
    let n = kept(&mut room).unwrap_or(0);
    core::str::from_utf8(&room[..n]).map(unpack).unwrap_or_default()
}

pub fn save(all: &[Recent]) {
    // Se non c'è posto si perde solo il segno.
    let _ = keep(pack(all).as_bytes());
}

/// Mette un documento in cima.
pub fn put(all: &mut Vec<Recent>, it: Recent) {
    all.retain(|r| r.path != it.path);
    all.insert(0, it);
    all.truncate(MOST);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_comes_back() {
        let one = |n: usize| Recent { path: format!("1/Cartella con spazi/file {n}.pdf"), spot: Spot { page: n, x: -3.0, y: 400.0 }, pages: 90, zoom: 1.25 };
        let mut all = Vec::new();
        for n in 0..20 {
            put(&mut all, one(n));
        }
        put(&mut all, one(15));
        assert_eq!((all.len(), all[0].spot.page, all[1].spot.page), (MOST, 15, 19));
        assert_eq!(unpack(&pack(&all)), all);
        assert_eq!(unpack("a b c\n1 2 3\n"), []);
        let long = Recent { path: "x".repeat(1000), ..one(1) };
        assert!(pack(&alloc::vec![long; 12]).len() <= abi::KEPT);
    }
}

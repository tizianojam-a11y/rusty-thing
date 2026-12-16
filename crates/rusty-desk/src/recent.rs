//! Gli ultimi documenti aperti, e dove si era rimasti. Stanno nella piccola memoria che il sistema tiene per ogni app.

use alloc::{format, string::String, vec, vec::Vec};
use rusty_sdk::{abi, keep, kept};

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Recent {
    pub path: String,
    /// Lo capisce solo l'app che l'ha scritto: una parola, senza spazi.
    pub place: String,
}

const MOST: usize = 12;

fn pack(all: &[Recent]) -> String {
    let mut out = String::new();
    for r in all {
        // Il percorso va per ultimo: può avere spazi.
        let line = format!("{} {}\n", r.place, r.path);
        if out.len() + line.len() > abi::KEPT {
            break;
        }
        out.push_str(&line);
    }
    out
}

fn unpack(text: &str) -> Vec<Recent> {
    let read = |line: &str| line.split_once(' ').map(|(place, path)| Recent { path: path.into(), place: place.into() });
    text.lines().filter_map(read).take(MOST).collect()
}

pub fn load() -> Vec<Recent> {
    let mut room = vec![0; abi::KEPT];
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
        let one = |n: usize| Recent { path: format!("1/Cartella con spazi/file {n}.docx"), place: format!("{n}:7") };
        let mut all = Vec::new();
        (0..20).for_each(|n| put(&mut all, one(n)));
        put(&mut all, one(15));
        assert_eq!((all.len(), &all[0], &all[1]), (MOST, &one(15), &one(19)));
        assert_eq!(unpack(&pack(&all)), all);
        assert_eq!(unpack("a\n\n"), []);
        assert!(pack(&vec![Recent { path: "x".repeat(1000), ..one(1) }; 12]).len() <= abi::KEPT);
    }
}

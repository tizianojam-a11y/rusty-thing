//! Ciò che l'app ricorda sulla microSD, in `YouTube/youtube.txt`: i canali seguiti coi loro gruppi, e le liste "Dopo",
//! "Preferiti" e "Visti". Un file di testo, una voce per riga, campi divisi da tabulazioni: si legge anche a mano. La
//! cartella nasce solo la prima volta che c'è qualcosa da ricordare (la cartella `rusty-thing` è del sistema, e le app non
//! ci scrivono).
//!
//! - un canale: `C`, l'ID `UC…`, il nome, il gruppo;
//! - un video in una lista: `L`, la lista (0 "Dopo", 1 "Preferiti", 2 "Visti"), l'ID, il titolo, il canale, l'ID del
//!   canale, i secondi.

use alloc::{string::String, vec::Vec};
use core::fmt::Write;
use rusty_tube::Video;

pub const FOLDER: &str = "1/YouTube";
pub const FILE: &str = "1/YouTube/youtube.txt";

/// Le liste, nell'ordine del binario a sinistra.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum List {
    Later = 0,
    Favorites = 1,
    Seen = 2,
}

/// Quanti video tiene ogni lista: "Visti" butta i più vecchi.
pub const MOST: usize = 200;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Channel {
    pub id: String,
    pub name: String,
    /// Vuoto: nessun gruppo.
    pub group: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Store {
    pub channels: Vec<Channel>,
    pub lists: [Vec<Video>; 3],
}

/// Toglie dai campi ciò che romperebbe le righe.
fn clean(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars().map(|c| if c == '\t' || c == '\n' || c == '\r' { ' ' } else { c })
}

impl Store {
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            match f.as_slice() {
                ["C", id, name, group, ..] => s.channels.push(Channel { id: (*id).into(), name: (*name).into(), group: (*group).into() }),
                ["C", id, name] => s.channels.push(Channel { id: (*id).into(), name: (*name).into(), group: String::new() }),
                ["L", n, id, title, channel, channel_id, length, ..] => {
                    let Some(list) = n.parse::<usize>().ok().and_then(|n| s.lists.get_mut(n)) else { continue };
                    list.push(Video {
                        id: (*id).into(),
                        title: (*title).into(),
                        channel: (*channel).into(),
                        channel_id: (*channel_id).into(),
                        length: length.parse().ok(),
                        ..Video::default()
                    });
                }
                _ => {}
            }
        }
        s
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        for c in &self.channels {
            out.push_str("C\t");
            out.extend(clean(&c.id));
            out.push('\t');
            out.extend(clean(&c.name));
            out.push('\t');
            out.extend(clean(&c.group));
            out.push('\n');
        }
        for (n, list) in self.lists.iter().enumerate() {
            for v in list {
                let _ = write!(out, "L\t{n}\t");
                for (i, f) in [&v.id, &v.title, &v.channel, &v.channel_id].into_iter().enumerate() {
                    if i > 0 {
                        out.push('\t');
                    }
                    out.extend(clean(f));
                }
                match v.length {
                    Some(l) => _ = writeln!(out, "\t{l}"),
                    None => out.push_str("\t\n"),
                }
            }
        }
        out
    }

    pub fn follows(&self, channel: &str) -> bool {
        self.channels.iter().any(|c| c.id == channel)
    }

    /// Segue o smette di seguire. Torna se ora lo segue.
    pub fn toggle_follow(&mut self, id: &str, name: &str) -> bool {
        if let Some(i) = self.channels.iter().position(|c| c.id == id) {
            self.channels.remove(i);
            false
        } else {
            self.channels.push(Channel { id: id.into(), name: name.into(), group: String::new() });
            true
        }
    }

    pub fn has(&self, list: List, id: &str) -> bool {
        self.lists[list as usize].iter().any(|v| v.id == id)
    }

    /// Mette o toglie. Torna se ora c'è.
    pub fn toggle(&mut self, list: List, v: &Video) -> bool {
        let l = &mut self.lists[list as usize];
        if let Some(i) = l.iter().position(|x| x.id == v.id) {
            l.remove(i);
            false
        } else {
            l.insert(0, keep(v));
            l.truncate(MOST);
            true
        }
    }

    /// Un video visto va in cima a "Visti".
    pub fn seen(&mut self, v: &Video) {
        let l = &mut self.lists[List::Seen as usize];
        l.retain(|x| x.id != v.id);
        l.insert(0, keep(v));
        l.truncate(MOST);
    }

    /// I gruppi usati, in ordine di comparsa.
    pub fn groups(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for c in &self.channels {
            if !c.group.is_empty() && !out.contains(&c.group) {
                out.push(c.group.clone());
            }
        }
        out
    }

    /// Passa il canale al gruppo dopo, fra quelli proposti; dopo l'ultimo, nessun gruppo.
    pub fn next_group(&mut self, i: usize, groups: &[&str]) {
        if let Some(c) = self.channels.get_mut(i) {
            let at = groups.iter().position(|g| *g == c.group);
            c.group = match at {
                None => groups.first().copied().unwrap_or("").into(),
                Some(k) => groups.get(k + 1).copied().unwrap_or("").into(),
            };
        }
    }
}

/// Di un video si tiene solo ciò che serve alla lista.
fn keep(v: &Video) -> Video {
    Video { id: v.id.clone(), title: v.title.clone(), channel: v.channel.clone(), channel_id: v.channel_id.clone(), length: v.length, ..Video::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn va_e_torna() {
        let mut s = Store::default();
        let v = Video { id: "AAAAAAAAAAA".into(), title: "Titolo\tcon tab".into(), channel: "Uno".into(), channel_id: "UCuno".into(), length: Some(61), ..Video::default() };
        assert!(s.toggle_follow("UCuno", "Uno"));
        s.next_group(0, &["Scienza", "Musica"]);
        assert!(s.toggle(List::Later, &v));
        s.seen(&v);
        s.seen(&Video { id: "B".into(), ..Video::default() });
        let back = Store::parse(&s.text());
        assert_eq!(back.channels, [Channel { id: "UCuno".into(), name: "Uno".into(), group: "Scienza".into() }]);
        assert_eq!(back.lists[0][0].title, "Titolo con tab");
        assert_eq!(back.lists[0][0].length, Some(61));
        assert_eq!(back.lists[2].iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["B", "AAAAAAAAAAA"]);
        assert_eq!(back.lists[2][0].length, None);
        assert_eq!(back.groups(), ["Scienza"]);
        let mut s = back;
        s.next_group(0, &["Scienza", "Musica"]);
        s.next_group(0, &["Scienza", "Musica"]);
        assert_eq!(s.channels[0].group, "");
        assert!(!s.toggle_follow("UCuno", "Uno"));
        assert!(!s.toggle(List::Later, &v));
        assert_eq!(Store::parse("rotta\nL\t9\tx\ty\tz\tw\t1\n"), Store::default());
    }
}

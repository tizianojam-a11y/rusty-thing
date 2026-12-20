//! Le schermate di YouTube, come nella proposta del 2026-12-20: a sinistra il binario (Per te, Cerca, Canali, Dopo,
//! Preferiti, Visti), a destra una griglia di miniature o la pagina di un video. Solo disegno e posizioni: rete, file e
//! tocchi li muove `lib.rs`.

use alloc::{string::String, vec::Vec};
use core::fmt::Write;
use rusty_image::Picture;
use rusty_tube::Video;
use rusty_ui::{
    Align, Painter, R12, R16, R20, Rect,
    font::{BODY, SMALL, TITLE},
    keyboard::Keyboard,
    strings::Lang,
    theme::{Color, mix, rgb},
};

pub const W: i32 = 1024;
pub const H: i32 = 600;

/// Il binario e le sue voci.
pub const RAIL: Rect = Rect::new(16, 16, 160, 568);
pub const PAGES: usize = 6;
pub fn rail_item(i: usize) -> Rect {
    Rect::new(28, 32 + i as i32 * 70, 136, 52)
}
pub const EXIT: Rect = Rect::new(28, 516, 136, 52);

/// Dove sta il contenuto, e la sua fascia in alto (gruppi, ricerca o titolo).
pub const CONTENT: Rect = Rect::new(184, 0, W - 184, H);
pub const TOP: Rect = Rect::new(200, 16, 808, 48);
pub const FIELD: Rect = Rect::new(200, 16, 600, 48);
pub const GO: Rect = Rect::new(816, 16, 192, 48);
/// La griglia: tre colonne di miniature 256×144, e sotto titolo, canale e dati.
pub const GRID: Rect = Rect::new(184, 72, W - 184, H - 72);
pub const THUMB_W: i32 = 256;
pub const THUMB_H: i32 = 144;
pub const COLUMNS: usize = 3;
pub const CELL_W: i32 = 274;
pub const CELL_H: i32 = 252;
const GRID_X: i32 = 200;
const GRID_Y: i32 = 84;

/// Pagina del video.
pub const BIG: Rect = Rect::new(200, 24, 512, 288);
pub const SIDE: Rect = Rect::new(732, 24, 276, 560);
pub const DESC: Rect = Rect::new(200, 400, 512, 184);
pub const BUTTONS: usize = 5;
pub fn button(i: usize) -> Rect {
    Rect::new(752, [112, 196, 268, 340, 412][i], 236, 56)
}

/// Canali: una riga per canale.
pub const ROW: i32 = 64;
pub const ROWS: Rect = Rect::new(200, 84, 808, 7 * ROW);
pub fn group_chip(row: i32) -> Rect {
    Rect::new(ROWS.x + 440, row + 10, 168, 44)
}
pub fn unfollow(row: i32) -> Rect {
    Rect::new(ROWS.x + 624, row + 10, 168, 44)
}

pub const KEYS: i32 = H - Keyboard::HEIGHT;

/// L'anello d'oro attorno a ciò che il controller ha scelto.
const RING: u16 = rgb(0xF9A03F);

pub struct Words {
    pub pages: [&'static str; PAGES],
    pub exit: &'static str,
    pub all: &'static str,
    pub search_hint: &'static str,
    pub go: &'static str,
    pub follow: &'static str,
    pub following: &'static str,
    pub watch: &'static str,
    pub to_tv: &'static str,
    pub later: &'static str,
    pub in_later: &'static str,
    pub favorite: &'static str,
    pub in_favorites: &'static str,
    pub views: &'static str,
    pub loading: &'static str,
    pub no_net: &'static str,
    pub nothing_followed: &'static str,
    pub nothing_found: &'static str,
    pub empty_list: &'static str,
    pub no_group: &'static str,
    pub unfollow: &'static str,
    pub live: &'static str,
    pub search_first: &'static str,
    pub groups: [&'static str; 6],
}

pub const WORDS: [Words; 2] = [
    Words {
        pages: ["Per te", "Cerca", "Canali", "Dopo", "Preferiti", "Visti"],
        exit: "‹  Esci",
        all: "Tutti",
        search_hint: "Che cosa cerchi?",
        go: "Cerca",
        follow: "Segui il canale",
        following: "Segui già",
        watch: "Guarda",
        to_tv: "Manda alla TV",
        later: "Dopo",
        in_later: "In Dopo",
        favorite: "Preferito",
        in_favorites: "Preferito",
        views: "visualizzazioni",
        loading: "Si carica…",
        no_net: "La rete non risponde: riprova",
        nothing_followed: "Non segui ancora nessun canale: cerca un video e tocca \"Segui il canale\"",
        nothing_found: "Nessun video trovato",
        empty_list: "Ancora vuota",
        no_group: "Nessun gruppo",
        unfollow: "Non seguire",
        live: "diretta",
        search_first: "Scrivi che cosa cerchi, in alto",
        groups: ["Scienza", "Musica", "Cucina", "Giochi", "Notizie", "Altro"],
    },
    Words {
        pages: ["For you", "Search", "Channels", "Later", "Favorites", "Watched"],
        exit: "‹  Exit",
        all: "All",
        search_hint: "What are you looking for?",
        go: "Search",
        follow: "Follow channel",
        following: "Following",
        watch: "Watch",
        to_tv: "Send to TV",
        later: "Later",
        in_later: "In Later",
        favorite: "Favorite",
        in_favorites: "Favorite",
        views: "views",
        loading: "Loading…",
        no_net: "The network does not answer: try again",
        nothing_followed: "You follow no channel yet: search a video and tap \"Follow channel\"",
        nothing_found: "No videos found",
        empty_list: "Still empty",
        no_group: "No group",
        unfollow: "Unfollow",
        live: "live",
        search_first: "Type what you are looking for, at the top",
        groups: ["Science", "Music", "Cooking", "Games", "News", "Other"],
    },
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Feed = 0,
    Search = 1,
    Channels = 2,
    Later = 3,
    Favorites = 4,
    Seen = 5,
}

impl Page {
    pub const ALL: [Page; PAGES] = [Page::Feed, Page::Search, Page::Channels, Page::Later, Page::Favorites, Page::Seen];
}

/// Che cosa ha scelto il controller.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    Rail(usize),
    Cell(usize),
    Button(usize),
    Row(usize),
}

/// Il video aperto.
pub struct Open {
    pub video: Video,
    pub description: String,
    pub followed: bool,
    pub later: bool,
    pub favorite: bool,
    pub big: Option<Picture>,
    /// Una riga sotto i tasti: perché non si guarda, o com'è andata con la TV.
    pub note: Option<String>,
}

/// Un canale nella pagina dei canali.
pub struct ChannelRow {
    pub name: String,
    pub group: String,
}

pub struct Face {
    pub words: &'static Words,
    pub lang: Lang,
    pub page: Page,
    pub open: Option<Open>,
    /// I video della griglia, e quanto è scorsa, in pixel.
    pub grid: Vec<Video>,
    pub scroll: i32,
    /// Gruppi in alto nella pagina "Per te": il primo è "Tutti".
    pub groups: Vec<String>,
    pub group: usize,
    pub query: String,
    pub typing: bool,
    pub keyboard: Keyboard,
    pub channels: Vec<ChannelRow>,
    /// Un messaggio al posto della griglia vuota.
    pub status: Option<String>,
    pub thumbs: Vec<(String, Picture)>,
    pub focus: Option<Focus>,
    /// Secondi dal 1970, per dire "2 ore fa" dei video dei feed.
    pub now: i64,
}

impl Face {
    pub fn new(lang: Lang) -> Self {
        let words = &WORDS[(lang != Lang::It) as usize];
        Self {
            words,
            lang,
            page: Page::Feed,
            open: None,
            grid: Vec::new(),
            scroll: 0,
            groups: Vec::new(),
            group: 0,
            query: String::new(),
            typing: false,
            keyboard: Keyboard::new(KEYS),
            channels: Vec::new(),
            status: None,
            thumbs: Vec::new(),
            focus: None,
            now: 0,
        }
    }

    /// Il riquadro della miniatura `i`, con la griglia scorsa.
    pub fn cell(&self, i: usize) -> Rect {
        let (c, r) = ((i % COLUMNS) as i32, (i / COLUMNS) as i32);
        Rect::new(GRID_X + c * CELL_W, GRID_Y + r * CELL_H - self.scroll, THUMB_W, THUMB_H)
    }

    /// La miniatura sotto il dito.
    pub fn cell_at(&self, x: i32, y: i32) -> Option<usize> {
        if !GRID.contains(x, y) {
            return None;
        }
        let (c, r) = ((x - GRID_X) / CELL_W, (y - GRID_Y + self.scroll) / CELL_H);
        if c < 0 || c >= COLUMNS as i32 || r < 0 || x - GRID_X - c * CELL_W > THUMB_W {
            return None;
        }
        let i = r as usize * COLUMNS + c as usize;
        (i < self.grid.len()).then_some(i)
    }

    /// Quanto si può scorrere al massimo.
    pub fn most_scroll(&self) -> i32 {
        let rows = self.grid.len().div_ceil(COLUMNS) as i32;
        (rows * CELL_H + GRID_Y - H + 8).max(0)
    }

    /// Porta in vista la miniatura `i`.
    pub fn show_cell(&mut self, i: usize) {
        let r = (i / COLUMNS) as i32;
        let top = r * CELL_H;
        if top < self.scroll {
            self.scroll = top;
        } else if top + CELL_H + GRID_Y > H + self.scroll {
            self.scroll = (top + CELL_H + GRID_Y - H + 8).min(self.most_scroll());
        }
    }

    /// I bottoni dei gruppi, in alto in "Per te".
    pub fn chips(&self) -> Vec<Rect> {
        let mut x = TOP.x;
        let mut out = Vec::new();
        for g in &self.groups {
            let w = SMALL.width(g.chars()) + 36;
            if x + w > TOP.right() {
                break;
            }
            out.push(Rect::new(x, TOP.y + 4, w, 40));
            x += w + 10;
        }
        out
    }

    pub fn thumb(&self, id: &str) -> Option<&Picture> {
        self.thumbs.iter().find(|t| t.0 == id).map(|t| &t.1)
    }

    fn ring(&self, p: &mut Painter, f: Focus, r: Rect) {
        if self.focus == Some(f) {
            ring(p, r.inset(-5), RING);
        }
    }

    pub fn paint(&self, p: &mut Painter) {
        p.fill(Rect::new(0, 0, W, H), Color::Screen);
        self.paint_rail(p);
        if let Some(o) = &self.open {
            self.paint_open(p, o);
            return;
        }
        match self.page {
            Page::Feed => self.paint_chips(p),
            Page::Search => self.paint_field(p),
            _ => p.label(&TITLE, TOP, Align::Left, self.words.pages[self.page as usize].chars(), Color::Text, Color::Screen),
        }
        if self.page == Page::Channels {
            self.paint_channels(p);
        } else {
            self.paint_grid(p);
        }
        if let Some(s) = &self.status {
            let area = Rect::new(GRID.x + 24, 250, GRID.w - 48, 40);
            p.label(&BODY, area, Align::Center, s.chars(), Color::Dim, Color::Screen);
        }
        if self.typing {
            p.fill(self.keyboard.rect(), Color::Screen);
            self.keyboard.paint(p, self.lang, rusty_ui::strings::Text::Next);
        }
    }

    fn paint_rail(&self, p: &mut Painter) {
        p.round(RAIL, R20, Color::Panel, Color::Screen);
        for (i, name) in self.words.pages.iter().enumerate() {
            let r = rail_item(i);
            let on = self.page as usize == i;
            if on {
                p.round(r, R12, Color::Key, Color::Panel);
                p.fill(Rect::new(r.x, r.y + 12, 4, r.h - 24), Color::Accent);
            }
            let bg = if on { Color::Key } else { Color::Panel };
            p.label(&BODY, Rect::new(r.x + 20, r.y, r.w - 24, r.h), Align::Left, name.chars(), if on { Color::Text } else { Color::Dim }, bg);
            self.ring(p, Focus::Rail(i), r);
        }
        p.label(&BODY, Rect::new(EXIT.x + 20, EXIT.y, EXIT.w - 24, EXIT.h), Align::Left, self.words.exit.chars(), Color::Dim, Color::Panel);
        self.ring(p, Focus::Rail(PAGES), EXIT);
    }

    fn paint_chips(&self, p: &mut Painter) {
        for (i, (r, g)) in self.chips().into_iter().zip(&self.groups).enumerate() {
            let on = i == self.group;
            let (face, ink) = if on { (Color::Accent, Color::OnAccent) } else { (Color::Key, Color::Text) };
            p.round(r, R20, face, Color::Screen);
            p.label(&SMALL, r, Align::Center, g.chars(), ink, face);
        }
    }

    fn paint_field(&self, p: &mut Painter) {
        p.round(FIELD, R16, Color::Key, Color::Screen);
        let inner = Rect::new(FIELD.x + 20, FIELD.y, FIELD.w - 40, FIELD.h);
        if self.query.is_empty() {
            p.label(&BODY, inner, Align::Left, self.words.search_hint.chars(), Color::Dim, Color::Key);
        } else {
            // Se è lunga si vede la fine, dove si scrive.
            let mut from = 0;
            let chars: Vec<char> = self.query.chars().collect();
            while from < chars.len() && BODY.width(chars[from..].iter().copied()) > inner.w - 12 {
                from += 1;
            }
            let tail = chars[from..].iter().copied().chain(if self.typing { Some('|') } else { None });
            p.label(&BODY, inner, Align::Left, tail, Color::Text, Color::Key);
        }
        p.round(GO, R16, Color::Accent, Color::Screen);
        p.label(&BODY, GO, Align::Center, self.words.go.chars(), Color::OnAccent, Color::Accent);
    }

    fn paint_grid(&self, p: &mut Painter) {
        let mut q = p.clipped(GRID);
        let first = (self.scroll / CELL_H).max(0) as usize * COLUMNS;
        let last = ((self.scroll + H) / CELL_H + 1) as usize * COLUMNS;
        for i in first..last.min(self.grid.len()) {
            let r = self.cell(i);
            self.paint_cell(&mut q, i, r);
        }
    }

    fn paint_cell(&self, p: &mut Painter, i: usize, r: Rect) {
        let v = &self.grid[i];
        match self.thumb(&v.id) {
            Some(pic) if pic.width > 0 => picture(p, pic, r, 12),
            _ => p.round(r, R12, Color::Panel, Color::Screen),
        }
        badge(p, r, v, self.words);
        self.ring(p, Focus::Cell(i), r);
        p.label(&BODY, Rect::new(r.x, r.bottom() + 6, r.w, 30), Align::Left, v.title.chars(), Color::Text, Color::Screen);
        p.label(&SMALL, Rect::new(r.x, r.bottom() + 38, r.w, 24), Align::Left, v.channel.chars(), Color::Dim, Color::Screen);
        let info = self.info(v, false);
        p.label(&SMALL, Rect::new(r.x, r.bottom() + 62, r.w, 24), Align::Left, info.chars(), Color::Dim, Color::Screen);
    }

    /// "2 giorni fa · 41.000 visualizzazioni", con quello che si sa.
    pub fn info(&self, v: &Video, long: bool) -> String {
        let mut s = String::new();
        let english = self.lang != Lang::It;
        if let Some(when) = v.when.filter(|_| self.now > 0) {
            s.push_str(&rusty_tube::watch::ago(self.now, when, english));
        } else {
            s.push_str(&v.age);
        }
        if let Some(n) = v.views {
            if !s.is_empty() {
                s.push_str(" · ");
            }
            thousands(n, english, &mut s);
            s.push(' ');
            s.push_str(self.words.views);
        }
        if long && let Some(l) = v.length {
            if !s.is_empty() {
                s.push_str(" · ");
            }
            length(l, &mut s);
        }
        s
    }

    fn paint_channels(&self, p: &mut Painter) {
        let mut q = p.clipped(Rect::new(ROWS.x - 8, ROWS.y - 8, ROWS.w + 16, H - ROWS.y + 8));
        for (i, c) in self.channels.iter().enumerate() {
            let y = ROWS.y + i as i32 * ROW - self.scroll;
            if y + ROW < ROWS.y - 8 || y > H {
                continue;
            }
            let row = Rect::new(ROWS.x, y + 4, ROWS.w, ROW - 8);
            q.round(row, R12, Color::Panel, Color::Screen);
            avatar(&mut q, (row.x + 30, row.y + row.h / 2, 20), &c.name, Color::Panel);
            q.label(&BODY, Rect::new(row.x + 64, row.y, 360, row.h), Align::Left, c.name.chars(), Color::Text, Color::Panel);
            let g = group_chip(y);
            q.round(g, R16, Color::Key, Color::Panel);
            let label = if c.group.is_empty() { self.words.no_group } else { &c.group };
            q.label(&SMALL, g, Align::Center, label.chars(), if c.group.is_empty() { Color::Dim } else { Color::Text }, Color::Key);
            let u = unfollow(y);
            q.round(u, R16, Color::Key, Color::Panel);
            q.label(&SMALL, u, Align::Center, self.words.unfollow.chars(), Color::Text, Color::Key);
            self.ring(&mut q, Focus::Row(i), row);
        }
    }

    fn paint_open(&self, p: &mut Painter, o: &Open) {
        match &o.big {
            Some(pic) => picture(p, pic, BIG, 16),
            None => match self.thumb(&o.video.id) {
                Some(pic) => picture(p, pic, BIG, 16),
                None => p.round(BIG, R16, Color::Panel, Color::Screen),
            },
        }
        // Il tasto "guarda" in mezzo alla miniatura.
        let (cx, cy) = (BIG.x + BIG.w / 2, BIG.y + BIG.h / 2);
        disc(p, (cx, cy, 40), 0);
        let ink = p.theme().color(Color::Text);
        for dy in -20i32..=20 {
            let w = (20 - dy.abs()) * 34 / 20;
            p.paint(Rect::new(cx - 12, cy + dy, w, 1), ink);
        }
        p.label(&TITLE, Rect::new(BIG.x, 320, BIG.w, 40), Align::Left, o.video.title.chars(), Color::Text, Color::Screen);
        let info = self.info(&o.video, true);
        p.label(&SMALL, Rect::new(BIG.x, 360, BIG.w, 28), Align::Left, info.chars(), Color::Dim, Color::Screen);
        p.round(DESC, R16, Color::Panel, Color::Screen);
        let text = if o.description.is_empty() { &o.video.snippet } else { &o.description };
        for (i, line) in wrap(text, DESC.w - 40).into_iter().take(5).enumerate() {
            p.label(&SMALL, Rect::new(DESC.x + 20, DESC.y + 16 + i as i32 * 30, DESC.w - 40, 30), Align::Left, line.chars(), Color::Dim, Color::Panel);
        }
        p.round(SIDE, R16, Color::Panel, Color::Screen);
        avatar(p, (SIDE.x + 44, SIDE.y + 44, 24), &o.video.channel, Color::Panel);
        let name = wrap(&o.video.channel, SIDE.w - 96);
        for (i, line) in name.iter().take(2).enumerate() {
            p.label(&BODY, Rect::new(SIDE.x + 80, SIDE.y + 18 + i as i32 * 26, SIDE.w - 96, 26), Align::Left, line.chars(), Color::Text, Color::Panel);
        }
        let w = self.words;
        let labels = [
            if o.followed { w.following } else { w.follow },
            w.watch,
            w.to_tv,
            if o.later { w.in_later } else { w.later },
            if o.favorite { w.in_favorites } else { w.favorite },
        ];
        let on = [o.followed, false, false, o.later, o.favorite];
        let accent = p.theme().color(Color::Accent);
        for (i, l) in labels.iter().enumerate() {
            let r = button(i);
            let primary = i == 1;
            let (face, ink) = if primary { (Color::Accent, Color::OnAccent) } else { (Color::Key, Color::Text) };
            p.round(r, R12, face, Color::Panel);
            p.label(&BODY, r, Align::Center, l.chars(), ink, face);
            // Acceso: un punto arancione a sinistra.
            if on[i] {
                disc(p, (r.x + 22, r.y + r.h / 2, 7), accent);
            }
            self.ring(p, Focus::Button(i), r);
        }
        if let Some(n) = &o.note {
            for (i, line) in wrap(n, SIDE.w - 40).into_iter().take(3).enumerate() {
                p.label(&SMALL, Rect::new(SIDE.x + 20, 488 + i as i32 * 28, SIDE.w - 40, 28), Align::Left, line.chars(), Color::Dim, Color::Panel);
            }
        }
    }
}

/// "12:05" o "1:02:03".
pub fn length(s: u32, out: &mut String) {
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        let _ = write!(out, "{h}:{m:02}:{s:02}");
    } else {
        let _ = write!(out, "{m}:{s:02}");
    }
}

/// "1.234.567" in italiano, "1,234,567" in inglese.
pub fn thousands(n: u64, english: bool, out: &mut String) {
    let digits = alloc::format!("{n}");
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(if english { ',' } else { '.' });
        }
        out.push(c);
    }
}

/// Il testo spezzato in righe larghe al massimo `w`, a parole; gli a capo restano.
pub fn wrap(text: &str, w: i32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ').filter(|w| !w.is_empty()) {
            let wider = if line.is_empty() { SMALL.width(word.chars()) } else { SMALL.width(line.chars().chain([' ']).chain(word.chars())) };
            if wider > w && !line.is_empty() {
                lines.push(core::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines
}

/// La durata in basso a destra della miniatura.
fn badge(p: &mut Painter, r: Rect, v: &Video, w: &Words) {
    let mut s = String::new();
    match v.length {
        Some(l) => length(l, &mut s),
        None if v.age.is_empty() && v.when.is_none() => s.push_str(w.live),
        None => return,
    }
    let tw = SMALL.width(s.chars()) + 14;
    let b = Rect::new(r.right() - tw - 8, r.bottom() - 30, tw, 22);
    p.paint(b, 0);
    let (ink, black) = (p.theme().color(Color::Text), 0);
    let ramp = rusty_ui::theme::blend(black, ink);
    let base = b.y + (b.h + SMALL.cap) / 2;
    let mut x = b.x + 7;
    for c in s.chars() {
        let g = SMALL.glyph(c);
        p.mask(&SMALL.bits[g.at as usize..], Rect::new(x + g.dx as i32, base + g.dy as i32, g.w as i32, g.h as i32), &ramp);
        x += g.advance as i32;
    }
}

/// Un cerchio pieno.
pub fn disc(p: &mut Painter, (cx, cy, r): (i32, i32, i32), color: u16) {
    for dy in -r..=r {
        let mut dx = 0;
        while (dx + 1) * (dx + 1) + dy * dy <= r * r {
            dx += 1;
        }
        p.paint(Rect::new(cx - dx, cy + dy, 2 * dx + 1, 1), color);
    }
}

/// Il canale non dà la sua immagine nei feed: un cerchio col colore del nome e l'iniziale.
fn avatar(p: &mut Painter, (cx, cy, r): (i32, i32, i32), name: &str, under: Color) {
    let _ = under;
    const COLORS: [u32; 8] = [0x5AA0FF, 0x7BC86C, 0xF2B544, 0xE8501A, 0xB07CF0, 0x4CC3C9, 0xF07CA8, 0xA9B8D8];
    let h = name.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    let color = rgb(COLORS[h as usize % COLORS.len()]);
    disc(p, (cx, cy, r), color);
    let first: String = name.chars().filter(|c| c.is_alphanumeric()).take(1).flat_map(char::to_uppercase).collect();
    let ramp = rusty_ui::theme::blend(color, rgb(0x101010));
    let base = cy + BODY.cap / 2;
    let x = cx - BODY.width(first.chars()) / 2;
    let mut pen = x;
    for c in first.chars() {
        let g = BODY.glyph(c);
        p.mask(&BODY.bits[g.at as usize..], Rect::new(pen + g.dx as i32, base + g.dy as i32, g.w as i32, g.h as i32), &ramp);
        pen += g.advance as i32;
    }
}

/// Un anello largo 3 pixel, con gli angoli smussati.
fn ring(p: &mut Painter, r: Rect, color: u16) {
    let t = 3;
    let c = 6;
    p.paint(Rect::new(r.x + c, r.y, r.w - 2 * c, t), color);
    p.paint(Rect::new(r.x + c, r.bottom() - t, r.w - 2 * c, t), color);
    p.paint(Rect::new(r.x, r.y + c, t, r.h - 2 * c), color);
    p.paint(Rect::new(r.right() - t, r.y + c, t, r.h - 2 * c), color);
    for k in 0..c {
        // L'angolo: una diagonale spessa.
        let d = c - k;
        for (x, y) in [(r.x + k, r.y + d - 1), (r.right() - 1 - k, r.y + d - 1), (r.x + k, r.bottom() - d), (r.right() - 1 - k, r.bottom() - d)] {
            p.paint(Rect::new(x, y, 1, 1), color);
            p.paint(Rect::new(x + if x < r.x + c { 1 } else { -1 }, y, 1, 1), color);
            p.paint(Rect::new(x, y + if y < r.y + c { 1 } else { -1 }, 1, 1), color);
        }
    }
}

/// Un'immagine stirata su `r`, con gli angoli arrotondati di raggio `radius`.
pub fn picture(p: &mut Painter, pic: &Picture, r: Rect, radius: i32) {
    if pic.width == 0 || pic.height == 0 {
        return;
    }
    let step_x = ((pic.width as u32) << 16) / r.w as u32;
    let rad = radius as f32;
    p.rows(r, |y, x0, px| {
        let v = y - r.y;
        let sy = ((v as usize * pic.height) / r.h as usize).min(pic.height - 1);
        let src = &pic.pixels[sy * pic.width..][..pic.width];
        let mut u = (x0 - r.x) as u32 * step_x;
        let near_top = v < radius;
        let near_bottom = r.h - 1 - v < radius;
        for (k, out) in px.iter_mut().enumerate() {
            let s = src[((u >> 16) as usize).min(pic.width - 1)];
            u += step_x;
            if near_top || near_bottom {
                let x = x0 + k as i32 - r.x;
                let cx = if x < radius { radius as f32 - 0.5 } else if r.w - 1 - x < radius { (r.w - radius) as f32 - 0.5 } else { -1.0 };
                if cx >= 0.0 {
                    let cy = if near_top { radius as f32 - 0.5 } else { (r.h - radius) as f32 - 0.5 };
                    let (dx, dy) = (x as f32 - cx, v as f32 - cy);
                    let d = libm::sqrtf(dx * dx + dy * dy);
                    let cover = (rad - d + 0.5).clamp(0.0, 1.0);
                    *out = mix(*out, s, (cover * 15.0 + 0.5) as u16);
                    continue;
                }
            }
            *out = s;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn numeri_e_righe() {
        let mut s = String::new();
        length(3723, &mut s);
        s.push(' ');
        length(61, &mut s);
        assert_eq!(s, "1:02:03 1:01");
        let mut s = String::new();
        thousands(1_234_567, false, &mut s);
        s.push(' ');
        thousands(999, true, &mut s);
        assert_eq!(s, "1.234.567 999");
        let lines = wrap("uno due tre quattro cinque sei sette otto nove dieci\nundici", 120);
        assert!(lines.len() > 2 && lines.last().unwrap() == "undici");
    }

    #[test]
    fn griglia() {
        let mut f = Face::new(Lang::It);
        f.grid = vec![Video::default(); 10];
        assert_eq!(f.cell_at(GRID_X + 10, GRID_Y + 10), Some(0));
        assert_eq!(f.cell_at(GRID_X + CELL_W + 10, GRID_Y + CELL_H + 10), Some(4));
        assert_eq!(f.cell_at(GRID_X + THUMB_W + 8, GRID_Y + 10), None);
        f.show_cell(9);
        assert!(f.scroll > 0 && f.cell(9).bottom() <= H);
        assert_eq!(f.cell_at(f.cell(9).x + 5, f.cell(9).y + 5), Some(9));
        f.show_cell(0);
        assert_eq!(f.scroll, 0);
    }

    /// `RUSTY_FOTO=<cartella>` scrive le schermate in PPM, per guardarle.
    #[test]
    fn foto() {
        let Ok(dir) = std::env::var("RUSTY_FOTO") else { return };
        let pic = |seed: u32| {
            let mut px = vec![0u16; 64 * 36];
            for (i, p) in px.iter_mut().enumerate() {
                let (x, y) = ((i % 64) as u32, (i / 64) as u32);
                *p = rgb(((seed * 40 + x * 2) & 0xFF) << 16 | ((seed * 90 + y * 4) & 0xFF) << 8 | 0x60);
            }
            Picture { width: 64, height: 36, pixels: px, full: (64, 36) }
        };
        let v = |i: u32, t: &str, c: &str| Video {
            id: alloc::format!("V{i}"),
            title: t.into(),
            channel: c.into(),
            views: Some(41_000 + i as u64 * 1234),
            length: Some(300 + i * 77),
            when: Some(1_766_000_000 - i as i64 * 40_000),
            ..Video::default()
        };
        let mut f = Face::new(Lang::It);
        f.now = 1_766_100_000;
        f.groups = vec!["Tutti".into(), "Scienza".into(), "Musica".into(), "Cucina".into()];
        f.grid = vec![
            v(1, "Come funziona un microcontrollore", "Laboratorio Elettrico"),
            v(2, "Pane in dieci minuti", "Cucina Facile"),
            v(3, "Il suono dei chip a 8 bit spiegato bene, con esempi", "Musica e Macchine"),
            v(4, "Le stelle di dicembre", "Cielo Aperto"),
            v(5, "Saldare senza paura", "Laboratorio Elettrico"),
            v(6, "Una città in miniatura", "Piccoli Mondi"),
        ];
        f.thumbs = (1..=5).map(|i| (alloc::format!("V{i}"), pic(i))).collect();
        f.focus = Some(Focus::Cell(0));
        shot(&f, &dir, "tube-feed.ppm");
        f.page = Page::Search;
        f.query = "chip a 8 bit".into();
        f.typing = true;
        f.focus = None;
        shot(&f, &dir, "tube-search.ppm");
        f.typing = false;
        f.page = Page::Channels;
        f.channels = vec![
            ChannelRow { name: "Laboratorio Elettrico".into(), group: "Scienza".into() },
            ChannelRow { name: "Cucina Facile".into(), group: String::new() },
        ];
        shot(&f, &dir, "tube-channels.ppm");
        f.page = Page::Feed;
        f.open = Some(Open {
            video: f.grid[0].clone(),
            description: "Dentro un chip: memoria, registri, il clock che batte il tempo. Costruiamo insieme un piccolo circuito e lo programmiamo passo per passo.".into(),
            followed: true,
            later: false,
            favorite: true,
            big: Some(pic(1)),
            note: None,
        });
        f.focus = Some(Focus::Button(1));
        shot(&f, &dir, "tube-video.ppm");
    }

    fn shot(f: &Face, dir: &str, name: &str) {
        let mut buf = vec![0u16; (W * H) as usize];
        f.paint(&mut Painter::new(&mut buf, W as usize, 0, &rusty_ui::theme::DARK));
        let mut out = alloc::format!("P6\n{W} {H}\n255\n").into_bytes();
        for p in buf {
            out.extend([((p >> 11) << 3) as u8, (((p >> 5) & 63) << 2) as u8, ((p & 31) << 3) as u8]);
        }
        std::fs::write(std::path::Path::new(dir).join(name), out).unwrap();
    }
}

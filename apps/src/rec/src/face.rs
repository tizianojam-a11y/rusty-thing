//! Le schermate del Registratore: registrare (con l'elenco della cartella), modificare un suono, scegliere la cartella.
//! Solo disegno e tocchi: i file e il suono li muove `lib.rs`.

use alloc::{string::String, vec::Vec};
use core::fmt::Write;
use rusty_ui::{
    Align, Painter, R12, R16, Rect,
    font::{BODY, SMALL, TITLE},
    theme::{Color, mix},
};

pub const W: i32 = 1024;
pub const H: i32 = 600;

pub const BACK: Rect = Rect::new(8, 12, 72, 64);
pub const FOLDER: Rect = Rect::new(560, 20, 436, 48);
pub const LEFT: Rect = Rect::new(28, 92, 572, 480);
pub const RIGHT: Rect = Rect::new(624, 92, 372, 480);
/// Il tasto per registrare: un cerchio.
pub const RECORD: (i32, i32, i32) = (LEFT.x + 70, LEFT.y + 420, 38);
pub const LIVE: Rect = Rect::new(LEFT.x + 32, LEFT.y + 208, LEFT.w - 64, 100);
pub const METER: Rect = Rect::new(LEFT.x + 32, LEFT.y + 328, LEFT.w - 64, 20);
pub const ROW: i32 = 64;
pub const ROWS: Rect = Rect::new(RIGHT.x + 24, RIGHT.y + 52, RIGHT.w - 48, 6 * ROW);

pub const WAVE: Rect = Rect::new(52, 190, 920, 150);
pub const WAVE_PANEL: Rect = Rect::new(28, 164, 968, 236);
pub const PLAY: Rect = Rect::new(28, 430, 170, 64);
pub const NORMALIZE: Rect = Rect::new(214, 430, 170, 64);
pub const RESET: Rect = Rect::new(400, 430, 170, 64);
pub const DELETE: Rect = Rect::new(28, 520, 170, 64);
pub const COPY: Rect = Rect::new(600, 520, 190, 64);
pub const REPLACE: Rect = Rect::new(806, 520, 190, 64);

pub const UP: Rect = Rect::new(28, 92, 200, 64);
pub const HERE: Rect = Rect::new(776, 520, 220, 64);
pub const SUBS: Rect = Rect::new(28, 176, 968, 5 * ROW);

/// Le parole, in italiano e in inglese.
pub struct Words {
    pub title: &'static str,
    pub folder: &'static str,
    pub ready: &'static str,
    pub recording: &'static str,
    pub starting: &'static str,
    pub saving: &'static str,
    pub record: &'static str,
    pub stop: &'static str,
    pub here: &'static str,
    pub empty: &'static str,
    pub level: &'static str,
    pub play: &'static str,
    pub pause: &'static str,
    pub normalize: &'static str,
    pub reset: &'static str,
    pub delete: &'static str,
    pub sure: &'static str,
    pub copy: &'static str,
    pub replace: &'static str,
    pub keep: &'static str,
    pub raise: &'static str,
    pub reading: &'static str,
    pub working: &'static str,
    pub up: &'static str,
    pub choose: &'static str,
    pub no_folders: &'static str,
    pub failed: &'static str,
    pub no_mic: &'static str,
    pub take: &'static str,
}

pub const WORDS: [Words; 2] = [
    Words {
        title: "Registratore",
        folder: "Cartella",
        ready: "Pronto",
        recording: "In registrazione",
        starting: "Il microfono si accende…",
        saving: "Si salva…",
        record: "Registra",
        stop: "Ferma e salva",
        here: "In questa cartella",
        empty: "Ancora nessuna registrazione",
        level: "livello",
        play: "Ascolta",
        pause: "Ferma",
        normalize: "Normalizza",
        reset: "Tutto",
        delete: "Elimina",
        sure: "Sicuro?",
        copy: "Salva copia",
        replace: "Sostituisci",
        keep: "tieni",
        raise: "alza a -1 dB",
        reading: "Si legge…",
        working: "Si scrive…",
        up: "‹  Su",
        choose: "Scegli qui",
        no_folders: "Nessuna cartella qui dentro",
        failed: "Non è andata: riprova",
        no_mic: "Il microfono non risponde",
        take: "Registrazione",
    },
    Words {
        title: "Recorder",
        folder: "Folder",
        ready: "Ready",
        recording: "Recording",
        starting: "The microphone is starting…",
        saving: "Saving…",
        record: "Record",
        stop: "Stop and save",
        here: "In this folder",
        empty: "No recordings yet",
        level: "level",
        play: "Play",
        pause: "Stop",
        normalize: "Normalize",
        reset: "All",
        delete: "Delete",
        sure: "Sure?",
        copy: "Save a copy",
        replace: "Replace",
        keep: "keep",
        raise: "raise to -1 dB",
        reading: "Reading…",
        working: "Writing…",
        up: "‹  Up",
        choose: "Choose this",
        no_folders: "No folders in here",
        failed: "It did not work: try again",
        no_mic: "The microphone does not answer",
        take: "Recording",
    },
];

/// Che cosa si vede.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Main,
    Edit,
    Folder,
}

/// Ciò che serve per disegnare: lo prepara `lib.rs` a ogni quadro che cambia.
pub struct Face {
    pub words: &'static Words,
    pub screen: Screen,
    pub folder: String,
    /// Le registrazioni della cartella: nome senza `.wav`, millesimi, byte.
    pub list: Vec<(String, u64, u64)>,
    pub scroll: usize,
    pub state: &'static str,
    pub recording: bool,
    pub millis: u64,
    /// Gli ultimi picchi, da 0 a 32768, il più nuovo in fondo.
    pub live: Vec<u16>,
    pub level: u16,
    pub message: Option<&'static str>,
    // Modifica.
    pub name: String,
    pub info: String,
    pub wave: Vec<u16>,
    /// Inizio e fine del pezzo tenuto, e il punto che si sente, in parti di 10000.
    pub from: u32,
    pub to: u32,
    pub head: Option<u32>,
    pub total_ms: u64,
    pub playing: bool,
    pub normalize: bool,
    pub gain_db: Option<f32>,
    pub sure: bool,
    pub busy: Option<u32>,
    // Cartella.
    pub pick: String,
    pub subs: Vec<String>,
}

/// `mm:ss,d`.
pub fn clock(ms: u64, out: &mut String) {
    let _ = write!(out, "{:02}:{:02},{}", ms / 60_000, ms / 1000 % 60, ms / 100 % 10);
}

/// `m:ss`.
pub fn short(ms: u64, out: &mut String) {
    let _ = write!(out, "{}:{:02}", ms / 60_000, ms / 1000 % 60);
}

/// Dove sta nella riga dell'onda una parte di 10000.
pub fn at(part: u32) -> i32 {
    WAVE.x + (part as i64 * WAVE.w as i64 / 10_000) as i32
}

/// La parte di 10000 sotto il dito.
pub fn part(x: i32) -> u32 {
    (((x - WAVE.x).clamp(0, WAVE.w) as i64 * 10_000) / WAVE.w as i64) as u32
}

pub fn near(x: i32, y: i32, (cx, cy, r): (i32, i32, i32)) -> bool {
    (x - cx) * (x - cx) + (y - cy) * (y - cy) <= (r + 12) * (r + 12)
}

/// Un cerchio pieno, riga per riga.
fn disc(p: &mut Painter, (cx, cy, r): (i32, i32, i32), color: u16) {
    for dy in -r..=r {
        let mut dx = 0;
        while (dx + 1) * (dx + 1) + dy * dy <= r * r {
            dx += 1;
        }
        p.paint(Rect::new(cx - dx, cy + dy, 2 * dx + 1, 1), color);
    }
}

fn button(p: &mut Painter, r: Rect, label: &str, primary: bool, under: Color) {
    let (face, ink) = if primary { (Color::Accent, Color::OnAccent) } else { (Color::Key, Color::Text) };
    p.round(r, R12, face, under);
    p.label(&BODY, r, Align::Center, label.chars(), ink, face);
}

/// Le barre di un'onda: un picco per colonna, specchiato sopra e sotto la metà.
fn bars(p: &mut Painter, r: Rect, peaks: &[u16], color: impl Fn(usize) -> u16) {
    if peaks.is_empty() {
        return;
    }
    let step = (r.w / peaks.len() as i32).max(1);
    let mid = r.y + r.h / 2;
    for (i, &v) in peaks.iter().enumerate() {
        // Radice: i suoni bassi si vedono, quelli forti non escono.
        let a = ((rusty_math::sqrtf(v as f32 / 32768.0) * (r.h / 2) as f32) as i32).clamp(1, r.h / 2);
        let w = if step > 2 { step - 1 } else { step };
        p.paint(Rect::new(r.x + i as i32 * step, mid - a, w, 2 * a), color(i));
    }
}

impl Face {
    pub fn paint(&self, p: &mut Painter) {
        p.fill(Rect::new(0, 0, W, H), Color::Screen);
        p.label(&TITLE, Rect::new(BACK.x + 12, BACK.y, 48, BACK.h), Align::Left, "‹".chars(), Color::Text, Color::Screen);
        p.label(&TITLE, Rect::new(80, 16, 460, 56), Align::Left, self.words.title.chars(), Color::Text, Color::Screen);
        match self.screen {
            Screen::Main => self.paint_main(p),
            Screen::Edit => self.paint_edit(p),
            Screen::Folder => self.paint_folder(p),
        }
    }

    fn paint_folder_pill(&self, p: &mut Painter, path: &str) {
        p.round(FOLDER, R16, Color::Panel, Color::Screen);
        let mut s = String::new();
        let _ = write!(s, "{}:  {}", self.words.folder, shown(path));
        p.label(&SMALL, Rect::new(FOLDER.x + 20, FOLDER.y, FOLDER.w - 40, FOLDER.h), Align::Left, s.chars(), Color::Dim, Color::Panel);
    }

    fn paint_main(&self, p: &mut Painter) {
        let t = p.theme();
        let [panel, accent, lit, key, dim] = [Color::Panel, Color::Accent, Color::AccentPressed, Color::Key, Color::Dim].map(|c| t.color(c));
        self.paint_folder_pill(p, &self.folder);
        p.round(LEFT, R16, Color::Panel, Color::Screen);
        let ink = if self.recording { Color::Accent } else { Color::Dim };
        p.label(&BODY, Rect::new(LEFT.x + 32, LEFT.y + 16, LEFT.w - 64, 40), Align::Left, self.message.unwrap_or(self.state).chars(), ink, Color::Panel);
        let mut s = String::new();
        clock(self.millis, &mut s);
        // Il tempo, grande: le cifre di TITLE ingrandite non servono, basta lo spazio.
        p.label(&TITLE, Rect::new(LEFT.x + 32, LEFT.y + 72, LEFT.w - 64, 110), Align::Left, s.chars(), Color::Text, Color::Panel);
        bars(p, LIVE, &self.live, |_| if self.recording { lit } else { mix(panel, dim, 6) });
        // Il livello: trenta lucine, verdi, gialle, rosse.
        let lit_n = (rusty_math::sqrtf(self.level as f32 / 32768.0) * 30.0) as i32;
        for i in 0..30 {
            let c = match i {
                _ if i >= lit_n => mix(panel, key, 15),
                0..18 => rusty_ui::theme::rgb(0x6ED278),
                18..25 => rusty_ui::theme::rgb(0xF0C83C),
                _ => accent,
            };
            p.paint(Rect::new(METER.x + i * (METER.w / 30), METER.y, METER.w / 30 - 5, METER.h), c);
        }
        p.label(&SMALL, Rect::new(METER.x, METER.bottom() + 2, 200, 28), Align::Left, self.words.level.chars(), Color::Dim, Color::Panel);
        disc(p, RECORD, accent);
        disc(p, (RECORD.0, RECORD.1, RECORD.2 - 4), mix(panel, accent, 4));
        if self.recording {
            p.paint(Rect::new(RECORD.0 - 15, RECORD.1 - 15, 30, 30), accent);
        } else {
            disc(p, (RECORD.0, RECORD.1, 16), accent);
        }
        let label = if self.recording { self.words.stop } else { self.words.record };
        p.label(&BODY, Rect::new(RECORD.0 + 56, RECORD.1 - 24, 360, 48), Align::Left, label.chars(), Color::Text, Color::Panel);

        p.round(RIGHT, R16, Color::Panel, Color::Screen);
        p.label(&SMALL, Rect::new(ROWS.x, RIGHT.y + 10, ROWS.w, 36), Align::Left, self.words.here.chars(), Color::Dim, Color::Panel);
        if self.list.is_empty() {
            p.label(&SMALL, Rect::new(ROWS.x, ROWS.y + 16, ROWS.w, 36), Align::Left, self.words.empty.chars(), Color::Dim, Color::Panel);
        }
        for (k, (name, ms, _)) in self.list.iter().skip(self.scroll).take(6).enumerate() {
            let y = ROWS.y + k as i32 * ROW;
            p.fill(Rect::new(ROWS.x, y, ROWS.w, 1), Color::Line);
            p.label(&BODY, Rect::new(ROWS.x, y + 8, ROWS.w - 76, 48), Align::Left, name.chars(), Color::Text, Color::Panel);
            let mut s = String::new();
            short(*ms, &mut s);
            p.label(&SMALL, Rect::new(ROWS.right() - 72, y + 8, 72, 48), Align::Right, s.chars(), Color::Dim, Color::Panel);
        }
    }

    fn paint_edit(&self, p: &mut Painter) {
        let t = p.theme();
        let [panel, lit, accent, text] = [Color::Panel, Color::AccentPressed, Color::Accent, Color::Text].map(|c| t.color(c));
        self.paint_folder_pill(p, &self.folder);
        p.label(&TITLE, Rect::new(28, 80, 900, 48), Align::Left, self.name.chars(), Color::Text, Color::Screen);
        p.label(&SMALL, Rect::new(28, 124, 900, 32), Align::Left, self.info.chars(), Color::Dim, Color::Screen);
        p.round(WAVE_PANEL, R16, Color::Panel, Color::Screen);
        if self.wave.is_empty() {
            p.label(&BODY, WAVE, Align::Center, self.words.reading.chars(), Color::Dim, Color::Panel);
        } else {
            let n = self.wave.len() as u32;
            let (a, b) = (self.from * n / 10_000, self.to * n / 10_000);
            bars(p, WAVE, &self.wave, |i| if (a..=b).contains(&(i as u32)) { lit } else { mix(panel, text, 4) });
            for x in [at(self.from), at(self.to)] {
                p.paint(Rect::new(x - 1, WAVE.y - 10, 3, WAVE.h + 20), text);
                p.round(Rect::new(x - 16, WAVE.bottom() + 10, 32, 30), R12, Color::Text, Color::Panel);
            }
            if let Some(h) = self.head {
                p.paint(Rect::new(at(h) - 1, WAVE.y, 2, WAVE.h), accent);
            }
            let row = WAVE.bottom() + 44;
            let ms = |part: u32| self.total_ms * part as u64 / 10_000;
            let mut s = String::new();
            clock(ms(self.from), &mut s);
            p.label(&SMALL, Rect::new(WAVE.x, row, 200, 28), Align::Left, s.chars(), Color::Text, Color::Panel);
            s.clear();
            clock(ms(self.to), &mut s);
            p.label(&SMALL, Rect::new(WAVE.right() - 200, row, 200, 28), Align::Right, s.chars(), Color::Text, Color::Panel);
            s.clear();
            let _ = write!(s, "{} ", self.words.keep);
            clock(ms(self.to) - ms(self.from), &mut s);
            p.label(&SMALL, Rect::new(WAVE.x + 300, row, WAVE.w - 600, 28), Align::Center, s.chars(), Color::AccentPressed, Color::Panel);
        }
        button(p, PLAY, if self.playing { self.words.pause } else { self.words.play }, false, Color::Screen);
        button(p, NORMALIZE, self.words.normalize, self.normalize, Color::Screen);
        button(p, RESET, self.words.reset, false, Color::Screen);
        let mut s = String::new();
        match (self.busy, self.message, self.gain_db) {
            (Some(k), _, _) => {
                let _ = write!(s, "{} {}%", self.words.working, k / 10);
            }
            (None, Some(m), _) => s.push_str(m),
            (None, None, Some(db)) if self.normalize => {
                let _ = write!(s, "{}: {:+.1} dB", self.words.raise, db);
            }
            _ => {}
        }
        p.label(&SMALL, Rect::new(590, 446, 400, 32), Align::Left, s.chars(), Color::Dim, Color::Screen);
        button(p, DELETE, if self.sure { self.words.sure } else { self.words.delete }, false, Color::Screen);
        button(p, COPY, self.words.copy, true, Color::Screen);
        button(p, REPLACE, self.words.replace, false, Color::Screen);
    }

    fn paint_folder(&self, p: &mut Painter) {
        self.paint_folder_pill(p, &self.pick);
        button(p, UP, self.words.up, false, Color::Screen);
        p.round(Rect::new(SUBS.x - 12, SUBS.y - 12, SUBS.w + 24, SUBS.h + 24), R16, Color::Panel, Color::Screen);
        if self.subs.is_empty() {
            p.label(&BODY, Rect::new(SUBS.x + 12, SUBS.y, SUBS.w, ROW), Align::Left, self.words.no_folders.chars(), Color::Dim, Color::Panel);
        }
        for (k, name) in self.subs.iter().skip(self.scroll).take(5).enumerate() {
            let y = SUBS.y + k as i32 * ROW;
            if k > 0 {
                p.fill(Rect::new(SUBS.x + 12, y, SUBS.w - 24, 1), Color::Line);
            }
            p.label(&BODY, Rect::new(SUBS.x + 12, y + 8, SUBS.w - 24, 48), Align::Left, name.chars(), Color::Text, Color::Panel);
        }
        button(p, HERE, self.words.choose, true, Color::Screen);
    }
}

/// Un percorso come lo legge una persona: senza il numero del volume.
pub fn shown(path: &str) -> &str {
    match path.split_once('/') {
        Some((_, rest)) => rest,
        None => "/",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// Le schermate in PPM, per guardarle sul PC: `RUSTY_FOTO=<cartella> cargo test -p rec foto`.
    #[test]
    fn foto() {
        let Ok(dir) = std::env::var("RUSTY_FOTO") else { return };
        let wave: Vec<u16> = (0..230).map(|i| ((libm::sinf(i as f32 / 23.0)).abs() * 20000.0) as u16 + 800).collect();
        let mut face = Face {
            words: &WORDS[0], screen: Screen::Main, folder: "1/Registrazioni".into(),
            list: vec![("Registrazione 20-12 14.03.11".into(), 84_000, 0), ("Prova voce".into(), 58_000, 0)],
            scroll: 0, state: WORDS[0].recording, recording: true, millis: 12_400, live: wave[..200].to_vec(), level: 9000,
            message: None, name: "Prova voce".into(), info: "0:58 · 48 kHz mono · 5.6 MB".into(), wave,
            from: 1800, to: 7400, head: Some(4100), total_ms: 58_000, playing: true, normalize: true, gain_db: Some(7.8),
            sure: false, busy: None, pick: "1/rusty-prova".into(), subs: vec!["Registrazioni".into()],
        };
        for (screen, name) in [(Screen::Main, "main"), (Screen::Edit, "edit"), (Screen::Folder, "folder")] {
            face.screen = screen;
            let mut fb = vec![0u16; (W * H) as usize];
            face.paint(&mut Painter::new(&mut fb, W as usize, 0, &rusty_ui::theme::DARK));
            let mut out = std::format!("P6 {W} {H} 255\n").into_bytes();
            for px in fb {
                out.extend([(px >> 11) << 3, (px >> 5 & 63) << 2, (px & 31) << 3].map(|c| c as u8));
            }
            std::fs::write(std::format!("{dir}/rec-{name}.ppm"), out).unwrap();
        }
    }

    #[test]
    fn times_and_parts() {
        let mut s = String::new();
        clock(72_450, &mut s);
        assert_eq!(s, "01:12,4");
        s.clear();
        short(192_000, &mut s);
        assert_eq!(s, "3:12");
        assert_eq!((part(WAVE.x - 50), part(WAVE.right() + 9)), (0, 10_000));
        assert_eq!(part(at(2500)), 2500);
        assert_eq!((shown("1/rusty-prova/Registrazioni"), shown("1")), ("rusty-prova/Registrazioni", "/"));
    }
}

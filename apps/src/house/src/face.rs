//! Le schermate di Home Assistant, come nella proposta approvata il 2026-12-20: "Collega" con la tastiera, poi il binario a
//! sinistra (Aree, Dispositivi, Tipi, Automazioni, Scene, Server) e i riquadri al centro, e la scheda di ogni cosa coi suoi
//! comandi. Solo disegno e posizioni: rete e tocchi li muove `lib.rs`.

use alloc::{format, string::String, vec::Vec};
use rusty_house::{
    control::{Control, Dial, plain},
    words::{self, comma},
};
use rusty_ui::{
    Align, Icon, Painter, R12, R16, R20, Rect,
    font::{BODY, SMALL, TITLE},
    keyboard::Keyboard,
    strings::{Lang, Text},
    theme::{Color, rgb},
};

pub const W: i32 = 1024;
pub const H: i32 = 600;

/// Il binario e le sue voci.
const RAIL: Rect = Rect::new(16, 16, 200, 568);
pub const PAGES: usize = 6;
pub fn rail_item(i: usize) -> Rect {
    Rect::new(28, 32 + i as i32 * 70, 176, 52)
}
pub const EXIT: Rect = Rect::new(28, 516, 176, 52);

/// La testata: indietro, titolo, e a destra come va il collegamento.
pub const TOP: Rect = Rect::new(232, 16, 776, 48);
pub const BACK: Rect = Rect::new(232, 16, 64, 48);
/// I riquadri, tre per riga.
pub const GRID: Rect = Rect::new(224, 72, W - 224, H - 72);
pub const COLUMNS: usize = 3;
pub const CELL: (i32, i32) = (263, 96);
const TILE: (i32, i32) = (250, 84);
const GRID_AT: (i32, i32) = (232, 80);

/// La scheda di una cosa: a sinistra i comandi, a destra ciò che si sa.
pub const CONTROLS: Rect = Rect::new(224, 72, 496, H - 72);
pub const FACTS: Rect = Rect::new(728, 72, W - 728, H - 72);
const LEFT: Rect = Rect::new(232, 80, 480, 0);
const RIGHT: Rect = Rect::new(736, 80, 272, 0);
const FACT: i32 = 54;

/// "Collega".
pub const LEAVE: Rect = Rect::new(888, 12, 120, 44);
pub const CONNECT: Rect = Rect::new(768, 168, 240, 56);
pub const EYE: Rect = Rect::new(944, 88, 64, 56);
pub const fn field(i: usize) -> Rect {
    Rect::new(16 + i as i32 * 336, 88, 320, 56)
}
pub const FORGET: Rect = Rect::new(232, 420, 420, 60);

/// L'anello d'oro attorno a ciò che il controller ha scelto.
const RING: u16 = rgb(0xF9A03F);

static BULB: &[u8] = include_bytes!("../icons/bulb.bin");
static THERMOMETER: &[u8] = include_bytes!("../icons/thermometer.bin");
static PULSE: &[u8] = include_bytes!("../icons/pulse.bin");

pub struct Words {
    pub pages: [&'static str; PAGES],
    pub exit: &'static str,
    pub title: &'static str,
    pub fields: [&'static str; 3],
    pub hints: [&'static str; 3],
    pub code: &'static str,
    pub code_hint: &'static str,
    pub connect: &'static str,
    pub connecting: &'static str,
    pub intro: &'static str,
    pub bad_address: &'static str,
    pub no_server: &'static str,
    pub not_house: &'static str,
    pub wrong: &'static str,
    pub wrong_code: &'static str,
    pub denied: &'static str,
    pub live: &'static str,
    pub again: &'static str,
    pub loading: &'static str,
    pub empty: &'static str,
    pub no_area: &'static str,
    pub things: [&'static str; 2],
    pub on: [&'static str; 2],
    pub forget: &'static str,
    pub forget_sure: &'static str,
    pub changed: &'static str,
    pub refused: &'static str,
    pub server: [&'static str; 5],
    /// Spostare fra le aree: la parola, il riquadro del dispositivo, la scelta di seguirlo, dov'è adesso, il titolo, e il
    /// no di chi non è amministratore.
    pub area: &'static str,
    pub area_hint: &'static str,
    pub follow: &'static str,
    pub here: &'static str,
    pub move_to: &'static str,
    pub admin: &'static str,
}

pub const WORDS: [Words; 2] = [
    Words {
        pages: ["Aree", "Dispositivi", "Tipi", "Automazioni", "Scene", "Server"],
        exit: "‹  Esci",
        title: "Collega Home Assistant",
        fields: ["Indirizzo del server", "Nome utente", "Password"],
        hints: ["Il numero IP", "Quello di Home Assistant", ""],
        code: "Codice dell'accesso in due passi",
        code_hint: "Sei cifre",
        connect: "Collega",
        connecting: "Si collega…",
        intro: "La password va solo al tuo server: il tablet non la ricorda.",
        bad_address: "L'indirizzo non si legge: scrivi il numero IP del server.",
        no_server: "A quell'indirizzo non risponde nessuno.",
        not_house: "Lì risponde qualcuno, ma non è Home Assistant.",
        wrong: "Nome utente o password sbagliati.",
        wrong_code: "Codice sbagliato: riprova.",
        denied: "Il server non riconosce più il tablet: entra di nuovo.",
        live: "Dal vivo",
        again: "Si ricollega…",
        loading: "Si carica la casa…",
        empty: "Qui non c'è niente",
        no_area: "Senza area",
        things: ["cosa", "cose"],
        on: ["attiva", "attive"],
        forget: "Scollega questo tablet",
        forget_sure: "Tocca ancora per scollegare",
        changed: "Cambiato",
        refused: "Il server ha detto di no",
        server: ["Indirizzo", "Versione di Home Assistant", "Aree", "Dispositivi", "Entità"],
        area: "Area",
        area_hint: "Cambia area",
        follow: "Come il dispositivo",
        here: "Adesso qui",
        move_to: "Sposta",
        admin: "Serve un utente amministratore di Home Assistant",
    },
    Words {
        pages: ["Areas", "Devices", "Types", "Automations", "Scenes", "Server"],
        exit: "‹  Exit",
        title: "Connect Home Assistant",
        fields: ["Server address", "User name", "Password"],
        hints: ["Its IP number", "Your Home Assistant one", ""],
        code: "Two-factor code",
        code_hint: "Six digits",
        connect: "Connect",
        connecting: "Connecting…",
        intro: "The password only goes to your server: the tablet forgets it.",
        bad_address: "That address makes no sense: type its IP number.",
        no_server: "Nobody answers at that address.",
        not_house: "Something answers there, but it is not Home Assistant.",
        wrong: "Wrong user name or password.",
        wrong_code: "Wrong code: try again.",
        denied: "The server no longer knows this tablet: sign in again.",
        live: "Live",
        again: "Reconnecting…",
        loading: "Loading your home…",
        empty: "Nothing here",
        no_area: "No area",
        things: ["thing", "things"],
        on: ["active", "active"],
        forget: "Disconnect this tablet",
        forget_sure: "Tap again to disconnect",
        changed: "Changed",
        refused: "The server said no",
        server: ["Address", "Home Assistant version", "Areas", "Devices", "Entities"],
        area: "Area",
        area_hint: "Change area",
        follow: "Same as the device",
        here: "Here now",
        move_to: "Move",
        admin: "This needs a Home Assistant administrator",
    },
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Areas = 0,
    Devices = 1,
    Types = 2,
    Automations = 3,
    Scenes = 4,
    Server = 5,
}

impl Page {
    pub const ALL: [Page; PAGES] = [Page::Areas, Page::Devices, Page::Types, Page::Automations, Page::Scenes, Page::Server];
}

/// Il disegno in un riquadro.
#[derive(Clone, Copy)]
pub enum Sign {
    Icon(Icon),
    Art(&'static [u8]),
}

/// Il disegno di un tipo di entità, o di un sensore secondo che cosa misura.
pub fn sign(domain: &str, class: &str) -> Sign {
    match domain {
        "light" => Sign::Art(BULB),
        "climate" | "water_heater" => Sign::Art(THERMOMETER),
        "sensor" | "number" | "input_number" | "counter" => match class {
            "temperature" => Sign::Art(THERMOMETER),
            "battery" => Sign::Icon(Icon::Battery),
            "timestamp" => Sign::Icon(Icon::Clock),
            _ => Sign::Art(PULSE),
        },
        "binary_sensor" => Sign::Icon(match class {
            "battery" | "battery_charging" => Icon::Battery,
            "connectivity" => Icon::Wifi,
            "lock" => Icon::Lock,
            "plug" | "power" => Icon::Cable,
            _ => Icon::Eye,
        }),
        "switch" | "input_boolean" | "remote" | "fan" | "humidifier" | "siren" => Sign::Icon(Icon::Cable),
        "lock" | "alarm_control_panel" => Sign::Icon(Icon::Lock),
        "cover" | "valve" => Sign::Icon(Icon::Below),
        "media_player" => Sign::Icon(Icon::Speaker),
        "camera" | "image" => Sign::Icon(Icon::Camera),
        "scene" | "script" | "button" | "input_button" => Sign::Icon(Icon::Play),
        "automation" => Sign::Icon(Icon::Code),
        "person" | "device_tracker" => Sign::Icon(Icon::Person),
        "weather" | "sun" => Sign::Icon(Icon::Sun),
        "update" => Sign::Icon(Icon::Refresh),
        "timer" | "input_datetime" | "calendar" | "event" => Sign::Icon(Icon::Clock),
        "select" | "input_select" | "todo" => Sign::Icon(Icon::Bullets),
        "zone" => Sign::Icon(Icon::Globe),
        _ => Sign::Icon(Icon::Chip),
    }
}

pub const FOLDER: Sign = Sign::Icon(Icon::Folder);
pub const DEVICE: Sign = Sign::Icon(Icon::Chip);

/// Un riquadro: un gruppo, o un'entità.
pub struct Cell {
    pub key: String,
    pub title: String,
    pub detail: String,
    pub sign: Sign,
    pub on: bool,
    /// Non disponibile.
    pub lost: bool,
    /// L'icona fa qualcosa da sola: si vede come un tasto.
    pub taps: bool,
}

/// La cosa aperta.
#[derive(Default)]
pub struct Open {
    pub id: String,
    pub name: String,
    pub state: String,
    pub controls: Vec<Control>,
    pub facts: Vec<(String, String)>,
    /// Quanto sono scorsi i comandi e ciò che si sa.
    pub scroll: [i32; 2],
    /// Un regolatore sotto il dito, o appena lasciato: quale e a quanto, finché il server non conferma.
    pub wanted: Option<(Dial, f32)>,
    /// Il nome della sua area, se le se ne può dare una: è nel registro.
    pub area: Option<String>,
}

/// Un pezzo della colonna dei comandi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    State,
    Title(usize),
    Switch(bool),
    Dial(usize),
    Press(usize, usize),
    /// L'area, che si cambia.
    Area,
}

/// Il bottone dell'area, dentro il suo posto: largo quanto il nome.
pub fn area_button(r: Rect, name: &str) -> Rect {
    Rect::new(r.x, r.y + 34, (BODY.width(name.chars()) + 88).clamp(160, r.w), 52)
}

/// Dove sta il binario di un regolatore, dentro il suo posto.
pub fn track(r: Rect) -> Rect {
    Rect::new(r.x + 78, r.y + 34, r.w - 156, 52)
}
pub fn minus(r: Rect) -> Rect {
    Rect::new(r.x, r.y + 34, 60, 52)
}
pub fn plus(r: Rect) -> Rect {
    Rect::new(r.right() - 60, r.y + 34, 60, 52)
}

impl Open {
    /// I comandi uno sotto l'altro, dove si vedono adesso. L'ultimo numero è l'altezza di tutti.
    pub fn lay(&self, english: bool) -> (Vec<(Rect, What)>, i32) {
        let mut out = Vec::new();
        let (x, w) = (LEFT.x, LEFT.w);
        let mut y = LEFT.y - self.scroll[0];
        out.push((Rect::new(x, y, w, 52), What::State));
        y += 60;
        for (i, c) in self.controls.iter().enumerate() {
            match c {
                Control::Switch(on) => {
                    out.push((Rect::new(x, y, w, 64), What::Switch(*on)));
                    y += 76;
                }
                Control::Slider { .. } => {
                    out.push((Rect::new(x, y, w, 88), What::Dial(i)));
                    y += 102;
                }
                Control::Buttons { what, items } => {
                    out.push((Rect::new(x, y, w, 28), What::Title(i)));
                    y += 32;
                    let mut at = x;
                    for (k, item) in items.iter().enumerate() {
                        let wide = (BODY.width(words::button(*what, &item.0, english).chars()) + 40).clamp(96, w);
                        if at > x && at + wide > x + w {
                            at = x;
                            y += 60;
                        }
                        out.push((Rect::new(at, y, wide, 52), What::Press(i, k)));
                        at += wide + 10;
                    }
                    y += 66;
                }
            }
        }
        if self.area.is_some() {
            out.push((Rect::new(x, y, w, 88), What::Area));
            y += 102;
        }
        (out, y + self.scroll[0] - LEFT.y)
    }

    pub fn most_scroll(&self, side: usize, english: bool) -> i32 {
        let tall = if side == 0 { self.lay(english).1 } else { self.facts.len() as i32 * FACT };
        (tall + LEFT.y + 8 - H).max(0)
    }
}

/// Il modulo "Collega".
pub struct Form {
    /// Indirizzo, nome utente, password; oppure il codice, nel primo.
    pub text: [String; 3],
    pub which: usize,
    pub show: bool,
    /// Si chiede il codice dell'accesso in due passi.
    pub code: bool,
    pub busy: bool,
    /// Che cosa non è andato.
    pub note: Option<&'static str>,
    pub keyboard: Keyboard,
}

impl Form {
    pub fn fields(&self) -> usize {
        if self.code { 1 } else { 3 }
    }

    /// Si può collegare.
    pub fn full(&self) -> bool {
        self.text[..self.fields()].iter().all(|t| !t.trim().is_empty())
    }
}

/// Che cosa ha scelto il controller.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    Rail(usize),
    Cell(usize),
    /// Un pezzo di [`Open::lay`].
    Part(usize),
}

pub struct Face {
    pub words: &'static Words,
    pub lang: Lang,
    pub english: bool,
    /// Finché c'è, si vede solo questo.
    pub form: Option<Form>,
    pub page: Page,
    /// Dentro un gruppo: il suo titolo.
    pub inside: Option<String>,
    pub cells: Vec<Cell>,
    pub scroll: i32,
    pub open: Option<Open>,
    pub status: Option<&'static str>,
    pub live: bool,
    /// Le righe della pagina del server.
    pub server: [String; 5],
    pub sure: bool,
    pub toast: Option<String>,
    pub focus: Option<Focus>,
}

impl Face {
    pub fn new(lang: Lang) -> Self {
        let english = lang != Lang::It;
        Self {
            words: &WORDS[english as usize],
            lang,
            english,
            form: None,
            page: Page::Areas,
            inside: None,
            cells: Vec::new(),
            scroll: 0,
            open: None,
            status: None,
            live: false,
            server: Default::default(),
            sure: false,
            toast: None,
            focus: None,
        }
    }

    /// Il riquadro `i`, con la griglia scorsa.
    pub fn cell(&self, i: usize) -> Rect {
        let (c, r) = ((i % COLUMNS) as i32, (i / COLUMNS) as i32);
        Rect::new(GRID_AT.0 + c * CELL.0, GRID_AT.1 + r * CELL.1 - self.scroll, TILE.0, TILE.1)
    }

    /// Il cerchio dell'icona in un riquadro. Il dito ne ha un po' di più.
    pub fn knob(r: Rect) -> Rect {
        Rect::new(r.x + 12, r.y + 16, 52, 52)
    }

    pub fn cell_at(&self, x: i32, y: i32) -> Option<usize> {
        if !GRID.contains(x, y) {
            return None;
        }
        let first = (self.scroll / CELL.1).max(0) as usize * COLUMNS;
        (first..self.cells.len().min(first + 7 * COLUMNS)).find(|&i| self.cell(i).contains(x, y))
    }

    pub fn most_scroll(&self) -> i32 {
        (self.cells.len().div_ceil(COLUMNS) as i32 * CELL.1 + GRID_AT.1 - H + 4).max(0)
    }

    /// Porta in vista il riquadro `i`.
    pub fn show_cell(&mut self, i: usize) {
        let top = (i / COLUMNS) as i32 * CELL.1;
        self.scroll = self.scroll.clamp((top + CELL.1 + GRID_AT.1 - H + 4).max(0), top.max((top + CELL.1 + GRID_AT.1 - H + 4).max(0)));
    }

    /// C'è un livello sopra: la freccia indietro.
    pub fn deep(&self) -> bool {
        self.open.is_some() || self.inside.is_some()
    }

    pub fn paint(&self, p: &mut Painter) {
        p.fill(Rect::new(0, 0, W, H), Color::Screen);
        if let Some(f) = &self.form {
            return self.paint_form(p, f);
        }
        self.paint_rail(p);
        self.paint_top(p);
        if let Some(o) = &self.open {
            self.paint_open(p, o);
        } else if self.page == Page::Server {
            self.paint_server(p);
        } else {
            let mut q = p.clipped(GRID);
            for (i, c) in self.cells.iter().enumerate() {
                self.paint_cell(&mut q, self.cell(i), c, self.focus == Some(Focus::Cell(i)));
            }
            if let Some(s) = self.status {
                p.label(&BODY, Rect::new(GRID.x, 260, GRID.w, 40), Align::Center, s.chars(), Color::Dim, Color::Screen);
            }
        }
        if let Some(t) = &self.toast {
            let r = Rect::new(248, 536, 744, 48);
            p.round(r, R16, Color::KeyAlt, Color::Screen);
            p.label(&SMALL, r.inset(12), Align::Center, t.chars(), Color::Error, Color::KeyAlt);
        }
    }

    fn paint_rail(&self, p: &mut Painter) {
        p.round(RAIL, R20, Color::Panel, Color::Screen);
        for (i, name) in self.words.pages.iter().enumerate() {
            let r = rail_item(i);
            let on = self.page as usize == i;
            let bg = if on { Color::Key } else { Color::Panel };
            if on {
                p.round(r, R12, Color::Key, Color::Panel);
                p.fill(Rect::new(r.x, r.y + 12, 4, r.h - 24), Color::Accent);
            }
            p.label(&BODY, Rect::new(r.x + 14, r.y, r.w - 16, r.h), Align::Left, name.chars(), if on { Color::Text } else { Color::Dim }, bg);
            self.ring(p, Focus::Rail(i), r);
        }
        p.label(&BODY, Rect::new(EXIT.x + 16, EXIT.y, EXIT.w - 20, EXIT.h), Align::Left, self.words.exit.chars(), Color::Dim, Color::Panel);
        self.ring(p, Focus::Rail(PAGES), EXIT);
    }

    fn paint_top(&self, p: &mut Painter) {
        let title = match (&self.open, &self.inside) {
            (Some(o), _) => o.name.as_str(),
            (None, Some(s)) => s.as_str(),
            _ => self.words.pages[self.page as usize],
        };
        let mut r = Rect::new(TOP.x + 4, TOP.y, 600, TOP.h);
        if self.deep() {
            p.round(BACK, R16, Color::Key, Color::Screen);
            p.icon(Icon::Back, BACK, Color::Text, Color::Key);
            r = Rect::new(BACK.right() + 16, TOP.y, 520, TOP.h);
        }
        p.label(&TITLE, r, Align::Left, title.chars(), Color::Text, Color::Screen);
        let (text, ink) = if self.live { (self.words.live, Color::Dim) } else { (self.words.again, Color::Error) };
        p.label(&SMALL, Rect::new(TOP.right() - 170, TOP.y, 166, TOP.h), Align::Right, text.chars(), ink, Color::Screen);
    }

    fn paint_cell(&self, p: &mut Painter, r: Rect, c: &Cell, chosen: bool) {
        if !p.touches(r.inset(-5)) {
            return;
        }
        p.round(r, R16, Color::Panel, Color::Screen);
        let k = Self::knob(r);
        let (face, ink) = match (c.on, c.taps) {
            (true, _) => (Color::Accent, Color::OnAccent),
            (_, true) => (Color::Key, Color::Text),
            _ => (Color::Panel, Color::Dim),
        };
        if face != Color::Panel {
            p.round(k, R16, face, Color::Panel);
        }
        match c.sign {
            Sign::Icon(i) => p.icon(i, k, ink, face),
            Sign::Art(bits) => {
                let ramp = p.theme().ramp(face, ink);
                p.sprite(bits, 64, ((k.x + 26) * 16, (k.y + 26) * 16), 36 * 16, ramp);
            }
        }
        let (x, w, ink) = (r.x + 76, r.w - 84, if c.lost { Color::Dim } else { Color::Text });
        let below = if BODY.width(c.title.chars()) <= w {
            p.label(&BODY, Rect::new(x, r.y + 12, w, 30), Align::Left, c.title.chars(), ink, Color::Panel);
            r.y + 44
        } else {
            // Un nome lungo: più piccolo, e se serve su due righe.
            let (one, two) = split(&c.title, w);
            let y = r.y + if two.is_empty() { 14 } else { 6 };
            p.label(&SMALL, Rect::new(x, y, w, 24), Align::Left, one.chars(), ink, Color::Panel);
            p.label(&SMALL, Rect::new(x, y + 24, w, 24), Align::Left, two.chars(), ink, Color::Panel);
            y + if two.is_empty() { 30 } else { 48 }
        };
        p.label(&SMALL, Rect::new(x, below, w, 24), Align::Left, c.detail.chars(), Color::Dim, Color::Panel);
        if chosen {
            ring(p, r.inset(-5));
        }
    }

    fn paint_open(&self, p: &mut Painter, o: &Open) {
        let mut q = p.clipped(CONTROLS);
        for (n, (r, what)) in o.lay(self.english).0.into_iter().enumerate() {
            if !q.touches(r.inset(-6)) {
                continue;
            }
            match what {
                What::State => q.label(&TITLE, r, Align::Left, o.state.chars(), Color::Text, Color::Screen),
                What::Title(i) => {
                    if let Control::Buttons { what, .. } = &o.controls[i] {
                        q.label(&SMALL, r, Align::Left, words::row(*what, self.english).chars(), Color::Dim, Color::Screen);
                    }
                }
                What::Switch(on) => {
                    q.round(r, R16, Color::Panel, Color::Screen);
                    let word = match (on, self.english) {
                        (true, false) => "Acceso",
                        (false, false) => "Spento",
                        (true, true) => "On",
                        (false, true) => "Off",
                    };
                    q.label(&BODY, Rect::new(r.x + 20, r.y, 200, r.h), Align::Left, word.chars(), Color::Text, Color::Panel);
                    let rail = Rect::new(r.right() - 92, r.y + 14, 72, 36);
                    let face = if on { Color::Accent } else { Color::Pressed };
                    q.round(rail, R16, face, Color::Panel);
                    q.round(Rect::new(if on { rail.right() - 34 } else { rail.x + 4 }, rail.y + 4, 30, 28), R12, Color::Text, face);
                }
                What::Dial(i) => self.paint_dial(&mut q, r, o, i),
                What::Area => {
                    let name = o.area.as_deref().unwrap_or_default();
                    q.label(&SMALL, Rect::new(r.x, r.y, r.w, 28), Align::Left, self.words.area.chars(), Color::Dim, Color::Screen);
                    let b = area_button(r, name);
                    q.round(b, R16, Color::Key, Color::Screen);
                    q.icon(Icon::Folder, Rect::new(b.x + 8, b.y, 44, b.h), Color::Text, Color::Key);
                    q.label(&BODY, Rect::new(b.x + 56, b.y, b.w - 72, b.h), Align::Left, name.chars(), Color::Text, Color::Key);
                }
                What::Press(i, k) => {
                    if let Control::Buttons { what, items } = &o.controls[i] {
                        let (face, ink) = if items[k].1 { (Color::Accent, Color::OnAccent) } else { (Color::Key, Color::Text) };
                        q.round(r, R16, face, Color::Screen);
                        q.label(&BODY, r.inset(8), Align::Center, words::button(*what, &items[k].0, self.english).chars(), ink, face);
                    }
                }
            }
            if self.focus == Some(Focus::Part(n)) {
                ring(&mut q, r.inset(-5));
            }
        }
        let mut q = p.clipped(FACTS);
        for (i, (name, value)) in o.facts.iter().enumerate() {
            let y = RIGHT.y + i as i32 * FACT - o.scroll[1];
            q.label(&SMALL, Rect::new(RIGHT.x, y, RIGHT.w, 24), Align::Left, name.chars(), Color::Dim, Color::Screen);
            q.label(&SMALL, Rect::new(RIGHT.x, y + 24, RIGHT.w, 24), Align::Left, value.chars(), Color::Text, Color::Screen);
        }
    }

    fn paint_dial(&self, p: &mut Painter, r: Rect, o: &Open, i: usize) {
        let Control::Slider { what, value, min, max, unit, .. } = &o.controls[i] else { return };
        let value = match o.wanted {
            Some((w, v)) if w == *what => v,
            _ => *value,
        };
        // Le percentuali e i gradi del colore si leggono interi.
        let shown = if matches!(unit.as_str(), "%" | " K") || *what == Dial::Hue { format!("{value:.0}") } else { plain(value) };
        p.label(&SMALL, Rect::new(r.x, r.y, r.w - 120, 28), Align::Left, words::dial(*what, self.english).chars(), Color::Dim, Color::Screen);
        p.label(&BODY, Rect::new(r.right() - 180, r.y, 180, 28), Align::Right, comma(format!("{shown}{unit}"), self.english).chars(), Color::Text, Color::Screen);
        for (b, icon) in [(minus(r), Icon::Minus), (plus(r), Icon::Plus)] {
            p.round(b, R16, Color::Key, Color::Screen);
            p.icon(icon, b, Color::Text, Color::Key);
        }
        let t = track(r);
        let bar = Rect::new(t.x, t.y + 14, t.w, 24);
        let part = if max > min { ((value - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
        let at = t.x + (part * (t.w - 24) as f32) as i32;
        match what {
            Dial::Hue => p.rows(bar, |_, x0, px| {
                for (k, out) in px.iter_mut().enumerate() {
                    *out = hue(((x0 - bar.x) as usize + k) as i32 * 360 / bar.w);
                }
            }),
            Dial::Kelvin => {
                let (warm, cold) = (0xFFA040, 0xC8DCFF);
                p.rows(bar, |_, x0, px| {
                    for (k, out) in px.iter_mut().enumerate() {
                        *out = between(warm, cold, (x0 - bar.x) + k as i32, bar.w);
                    }
                });
            }
            _ => {
                p.round(bar, R12, Color::Key, Color::Screen);
                if at > t.x + 12 {
                    p.round(Rect::new(bar.x, bar.y, at - bar.x + 12, bar.h), R12, Color::Accent, Color::Key);
                }
            }
        }
        p.round(Rect::new(at, t.y + 4, 24, 44), R12, Color::Text, Color::Screen);
    }

    fn paint_server(&self, p: &mut Painter) {
        for (i, (name, value)) in self.words.server.iter().zip(&self.server).enumerate() {
            let y = 96 + i as i32 * 60;
            p.label(&SMALL, Rect::new(TOP.x + 4, y, 760, 24), Align::Left, name.chars(), Color::Dim, Color::Screen);
            p.label(&BODY, Rect::new(TOP.x + 4, y + 24, 760, 30), Align::Left, value.chars(), Color::Text, Color::Screen);
        }
        let (text, face, ink) = if self.sure { (self.words.forget_sure, Color::Accent, Color::OnAccent) } else { (self.words.forget, Color::Key, Color::Text) };
        p.round(FORGET, R16, face, Color::Screen);
        p.label(&BODY, FORGET, Align::Center, text.chars(), ink, face);
        self.ring(p, Focus::Cell(0), FORGET);
    }

    fn paint_form(&self, p: &mut Painter, f: &Form) {
        let w = self.words;
        p.label(&TITLE, Rect::new(16, 12, 700, 44), Align::Left, w.title.chars(), Color::Text, Color::Screen);
        p.round(LEAVE, R16, Color::Key, Color::Screen);
        p.label(&BODY, LEAVE, Align::Center, w.exit.chars(), Color::Text, Color::Key);
        for i in 0..f.fields() {
            let r = field(i);
            let (name, hint) = if f.code { (w.code, w.code_hint) } else { (w.fields[i], w.hints[i]) };
            p.label(&SMALL, Rect::new(r.x + 4, r.y - 28, r.w, 26), Align::Left, name.chars(), Color::Dim, Color::Screen);
            let on = f.which == i;
            p.round(r, R16, if on { Color::Accent } else { Color::Key }, Color::Screen);
            p.round(r.inset(2), R16, Color::Key, if on { Color::Accent } else { Color::Key });
            let secret = i == 2 && !f.show;
            let inner = Rect::new(r.x + 16, r.y, r.w - if i == 2 { 84 } else { 32 }, r.h);
            if f.text[i].is_empty() && !on {
                p.label(&BODY, inner, Align::Left, hint.chars(), Color::Dim, Color::Key);
            } else {
                // Se è lungo si vede la fine, dove si scrive.
                let shown: Vec<char> = f.text[i].chars().map(|c| if secret { '•' } else { c }).chain(on.then_some('|')).collect();
                let mut from = 0;
                while from < shown.len() && BODY.width(shown[from..].iter().copied()) > inner.w {
                    from += 1;
                }
                p.label(&BODY, inner, Align::Left, shown[from..].iter().copied(), Color::Text, Color::Key);
            }
            if i == 2 {
                p.icon(if f.show { Icon::EyeOff } else { Icon::Eye }, EYE, Color::Dim, Color::Key);
            }
        }
        let note = Rect::new(20, CONNECT.y, 730, CONNECT.h);
        match f.note {
            Some(n) => p.label(&BODY, note, Align::Left, n.chars(), Color::Error, Color::Screen),
            None => p.label(&SMALL, note, Align::Left, w.intro.chars(), Color::Dim, Color::Screen),
        }
        let (face, ink) = if f.full() && !f.busy { (Color::Accent, Color::OnAccent) } else { (Color::KeyAlt, Color::Dim) };
        p.round(CONNECT, R16, face, Color::Screen);
        p.label(&BODY, CONNECT, Align::Center, if f.busy { w.connecting } else { w.connect }.chars(), ink, face);
        f.keyboard.paint(p, self.lang, Text::Next);
    }

    fn ring(&self, p: &mut Painter, f: Focus, r: Rect) {
        if self.focus == Some(f) {
            ring(p, r.inset(-5));
        }
    }
}

/// Un nome in due righe di `w` pixel, spezzato fra due parole. Ciò che ancora non ci sta lo tronca chi scrive.
fn split(name: &str, w: i32) -> (&str, &str) {
    if SMALL.width(name.chars()) <= w {
        return (name, "");
    }
    let fits = name.char_indices().filter(|c| c.1 == ' ').map(|c| c.0).take_while(|&i| SMALL.width(name[..i].chars()) <= w).last();
    fits.map_or((name, ""), |i| (&name[..i], &name[i + 1..]))
}

/// Un anello largo 3 pixel, con gli angoli tagliati.
fn ring(p: &mut Painter, r: Rect) {
    let (t, c) = (3, 5);
    p.paint(Rect::new(r.x + c, r.y, r.w - 2 * c, t), RING);
    p.paint(Rect::new(r.x + c, r.bottom() - t, r.w - 2 * c, t), RING);
    p.paint(Rect::new(r.x, r.y + c, t, r.h - 2 * c), RING);
    p.paint(Rect::new(r.right() - t, r.y + c, t, r.h - 2 * c), RING);
    for (x, y) in [(r.x + 2, r.y + 2), (r.right() - 5, r.y + 2), (r.x + 2, r.bottom() - 5), (r.right() - 5, r.bottom() - 5)] {
        p.paint(Rect::new(x, y, t, t), RING);
    }
}

/// Il colore a `at` passi su `all` fra due colori.
fn between(a: u32, b: u32, at: i32, all: i32) -> u16 {
    let channel = |shift: u32| {
        let (a, b) = ((a >> shift & 255) as i32, (b >> shift & 255) as i32);
        ((a + (b - a) * at / all) as u32) << shift
    };
    rgb(channel(16) | channel(8) | channel(0))
}

/// Il colore pieno di una tinta in gradi.
fn hue(h: i32) -> u16 {
    let h = h.rem_euclid(360);
    let up = (h % 60 * 255 / 60) as u32;
    let (r, g, b) = match h / 60 {
        0 => (255, up, 0),
        1 => (255 - up, 255, 0),
        2 => (0, 255, up),
        3 => (0, 255 - up, 255),
        4 => (up, 0, 255),
        _ => (255, 0, 255 - up),
    };
    rgb(r << 16 | g << 8 | b)
}

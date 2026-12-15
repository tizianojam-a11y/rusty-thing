//! La schermata Wi-Fi: reti vicine, password, stato della connessione.
//!
//! Non conosce la rete: riceve dati semplici con [`WifiScreen::set_networks`] e
//! [`WifiScreen::set_status`], e chiede azioni con [`Action`].

use crate::{
    Align, Bands, Icon, Painter, R16, Rect,
    font::{BODY, SMALL, TITLE, lossy},
    input::{Gesture, Pointer},
    keyboard::{KeyEvent, Keyboard},
    strings::{Lang, Text},
    theme::Color,
    widgets::{Button, List, Style, TextField},
};
use rusty_hal::{SCREEN_H, SCREEN_W, TouchState};

/// Una rete vista dalla radio. Il nome sono i byte trasmessi, non per forza UTF-8.
#[derive(Clone, Copy)]
pub struct Network<'a> {
    pub name: &'a [u8],
    /// In dBm.
    pub signal: i8,
    pub secured: bool,
    pub connected: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Failure {
    WrongPassword,
    NotFound,
    NoAnswer,
    Other,
}

/// Ogni tentativo deve passare da `Connecting`: la schermata reagisce ai cambi di stato.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Idle,
    Scanning,
    Connecting,
    Connected { ip: [u8; 4] },
    Failed { reason: Failure },
}

/// Cosa deve fare chi gestisce la rete. Password e nomi sono in prestito: vanno usati o copiati
/// prima della prossima chiamata.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action<'a> {
    Rescan,
    /// `password` è vuota per le reti aperte.
    Connect { name: &'a [u8], password: &'a [u8] },
    /// Lascia la rete, o rinuncia al tentativo in corso.
    Disconnect,
    /// Lascia la rete e cancella ciò che se ne ricorda.
    Forget { name: &'a [u8] },
    /// Torna alla schermata da cui si è arrivati.
    Close,
}

impl core::fmt::Debug for Action<'_> {
    /// La password non deve finire in un log.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Rescan => "Rescan",
            Self::Connect { .. } => "Connect { .. }",
            Self::Disconnect => "Disconnect",
            Self::Forget { .. } => "Forget { .. }",
            Self::Close => "Close",
        })
    }
}

/// Reti che l'elenco può contenere; se sono di più restano le più forti.
pub const MAX_NETWORKS: usize = 32;
/// Lunghezza minima di una password WPA.
pub const MIN_PASSWORD: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Name {
    bytes: [u8; 32],
    len: u8,
}

impl Name {
    const EMPTY: Self = Self { bytes: [0; 32], len: 0 };

    /// I byte oltre il trentaduesimo non esistono in una rete vera: si ignorano.
    fn new(name: &[u8]) -> Self {
        let mut n = Self::EMPTY;
        let len = name.len().min(32);
        n.bytes[..len].copy_from_slice(&name[..len]);
        n.len = len as u8;
        n
    }

    fn get(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }
}

#[derive(Clone, Copy)]
struct Net {
    name: Name,
    signal: i8,
    secured: bool,
    connected: bool,
}

impl Net {
    const EMPTY: Self = Self { name: Name::EMPTY, signal: 0, secured: false, connected: false };

    /// Tacche accese, da 1 a 4.
    fn bars(&self) -> i32 {
        match self.signal {
            -55.. => 4,
            -67.. => 3,
            -78.. => 2,
            _ => 1,
        }
    }

    /// Ciò che si vede, nell'ordine in cui si elenca: prima la rete in uso, poi le più forti. A
    /// parità di tacche conta il nome, così l'elenco non si rimescola a ogni ricerca.
    fn key(&self) -> (bool, i32, Name, bool) {
        (!self.connected, -self.bars(), self.name, self.secured)
    }
}

/// Per inserzione: l'ordinamento di `core` vuole 1,9 KB di pila, e i task della scheda ne hanno 3.
fn sort(nets: &mut [Net]) {
    for i in 1..nets.len() {
        let mut j = i;
        while j > 0 && nets[j].key() < nets[j - 1].key() {
            nets.swap(j, j - 1);
            j -= 1;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    List,
    Password,
}

/// L'azione decisa durante un gesto, prima che prenda in prestito i dati.
enum Todo {
    Rescan,
    Connect,
    Disconnect,
    Forget,
    Close,
}

const W: i32 = SCREEN_W as i32;
const H: i32 = SCREEN_H as i32;
const CARD: Rect = Rect::new(24, 88, 352, 304);
/// Altezza del riquadro di stato secondo cosa contiene: due righe, tre, o due e un pulsante.
const CARD_IDLE: i32 = 112;
const CARD_FAILED: i32 = 136;
const CARD_ONE: i32 = 232;
const LIST: Rect = Rect::new(400, 88, 592, H - 88);
const ROW: i32 = 72;
const HINT: Rect = Rect::new(48, 168, W - 96, 48);

pub struct WifiScreen {
    lang: Lang,
    view: View,
    dirty: Bands,
    pointer: Pointer,
    nets: [Net; MAX_NETWORKS],
    count: usize,
    status: Status,
    /// Resta valido mentre si cercano altre reti.
    ip: Option<[u8; 4]>,
    /// La rete scelta: quella di cui si scrive la password, o a cui ci si sta collegando.
    target: Name,
    /// L'ultima rete a cui ci si è collegati da qui: vale se l'elenco non dice quale è in uso.
    joined: Name,
    /// Connessione chiesta e non ancora decisa. Vale subito, anche se lo stato arriva più tardi.
    submitted: bool,
    /// Perché la password appena provata non è andata; sparisce appena la si corregge.
    error: Option<Failure>,
    list: List,
    scan: Button,
    first: Button,
    second: Button,
    back: Button,
    field: TextField,
    keyboard: Keyboard,
}

impl WifiScreen {
    pub const fn new(lang: Lang) -> Self {
        Self {
            lang,
            view: View::List,
            dirty: Bands::ALL,
            pointer: Pointer::new(),
            nets: [Net::EMPTY; MAX_NETWORKS],
            count: 0,
            status: Status::Idle,
            ip: None,
            target: Name::EMPTY,
            joined: Name::EMPTY,
            submitted: false,
            error: None,
            list: List::new(LIST, ROW),
            scan: Button::new(Rect::new(24, 512, 352, 64)),
            first: Button::new(Rect::new(CARD.x + 16, CARD.y + 152, CARD.w - 32, 64)),
            second: Button::new(Rect::new(CARD.x + 16, CARD.y + 224, CARD.w - 32, 64)),
            back: Button::new(Rect::new(16, 16, 64, 64)),
            field: TextField::new(Rect::new(24, 96, W - 48, 64)),
            keyboard: Keyboard::new(H - 8 - Keyboard::HEIGHT),
        }
    }

    pub fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
        self.invalidate();
    }

    /// Tutto lo schermo va ridisegnato: dopo un'altra schermata, o un cambio di tema.
    pub fn invalidate(&mut self) {
        self.dirty = Bands::ALL;
    }

    /// Si arriva da un'altra schermata: le dita già appoggiate non contano finché non si staccano.
    pub fn enter(&mut self, touch: &TouchState) {
        self.pointer.ignore(touch);
        self.invalidate();
    }

    /// Lo stato in una riga, per la pagina da cui si arriva: il nome della rete in uso, se c'è.
    pub fn summary(&self) -> Result<&[u8], (Text, Color)> {
        match self.shown() {
            _ if self.online() => Ok(self.current().get()),
            Status::Connecting => Err((Text::Connecting, Color::Dim)),
            Status::Failed { .. } => Err((Text::Failed, Color::Error)),
            _ => Err((Text::NotConnected, Color::Dim)),
        }
    }

    /// Le fasce cambiate dall'ultima chiamata, da passare a [`crate::Buffers::plan`].
    pub fn take_dirty(&mut self) -> Bands {
        self.dirty.take()
    }

    /// Qualcosa si muove da solo: `handle` va chiamata a ogni quadro anche se il touch tace.
    pub fn animating(&self) -> bool {
        self.list.gliding() || self.keyboard.repeating()
    }

    /// La tastiera, per sapere dove stanno i tasti: serve alle prove automatiche.
    pub fn keyboard(&self) -> &Keyboard {
        &self.keyboard
    }

    /// Le reti trovate, in qualsiasi ordine. Da chiamare a ricerca finita, non a ogni quadro.
    ///
    /// I punti di accesso con lo stesso nome diventano una riga sola; quelli senza nome si saltano.
    pub fn set_networks(&mut self, networks: &[Network]) {
        let mut nets = [Net::EMPTY; MAX_NETWORKS];
        let mut count = 0;
        for n in networks.iter().filter(|n| !n.name.is_empty()) {
            let new = Net { name: Name::new(n.name), signal: n.signal, secured: n.secured, connected: n.connected };
            if let Some(old) = nets[..count].iter_mut().find(|o| o.name == new.name && o.secured == new.secured) {
                old.signal = old.signal.max(new.signal);
                old.connected |= new.connected;
            } else if count < MAX_NETWORKS {
                nets[count] = new;
                count += 1;
            } else if let Some(weak) = nets.iter_mut().min_by_key(|o| (o.connected, o.signal))
                && (new.connected, new.signal) > (weak.connected, weak.signal)
            {
                *weak = new;
            }
        }
        sort(&mut nets[..count]);
        let same = count == self.count && nets[..count].iter().zip(&self.nets).all(|(a, b)| a.key() == b.key());
        (self.nets, self.count) = (nets, count);
        if !same {
            self.relist();
        }
    }

    /// L'elenco ha un altro contenuto.
    fn relist(&mut self) {
        let mut dirty = Bands::NONE;
        self.list.set_count(self.count, &mut dirty);
        dirty.mark(CARD);
        self.mark_on(View::List, dirty);
    }

    /// Quale rete risulta in uso, senza aspettare la prossima ricerca.
    fn set_connected(&mut self, name: Option<Name>) {
        let nets = &mut self.nets[..self.count];
        if nets.iter().any(|n| n.connected != (Some(n.name) == name)) {
            for n in nets.iter_mut() {
                n.connected = Some(n.name) == name;
            }
            sort(nets);
            self.relist();
        }
    }

    /// Lo stato della rete. Si può chiamare a ogni quadro: se non cambia non costa nulla.
    pub fn set_status(&mut self, status: Status) {
        if status == self.status {
            return;
        }
        self.status = status;
        match status {
            Status::Connected { ip } => self.ip = Some(ip),
            Status::Scanning => {}
            _ => {
                self.ip = None;
                self.set_connected(None);
            }
        }
        if self.submitted {
            match status {
                Status::Connected { .. } => {
                    self.submitted = false;
                    self.joined = self.target;
                    self.set_connected(Some(self.target));
                    self.close_password();
                }
                // La password resta: di solito c'è un solo carattere da correggere.
                Status::Failed { reason } => {
                    self.submitted = false;
                    self.error = Some(reason);
                }
                _ => {}
            }
        }
        self.refresh();
    }

    /// Segna ciò che dipende dallo stato, nella vista aperta, e annulla i tocchi sui suoi pulsanti.
    fn refresh(&mut self) {
        match self.view {
            View::List => {
                for b in [&mut self.first, &mut self.second, &mut self.scan] {
                    b.cancel(&mut self.dirty);
                }
                self.dirty.mark(self.scan.rect);
                self.dirty.mark(CARD);
                if self.count == 0 {
                    self.dirty.mark(LIST);
                }
            }
            View::Password => self.dirty.mark(HINT),
        }
        self.update_enter();
    }

    fn mark_on(&mut self, view: View, dirty: Bands) {
        if self.view == view {
            self.dirty.add(dirty);
        }
    }

    fn update_enter(&mut self) {
        let mut dirty = Bands::NONE;
        let ready = !self.submitted && self.field.as_bytes().len() >= MIN_PASSWORD;
        self.keyboard.set_ready(ready, &mut dirty);
        self.mark_on(View::Password, dirty);
    }

    /// Lo stato da mostrare: una richiesta appena fatta conta già come connessione in corso.
    fn shown(&self) -> Status {
        if self.submitted { Status::Connecting } else { self.status }
    }

    /// La rete di cui parla il riquadro di stato.
    fn current(&self) -> &Name {
        if !self.online() {
            return &self.target;
        }
        self.nets[..self.count].iter().find(|n| n.connected).map_or(&self.joined, |n| &n.name)
    }

    fn online(&self) -> bool {
        match self.shown() {
            Status::Connected { .. } => true,
            Status::Scanning => self.ip.is_some(),
            _ => false,
        }
    }

    fn open_password(&mut self) {
        self.view = View::Password;
        self.error = None;
        self.list.cancel(&mut self.dirty);
        self.field.wipe(&mut self.dirty);
        self.keyboard.reset(&mut self.dirty);
        self.invalidate();
    }

    /// La password sparisce dalla memoria in ogni caso, e si torna all'elenco.
    fn close_password(&mut self) {
        self.field.wipe(&mut self.dirty);
        if self.view == View::Password {
            self.field.cancel(&mut self.dirty);
            self.back.cancel(&mut self.dirty);
            self.keyboard.cancel(&mut self.dirty);
            // Il dito che scriveva non deve toccare l'elenco che compare sotto.
            self.pointer.release();
            self.view = View::List;
            self.invalidate();
        }
    }

    /// Un passo: lo stato del touch e l'istante in microsecondi. Restituisce al massimo un'azione.
    pub fn handle(&mut self, touch: &TouchState, now: u64) -> Option<Action<'_>> {
        let mut todo = None;
        for g in self.pointer.update(touch, self.view == View::Password).into_iter().flatten() {
            let done = match self.view {
                View::List => self.touch_list(g, now),
                View::Password => self.touch_password(g, now),
            };
            todo = todo.or(done);
        }
        self.list.tick(now, &mut self.dirty);
        if let Some(k) = self.keyboard.tick(now) {
            self.type_key(k);
        }
        Some(match todo? {
            Todo::Rescan => Action::Rescan,
            Todo::Connect => Action::Connect { name: self.target.get(), password: self.field.as_bytes() },
            Todo::Disconnect => Action::Disconnect,
            Todo::Forget => Action::Forget { name: self.current().get() },
            Todo::Close => Action::Close,
        })
    }

    fn touch_list(&mut self, g: Gesture, now: u64) -> Option<Todo> {
        if self.back.touch(g, &mut self.dirty) {
            self.list.cancel(&mut self.dirty);
            return Some(Todo::Close);
        }
        if let Some(i) = self.list.touch(g, now, &mut self.dirty) {
            let net = self.nets[i];
            if net.connected {
                return None;
            }
            self.target = net.name;
            if net.secured {
                self.submitted = false;
                self.open_password();
                return None;
            }
            self.field.wipe(&mut self.dirty);
            self.submitted = true;
            self.refresh();
            return Some(Todo::Connect);
        }
        if self.status != Status::Scanning && self.scan.touch(g, &mut self.dirty) {
            return Some(Todo::Rescan);
        }
        let online = self.online();
        if (online || self.shown() == Status::Connecting) && self.first.touch(g, &mut self.dirty) {
            self.submitted = false;
            self.refresh();
            return Some(Todo::Disconnect);
        }
        (online && self.second.touch(g, &mut self.dirty)).then_some(Todo::Forget)
    }

    fn touch_password(&mut self, g: Gesture, now: u64) -> Option<Todo> {
        if self.back.touch(g, &mut self.dirty) {
            let pending = core::mem::take(&mut self.submitted);
            self.close_password();
            return pending.then_some(Todo::Disconnect);
        }
        self.field.touch(g, &mut self.dirty);
        if self.submitted {
            return None;
        }
        let key = self.keyboard.touch(g, now, &mut self.dirty)?;
        self.type_key(key)
    }

    fn type_key(&mut self, key: KeyEvent) -> Option<Todo> {
        let before = self.hint();
        self.error = None;
        match key {
            KeyEvent::Char(c) => self.field.push(c, &mut self.dirty),
            KeyEvent::Backspace => self.field.pop(&mut self.dirty),
            KeyEvent::Enter => self.submitted = true,
        }
        if self.hint() != before {
            self.dirty.mark(HINT);
        }
        self.update_enter();
        (key == KeyEvent::Enter).then_some(Todo::Connect)
    }

    /// Disegna la parte di schermata che cade nella fascia di `p`.
    pub fn paint(&self, p: &mut Painter) {
        p.fill(Rect::new(0, 0, W, H), Color::Screen);
        match self.view {
            View::List => self.paint_list(p),
            View::Password => self.paint_password(p),
        }
    }

    fn say(&self, t: Text) -> &'static str {
        t.get(self.lang)
    }

    fn paint_list(&self, p: &mut Painter) {
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        let title = Rect::new(96, 16, 272, 64);
        p.label(&TITLE, title, Align::Left, self.say(Text::Wifi).chars(), Color::Text, Color::Screen);
        let heading = Rect::new(LIST.x + 16, 28, 400, 52);
        p.label(&SMALL, heading, Align::Left, self.say(Text::Networks).chars(), Color::Dim, Color::Screen);
        self.paint_card(p);

        let scanning = self.status == Status::Scanning;
        let label = self.say(if scanning { Text::Scanning } else { Text::Scan });
        self.scan.paint(p, label, Some(Icon::Refresh), Style::Normal, !scanning, Color::Screen);

        if self.count == 0 {
            let text = self.say(if scanning { Text::Scanning } else { Text::NoNetworks });
            p.label(&BODY, LIST, Align::Center, text.chars(), Color::Dim, Color::Screen);
        }
        self.list.paint(p, |p, i, r, bg| self.paint_row(p, i, r, bg));
        self.list.paint_bar(p, LIST.right() + 12);
    }

    fn paint_row(&self, p: &mut Painter, i: usize, r: Rect, bg: Color) {
        let net = &self.nets[i];
        for k in 0..4 {
            let h = 8 + 6 * k;
            let color = if k < net.bars() { Color::Text } else { Color::Key };
            p.fill(Rect::new(r.x + 18 + 8 * k, r.y + ROW / 2 + 13 - h, 5, h), color);
        }
        let mut right = r.right() - 16;
        if net.secured {
            p.icon(Icon::Lock, Rect::new(right - 32, r.y, 32, r.h), Color::Dim, bg);
        }
        right -= 48;
        if net.connected {
            let word = self.say(Text::Connected);
            let w = SMALL.width(word.chars());
            p.label(&SMALL, Rect::new(right - w, r.y, w, r.h), Align::Left, word.chars(), Color::Accent, bg);
            right -= w + 16;
        }
        let x = r.x + 68;
        p.label(&BODY, Rect::new(x, r.y, right - x, r.h), Align::Left, lossy(net.name.get()), Color::Text, bg);
        if bg == Color::Screen && i + 1 < self.count {
            p.fill(Rect::new(x, r.bottom() - 1, r.right() - x, 1), Color::Line);
        }
    }

    fn paint_card(&self, p: &mut Painter) {
        if !p.touches(CARD) {
            return;
        }
        let (online, shown) = (self.online(), self.shown());
        let connecting = shown == Status::Connecting;
        let failed = matches!(shown, Status::Failed { .. });
        let h = if online {
            CARD.h
        } else if connecting {
            CARD_ONE
        } else if failed {
            CARD_FAILED
        } else {
            CARD_IDLE
        };
        p.round(Rect { h, ..CARD }, R16, Color::Panel, Color::Screen);

        let (state, ink) = match shown {
            _ if online => (Text::Connected, Color::Accent),
            Status::Connecting => (Text::Connecting, Color::Text),
            Status::Failed { .. } => (Text::Failed, Color::Error),
            _ => (Text::NotConnected, Color::Dim),
        };
        let line = |y: i32, h: i32| Rect::new(CARD.x + 20, CARD.y + y, CARD.w - 40, h);
        p.icon(Icon::Wifi, Rect::new(CARD.x + 16, CARD.y + 12, 32, 36), ink, Color::Panel);
        let beside = Rect::new(CARD.x + 60, CARD.y + 12, CARD.w - 80, 36);
        p.label(&SMALL, beside, Align::Left, self.say(state).chars(), ink, Color::Panel);

        if online || connecting || failed {
            p.label(&BODY, line(52, 40), Align::Left, lossy(self.current().get()), Color::Text, Color::Panel);
        } else {
            p.label(&BODY, line(54, 44), Align::Left, self.say(Text::PickOne).chars(), Color::Text, Color::Panel);
        }
        if let Status::Failed { reason } = shown {
            p.label(&SMALL, line(90, 32), Align::Left, self.say(reason.text()).chars(), Color::Dim, Color::Panel);
        }
        if let (true, Some(ip)) = (online, self.ip) {
            let (text, n) = dotted(ip);
            p.label(&SMALL, line(90, 32), Align::Left, text[..n].iter().map(|&b| b as char), Color::Dim, Color::Panel);
        }
        if online || connecting {
            let word = self.say(if online { Text::Disconnect } else { Text::Cancel });
            self.first.paint(p, word, None, Style::Normal, true, Color::Panel);
        }
        if online {
            self.second.paint(p, self.say(Text::Forget), None, Style::Normal, true, Color::Panel);
        }
    }

    /// La riga sotto il campo: cosa succede, o cosa manca.
    fn hint(&self) -> Option<(Text, Color)> {
        match (self.shown(), self.error, self.field.as_bytes().len()) {
            (Status::Connecting, ..) => Some((Text::Connecting, Color::Accent)),
            (_, Some(reason), _) => Some((reason.text(), Color::Error)),
            (_, None, ..MIN_PASSWORD) => Some((Text::MinLength, Color::Dim)),
            _ => None,
        }
    }

    fn paint_password(&self, p: &mut Painter) {
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        let title = Rect::new(96, 16, W - 120, 64);
        if p.touches(title) {
            let word = self.say(Text::PasswordFor);
            let w = BODY.width(word.chars()) + BODY.advance(' ');
            p.label(&BODY, title, Align::Left, word.chars(), Color::Dim, Color::Screen);
            let name = Rect { x: title.x + w, w: title.w - w, ..title };
            p.label(&BODY, name, Align::Left, lossy(self.target.get()), Color::Text, Color::Screen);
        }
        self.field.paint(p);
        if let Some((text, ink)) = self.hint() {
            p.label(&SMALL, HINT, Align::Left, self.say(text).chars(), ink, Color::Screen);
        }
        self.keyboard.paint(p, self.lang, Text::Connect);
    }
}

impl Failure {
    fn text(self) -> Text {
        match self {
            Self::WrongPassword => Text::WrongPassword,
            Self::NotFound => Text::NotFound,
            Self::NoAnswer => Text::NoAnswer,
            Self::Other => Text::OtherFailure,
        }
    }
}

/// Un indirizzo in forma decimale: i caratteri e quanti sono.
fn dotted(ip: [u8; 4]) -> ([u8; 15], usize) {
    let (mut out, mut n) = ([0; 15], 0);
    for (i, b) in ip.into_iter().enumerate() {
        let skip = usize::from(b < 100) + usize::from(b < 10);
        let dot = (i > 0).then_some(b'.');
        for c in dot.into_iter().chain([b / 100, b / 10 % 10, b % 10].into_iter().skip(skip).map(|d| b'0' + d)) {
            out[n] = c;
            n += 1;
        }
    }
    (out, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_written_without_padding() {
        for (ip, want) in [([0; 4], "0.0.0.0"), ([192, 168, 1, 42], "192.168.1.42"), ([255; 4], "255.255.255.255"), ([10, 100, 9, 0], "10.100.9.0")] {
            let (text, n) = dotted(ip);
            assert_eq!(core::str::from_utf8(&text[..n]), Ok(want));
        }
    }

    /// Le scritte fisse non devono mai finire in puntini, in nessuna lingua.
    #[test]
    fn strings_fit_where_they_go() {
        for lang in Lang::ALL {
            let small = |t: Text| SMALL.width(t.get(lang).chars());
            let body = |t: Text| BODY.width(t.get(lang).chars());
            for t in [Text::Connected, Text::Connecting, Text::Failed, Text::NotConnected] {
                assert!(small(t) <= CARD.w - 80, "{t:?} {lang:?}");
            }
            for f in [Failure::WrongPassword, Failure::NotFound, Failure::NoAnswer, Failure::Other] {
                assert!(small(f.text()) <= CARD.w - 40, "{f:?} {lang:?}");
            }
            for t in [Text::PickOne, Text::Disconnect, Text::Forget, Text::Cancel] {
                assert!(body(t) <= CARD.w - 48, "{t:?} {lang:?}");
            }
            for t in [Text::Scan, Text::Scanning] {
                assert!(body(t) + 44 <= 352 - 32, "{t:?} {lang:?}");
            }
            assert!(body(Text::Connect) <= 200 - 24, "{lang:?}");
        }
    }
}

//! Le caselle: quali ci sono, aggiungerne una, toglierla. Una domanda per schermata.

use crate::{Desk, Ink, ramps, words::Word};
use alloc::{string::String, vec::Vec};
use rusty_mail::{
    account::{Account, Kind, Secret, plausible},
    oauth::{self, Invite},
};
use rusty_type::{
    Look,
    flow::{self, Flow, Shape, Span, flow},
};
use rusty_ui::{
    Align, Icon, Painter, R16, Rect,
    font::{BODY, SMALL, TITLE},
    input::Gesture,
    keyboard::{KeyEvent, Keyboard},
    strings::Text,
    theme::Color,
    widgets::{Button, Style, TextField},
};

#[derive(Debug)]
pub enum Act {
    /// Si esce: dall'app se non c'è nessuna casella.
    Back,
    Choose(usize),
    Remove(usize),
    /// Serve il permesso di Microsoft, per l'app con questo numero.
    Invite(String),
    /// Si prova a entrare; se va si conserva.
    Try(Account),
    /// L'utente non vuole più aspettare.
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// Quelle che ci sono.
    Roster,
    Sure(usize),
    Whose,
    Address,
    Password,
    Client,
    ReadServer,
    SendServer,
    /// Il codice da scrivere altrove.
    Code,
    Trying,
}

const BACK: Rect = Rect::new(12, 12, 72, 72);
const HEAD: Rect = Rect::new(104, 12, 880, 72);
const KEYS: i32 = 600 - Keyboard::HEIGHT;
const FIELD: Rect = Rect::new(24, 172, 976, 60);
const HELP: (i32, i32) = (28, 88);
const LEFT: Rect = Rect::new(262, 340, 240, 76);
const RIGHT: Rect = Rect::new(522, 340, 240, 76);
/// Pezzi di indirizzo da non scrivere a mano: `@` non sta tra le lettere.
const fn ending(i: i32) -> Rect {
    Rect::new(24 + 246 * i, 116, 238, 50)
}
const ENDINGS: [&[&str]; 3] = [&["@gmail.com"], &["@hotmail.com", "@hotmail.it", "@outlook.com", "@live.it"], &["@"]];

/// Quante caselle si possono avere.
pub const MOST: usize = 4;

const fn row(i: i32) -> Rect {
    Rect::new(212, 112 + 96 * i, 600, 80)
}
const fn bin(i: i32) -> Rect {
    Rect::new(832, 116 + 96 * i, 72, 72)
}

pub struct Enroll {
    step: Step,
    back: Button,
    rows: [Button; MOST + 1],
    bins: [Button; MOST],
    endings: [Button; 4],
    left: Button,
    right: Button,
    names: Vec<String>,
    kind: Kind,
    field: TextField,
    keyboard: Keyboard,
    help: Flow,
    wrong: Option<Flow>,
    address: String,
    secret: Option<Secret>,
    /// I server scritti dall'utente, quando quelli probabili non vanno: ricevere, spedire.
    servers: Option<(String, String)>,
    code: Option<(Flow, Flow)>,
}

impl Enroll {
    pub fn new(d: &mut Desk, accounts: &[Account]) -> Self {
        let mut e = Self {
            step: Step::Roster,
            back: Button::new(BACK),
            rows: core::array::from_fn(|i| Button::new(row(i as i32))),
            bins: core::array::from_fn(|i| Button::new(bin(i as i32))),
            endings: core::array::from_fn(|i| Button::new(ending(i as i32))),
            left: Button::new(LEFT),
            right: Button::new(RIGHT),
            names: accounts.iter().map(|a| a.address.clone()).collect(),
            kind: Kind::Other,
            field: TextField::new(FIELD),
            keyboard: Keyboard::new(KEYS),
            help: Flow::default(),
            wrong: None,
            address: String::new(),
            secret: None,
            servers: None,
            code: None,
        };
        e.go(d, if accounts.is_empty() { Step::Whose } else { Step::Roster });
        e
    }

    pub fn step(&self) -> Step {
        self.step
    }

    fn go(&mut self, d: &mut Desk, step: Step) {
        self.step = step;
        self.wrong = None;
        self.field.wipe(&mut d.dirty);
        // Solo la password è un segreto: il resto si deve poter rileggere.
        if step != Step::Password {
            self.field.reveal();
        }
        self.keyboard.reset(&mut d.dirty);
        let help = match step {
            Step::Address => Word::AddressHelp,
            Step::Password if self.kind == Kind::Google => Word::GoogleHelp,
            Step::Password => Word::PasswordHelp,
            Step::Client => Word::ClientHelp,
            Step::ReadServer | Step::SendServer => Word::ServerHelp,
            Step::Code => Word::CodeHelp,
            _ => Word::ForgetNote,
        };
        self.help = paragraph(d, help.get(d.lang), Ink::DIM);
        let start = match step {
            Step::ReadServer => Some(self.hosts().0),
            Step::SendServer => Some(self.hosts().1),
            Step::Address if !self.address.is_empty() => Some(self.address.clone()),
            _ => None,
        };
        for c in start.iter().flat_map(|s| s.chars()) {
            self.field.push(c, &mut d.dirty);
        }
        self.keyboard.set_ready(!self.field.as_bytes().is_empty(), &mut d.dirty);
        d.redraw();
    }

    fn hosts(&self) -> (String, String) {
        self.servers.clone().unwrap_or_else(|| {
            let (read, send) = self.kind.servers(&self.address);
            (read.host, send.host)
        })
    }

    /// Non è riuscito: si torna a ciò che si può correggere, e si dice perché.
    pub fn fail(&mut self, d: &mut Desk, why: &str, server: bool) {
        let back = match self.kind {
            Kind::Other if server => Step::ReadServer,
            Kind::Microsoft => Step::Client,
            _ => Step::Password,
        };
        self.go(d, back);
        self.wrong = Some(paragraph(d, why, Ink::ERROR));
    }

    pub fn set_invite(&mut self, d: &mut Desk, invite: &Invite) {
        self.go(d, Step::Code);
        let shape = Shape { align: flow::Align::Center, ..Shape::new(1000) };
        let place = [Span { text: &invite.place, look: Look::new(30), ink: Ink::ACCENT }];
        let code = [Span { text: &invite.code, look: Look::new(84).bold(), ink: Ink::TEXT }];
        self.code = Some((flow(&mut d.t, place, shape), flow(&mut d.t, code, shape)));
    }

    /// Il permesso è arrivato: l'account è pronto da provare.
    pub fn permitted(&mut self, d: &mut Desk, refresh: String) -> Option<Act> {
        if let Some(Secret::Permit { refresh: r, .. }) = &mut self.secret {
            *r = refresh;
        }
        self.attempt(d)
    }

    fn attempt(&mut self, d: &mut Desk) -> Option<Act> {
        let (mut imap, mut smtp) = self.kind.servers(&self.address);
        if self.kind == Kind::Other {
            (imap.host, smtp.host) = self.hosts();
            // Un server per spedire che non si dice altrimenti risponde alla porta cifrata da subito.
            if let Some((host, port)) = smtp.host.split_once(':').map(|(h, p)| (String::from(h), p.parse().unwrap_or(465))) {
                (smtp.host, smtp.port, smtp.later) = (host, port, port == 587);
            }
        }
        let secret = self.secret.clone()?;
        self.go(d, Step::Trying);
        Some(Act::Try(Account { kind: self.kind, address: self.address.clone(), name: String::new(), secret, imap, smtp }))
    }

    /// Invio: si controlla ciò che si è scritto e si va avanti.
    fn enter(&mut self, d: &mut Desk) -> Option<Act> {
        let text: String = self.field.text().trim().into();
        match self.step {
            Step::Address => {
                if !plausible(&text) {
                    self.wrong = Some(paragraph(d, Word::BadAddress.get(d.lang), Ink::ERROR));
                    d.redraw();
                    return None;
                }
                // L'indirizzo dice da solo di chi è.
                if self.kind != Kind::Microsoft || Kind::of(&text) == Kind::Google {
                    self.kind = Kind::of(&text);
                }
                if self.address != text {
                    self.servers = None;
                }
                self.address = text;
                self.go(d, if self.kind == Kind::Microsoft { Step::Client } else { Step::Password });
                None
            }
            Step::Password => {
                // Google la mostra a gruppi di quattro: gli spazi non ne fanno parte.
                let password = if self.kind == Kind::Google { text.replace(' ', "") } else { self.field.text().into() };
                self.secret = Some(Secret::Password(password));
                self.attempt(d)
            }
            Step::Client => {
                let Some(client) = oauth::client(&text) else {
                    // Una password per le app Microsoft la rifiuta («basic authentication is disabled», provato il 17/12):
                    // lo si dice qui, invece di farla provare.
                    let hex = text.bytes().all(|b| b.is_ascii_hexdigit() || matches!(b, b'-' | b' '));
                    let why = if hex { Word::BadClient } else { Word::NoAppPassword };
                    self.wrong = Some(paragraph(d, why.get(d.lang), Ink::ERROR));
                    d.redraw();
                    return None;
                };
                self.secret = Some(Secret::Permit { client: client.clone(), refresh: String::new() });
                self.go(d, Step::Code);
                Some(Act::Invite(client))
            }
            Step::ReadServer => {
                self.servers = Some((text, self.hosts().1));
                self.go(d, Step::SendServer);
                None
            }
            Step::SendServer => {
                self.servers = Some((self.hosts().0, text));
                self.attempt(d)
            }
            _ => None,
        }
    }

    pub fn typing(&self) -> bool {
        matches!(self.step, Step::Address | Step::Password | Step::Client | Step::ReadServer | Step::SendServer)
    }

    pub fn touch(&mut self, d: &mut Desk, g: Gesture, now: u64) -> Option<Act> {
        if self.back.touch(g, &mut d.dirty) {
            match self.step {
                Step::Roster => return Some(Act::Back),
                Step::Whose if self.names.is_empty() => return Some(Act::Back),
                Step::Sure(_) | Step::Whose => self.go(d, Step::Roster),
                Step::Address => self.go(d, Step::Whose),
                Step::Password | Step::Client => self.go(d, Step::Address),
                Step::ReadServer => self.go(d, Step::Password),
                Step::SendServer => self.go(d, Step::ReadServer),
                Step::Code | Step::Trying => {
                    self.code = None;
                    self.go(d, if self.kind == Kind::Microsoft { Step::Client } else { Step::Password });
                    return Some(Act::Stop);
                }
            }
            return None;
        }
        match self.step {
            Step::Roster => {
                let n = self.names.len();
                for i in 0..n {
                    if self.bins[i].touch(g, &mut d.dirty) {
                        self.go(d, Step::Sure(i));
                        return None;
                    }
                    if self.rows[i].touch(g, &mut d.dirty) {
                        return Some(Act::Choose(i));
                    }
                }
                if n < MOST && self.rows[n].touch(g, &mut d.dirty) {
                    self.address.clear();
                    self.go(d, Step::Whose);
                }
            }
            Step::Sure(i) => {
                let (keep, remove) = (self.left.touch(g, &mut d.dirty), self.right.touch(g, &mut d.dirty));
                if keep {
                    self.go(d, Step::Roster);
                }
                return remove.then_some(Act::Remove(i));
            }
            Step::Whose => {
                for (i, kind) in [Kind::Google, Kind::Microsoft, Kind::Other].into_iter().enumerate() {
                    if self.rows[i].touch(g, &mut d.dirty) {
                        self.kind = kind;
                        self.go(d, Step::Address);
                        return None;
                    }
                }
            }
            _ if self.typing() => {
                if let Some(i) = (0..self.endings().len()).find(|i| self.endings[*i].touch(g, &mut d.dirty)) {
                    for c in self.endings()[i].chars() {
                        self.field.push(c, &mut d.dirty);
                    }
                    self.keyboard.set_ready(true, &mut d.dirty);
                    d.redraw();
                    return None;
                }
                self.field.touch(g, &mut d.dirty);
                let event = self.keyboard.touch(g, now, &mut d.dirty)?;
                return self.write(d, event);
            }
            _ => {}
        }
        None
    }

    /// Le fini dell'indirizzo da proporre adesso.
    fn endings(&self) -> &'static [&'static str] {
        if self.step == Step::Address && self.wrong.is_none() && !self.field.text().contains('@') { ENDINGS[self.kind as usize] } else { &[] }
    }

    fn write(&mut self, d: &mut Desk, event: KeyEvent) -> Option<Act> {
        match event {
            KeyEvent::Char(c) => self.field.push(c, &mut d.dirty),
            KeyEvent::Backspace => self.field.pop(&mut d.dirty),
            KeyEvent::Enter => return self.enter(d),
        }
        self.keyboard.set_ready(!self.field.as_bytes().is_empty(), &mut d.dirty);
        if self.step == Step::Address {
            d.dirty.mark(ending(0));
        }
        None
    }

    pub fn tick(&mut self, d: &mut Desk, now: u64) {
        if self.typing()
            && let Some(event) = self.keyboard.tick(now)
        {
            self.write(d, event);
        }
    }

    pub fn next(&self) -> u64 {
        self.keyboard.repeats_at().unwrap_or(u64::MAX)
    }

    pub fn paint(&self, d: &Desk, p: &mut Painter) {
        let word = |w: Word| w.get(d.lang);
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        let title = match self.step {
            Step::Roster | Step::Sure(_) => Word::Accounts,
            Step::Whose => Word::Whose,
            Step::Address => Word::Address,
            Step::Password if self.kind == Kind::Google => Word::AppPassword,
            Step::Password => Word::Password,
            Step::Client => Word::Client,
            Step::ReadServer => Word::ReadServer,
            Step::SendServer => Word::SendServer,
            Step::Code => Word::Code,
            Step::Trying => Word::Entering,
        };
        p.label(&TITLE, HEAD, Align::Left, word(title).chars(), Color::Text, Color::Screen);
        let ramp = ramps(p.theme(), Color::Screen);
        match self.step {
            Step::Roster => {
                for (i, name) in self.names.iter().enumerate() {
                    self.rows[i].paint(p, name, None, Style::Normal, true, Color::Screen);
                    self.bins[i].paint_icon(p, Icon::Trash, Color::Error, Color::Screen);
                }
                if self.names.len() < MOST {
                    self.rows[self.names.len()].paint(p, word(Word::Add), Some(Icon::Plus), Style::Primary, true, Color::Screen);
                }
            }
            Step::Sure(i) => {
                let line = |y| Rect::new(0, y, 1024, 40);
                p.label(&BODY, line(200), Align::Center, word(Word::Forget).chars(), Color::Text, Color::Screen);
                p.label(&BODY, line(246), Align::Center, self.names.get(i).map_or("", |n| n).chars(), Color::Accent, Color::Screen);
                p.label(&SMALL, line(288), Align::Center, word(Word::ForgetNote).chars(), Color::Dim, Color::Screen);
                self.left.paint(p, word(Word::Cancel), None, Style::Normal, true, Color::Screen);
                self.right.paint(p, word(Word::ForgetYes), None, Style::Danger, true, Color::Screen);
            }
            Step::Whose => {
                for (b, name) in self.rows.iter().zip(["Gmail", "Outlook, Hotmail, Live", word(Word::Other)]) {
                    b.paint(p, name, None, Style::Normal, true, Color::Screen);
                }
            }
            Step::Code => {
                let Some((place, code)) = &self.code else {
                    return p.label(&BODY, Rect::new(0, 270, 1024, 60), Align::Center, word(Word::Asking).chars(), Color::Dim, Color::Screen);
                };
                self.help.paint(&d.t, p, HELP, &ramp);
                place.paint(&d.t, p, (12, 190), &ramp);
                p.round(Rect::new(162, 260, 700, 150), R16, Color::Panel, Color::Screen);
                let on = ramps(p.theme(), Color::Panel);
                code.paint(&d.t, p, (12, 260 + (150 - code.height) / 2), &on);
                p.label(&SMALL, Rect::new(0, 430, 1024, 40), Align::Center, word(Word::Waiting).chars(), Color::Dim, Color::Screen);
            }
            Step::Trying => p.label(&BODY, Rect::new(0, 270, 1024, 60), Align::Center, self.address.chars(), Color::Accent, Color::Screen),
            _ => {
                self.wrong.as_ref().unwrap_or(&self.help).paint(&d.t, p, HELP, &ramp);
                for (b, text) in self.endings.iter().zip(self.endings()) {
                    b.paint(p, text, None, Style::Normal, true, Color::Screen);
                }
                self.field.paint(p);
                self.keyboard.paint(p, d.lang, Text::Next);
            }
        }
    }
}

fn paragraph(d: &mut Desk, text: &str, ink: u8) -> Flow {
    flow(&mut d.t, [Span { text, look: Look::new(18), ink }], Shape::new(968))
}

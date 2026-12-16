//! Rusty-M4il: la posta.
//!
//! [`shelf`] è l'elenco, [`read`] la lettera aperta, [`write`] quella da scrivere, [`enroll`] le caselle. [`courier`] parla
//! coi server. Qui si tengono insieme: ogni giro sente le dita, porta avanti il fattorino e ridisegna ciò che è cambiato.
//!
//! Lettere, indirizzi e password sono dell'utente: nel registro non ci vanno mai.
#![no_std]

extern crate alloc;

pub mod courier;
pub mod enroll;
pub mod read;
pub mod shelf;
pub mod words;
pub mod write;

use alloc::{
    boxed::Box,
    format,
    rc::Rc,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use courier::{Ask, Courier, News, Trouble, sent_folder};
use enroll::{Enroll, Step};
use read::{File, Reader, answer_to};
use rusty_mail::{
    account::{Account, Secret, pack, unpack},
    imap::{Folder, Mark, Use},
    letter::{Draft, Head, Person, about},
};
use rusty_sdk::{App, abi, files, input, keep, kept, now, wait_until};
use rusty_tls::Trust;
use rusty_type::Type;
use rusty_ui::{
    Bands, Buffers, Painter, Rect,
    input::{Gesture, Pointer},
    strings::Lang,
    theme::{Color, DARK, Ramp, Theme},
};
use shelf::Shelf;
use words::{Word, explain, full};
use write::Writer;

/// Ciò che serve a ogni schermata.
pub struct Desk {
    pub lang: Lang,
    pub t: Type,
    pub dirty: Bands,
}

impl Desk {
    pub fn redraw(&mut self) {
        self.dirty = Bands::ALL;
    }
}

/// I numeri degli inchiostri nei testi impaginati.
pub struct Ink;

impl Ink {
    pub const TEXT: u8 = 0;
    pub const DIM: u8 = 1;
    pub const ACCENT: u8 = 2;
    pub const LINK: u8 = 3;
    pub const ERROR: u8 = 4;
}

/// Le sfumature degli inchiostri su un fondo.
pub fn ramps<'a>(theme: &'a Theme, under: Color) -> impl Fn(u8) -> &'a Ramp {
    move |ink| {
        let color = match ink {
            Ink::TEXT => Color::Text,
            Ink::DIM => Color::Dim,
            Ink::ERROR => Color::Error,
            _ => Color::Accent,
        };
        theme.ramp(under, color)
    }
}

/// Che cosa c'è a schermo.
enum View {
    Shelf,
    Read(Box<Reader>),
    Write(Box<Writer>),
    Enroll(Box<Enroll>),
}

/// Ogni quanto si guarda se c'è posta nuova.
const LOOK_US: u64 = 60_000_000;

struct Mail {
    desk: Desk,
    trust: Rc<Trust>,
    accounts: Vec<Account>,
    which: usize,
    courier: Option<Courier>,
    folders: Vec<Folder>,
    open: usize,
    heads: Vec<Head>,
    below: u32,
    shelf: Shelf,
    view: View,
    look_at: u64,
    /// La casella che si sta provando.
    trying: Option<Account>,
    /// L'allegato in arrivo.
    saving: Option<usize>,
    /// Dove si era prima di passare la mano a un'altra app: cartella e lettera.
    resume: Option<(String, u32)>,
}

impl Mail {
    fn new(app: &App, trust: Trust) -> Self {
        let mut room = vec![0; abi::KEPT];
        let accounts = kept(&mut room).and_then(|n| unpack(&room[..n])).unwrap_or_default();
        room.fill(0);
        let mut m = Self {
            desk: Desk { lang: if app.english { Lang::En } else { Lang::It }, t: Type::new(), dirty: Bands::ALL },
            trust: Rc::new(trust),
            accounts,
            which: 0,
            courier: None,
            folders: Vec::new(),
            open: 0,
            heads: Vec::new(),
            below: 0,
            shelf: Shelf::new(),
            view: View::Shelf,
            look_at: u64::MAX,
            trying: None,
            saving: None,
            resume: None,
        };
        let mut which = 0;
        if let Some((n, folder, uid)) = core::str::from_utf8(app.state).ok().and_then(|s| {
            let mut parts = s.splitn(3, '\n');
            Some((parts.next()?.parse::<usize>().ok()?, parts.next()?.parse::<u32>().ok()?, parts.next()?)).map(|(n, uid, f)| (n, f, uid))
        }) {
            which = n;
            m.resume = Some((folder.into(), uid));
        }
        if m.accounts.is_empty() {
            m.show_accounts();
        } else {
            m.enter(which.min(m.accounts.len() - 1));
        }
        m
    }

    fn word(&self, w: Word) -> &'static str {
        w.get(self.desk.lang)
    }

    fn show(&mut self, view: View) {
        self.shelf.cancel(&mut self.desk);
        self.view = view;
        self.desk.redraw();
    }

    fn show_accounts(&mut self) {
        let e = Enroll::new(&mut self.desk, &self.accounts);
        self.show(View::Enroll(Box::new(e)));
    }

    /// Entra in una casella.
    fn enter(&mut self, which: usize) {
        self.which = which;
        let account = self.accounts[which].clone();
        self.shelf.set_account(&mut self.desk, &account.address);
        (self.folders, self.heads, self.below, self.open, self.look_at) = (Vec::new(), Vec::new(), 0, 0, u64::MAX);
        let note = self.word(Word::Entering);
        self.shelf.set_note(&mut self.desk, note, false);
        let courier = Courier::new(account, self.trust.clone());
        courier.ask(Ask::Folders);
        self.courier = Some(courier);
        self.show(View::Shelf);
    }

    fn save_accounts(&mut self) -> bool {
        let mut data = pack(&self.accounts);
        let kept = keep(if self.accounts.is_empty() { &[] } else { &data }).is_ok();
        data.fill(0);
        kept
    }

    fn account(&self) -> &Account {
        &self.accounts[self.which]
    }

    fn ask(&self, ask: Ask) {
        if let Some(c) = &self.courier {
            c.ask(ask);
        }
    }

    fn trash(&self) -> Option<&str> {
        let here = self.folders.get(self.open)?;
        (here.role != Use::Trash).then_some(())?;
        self.folders.iter().find(|f| f.role == Use::Trash).map(|f| f.path.as_str())
    }

    fn open_folder(&mut self, i: usize) {
        let Some(path) = self.folders.get(i).map(|f| f.path.clone()) else { return };
        self.open = i;
        self.heads.clear();
        self.shelf.set_open(&mut self.desk, i);
        self.shelf.set_heads(&mut self.desk, &[], 0);
        let note = self.word(Word::Reading);
        self.shelf.set_note(&mut self.desk, note, false);
        self.ask(Ask::Open(path));
    }

    fn open_letter(&mut self, i: usize) {
        let Some(h) = self.heads.get(i) else { return };
        // Una bozza si continua: qui si rispedisce com'è, e quella sul server resta.
        let reader = Reader::new(&mut self.desk, h, &self.accounts[self.which].address, self.folders.iter().any(|f| f.role == Use::Trash) && self.folders.get(self.open).is_some_and(|f| f.role != Use::Trash));
        if let Some(piece) = h.text() {
            self.ask(Ask::Read { uid: h.uid, piece: piece.clone() });
        }
        self.saving = None;
        self.show(View::Read(Box::new(reader)));
    }

    /// Dov'è nell'elenco la lettera con questo numero.
    fn find(&self, uid: u32) -> Option<usize> {
        self.heads.iter().position(|h| h.uid == uid)
    }

    fn set_seen(&mut self, uid: u32, seen: bool) {
        if let Some(i) = self.find(uid).filter(|i| self.heads[*i].seen != seen) {
            self.heads[i].seen = seen;
            self.shelf.renew(&mut self.desk, i, &self.heads[i]);
            self.ask(Ask::Mark { uid, mark: Mark::Seen, on: seen });
        }
    }

    fn news(&mut self, news: News, t: u64) {
        match news {
            News::Folders(folders) => {
                if let Some(account) = self.trying.take() {
                    return self.accept(account);
                }
                self.folders = folders;
                let wanted = self.resume.as_ref().map(|r| r.0.as_str());
                let i = wanted.and_then(|w| self.folders.iter().position(|f| f.path == w)).unwrap_or(0);
                self.shelf.set_folders(&mut self.desk, &self.folders, i);
                self.open_folder(i);
            }
            News::Opened { path, heads, below } => {
                if self.folders.get(self.open).is_none_or(|f| f.path != path) {
                    // Intanto l'utente ha aperto un'altra cartella.
                    return;
                }
                self.shelf.set_heads(&mut self.desk, &heads, below);
                (self.heads, self.below, self.look_at) = (heads, below, t + LOOK_US);
                if let Some((_, uid)) = self.resume.take()
                    && let Some(i) = self.find(uid)
                {
                    self.open_letter(i);
                }
            }
            News::More { heads, below } => {
                self.shelf.add_below(&mut self.desk, &heads, below);
                self.heads.extend(heads);
                self.below = below;
            }
            News::Checked { heads, total } => {
                self.look_at = t + LOOK_US;
                let had = self.below + self.heads.len() as u32;
                if heads.is_empty() && total != had {
                    // È cambiato troppo: si rilegge, ma non sotto gli occhi di chi sta leggendo.
                    if matches!(self.view, View::Shelf) {
                        self.ask(Ask::Open(self.folders[self.open].path.clone()));
                    }
                } else if !heads.is_empty() {
                    self.shelf.add_above(&mut self.desk, &heads);
                    self.heads.splice(0..0, heads);
                }
            }
            News::Page { uid, page } => {
                let View::Read(r) = &mut self.view else { return };
                if r.uid == uid {
                    r.set_page(&mut self.desk, &page);
                    self.set_seen(uid, true);
                }
            }
            News::Progress(n) => self.file(File::Coming(n)),
            News::Saved(path) => {
                let app = files::opener(&path);
                self.file(File::Here(path, app));
                self.saving = None;
            }
            News::Sent => {
                if let View::Write(w) = &self.view {
                    if let Some(i) = w.answers.and_then(|uid| self.find(uid)) {
                        self.heads[i].answered = true;
                    }
                    self.show(View::Shelf);
                }
            }
            News::Done => {}
            News::Invite(invite) => {
                if let View::Enroll(e) = &mut self.view {
                    e.set_invite(&mut self.desk, &invite);
                }
            }
            News::Permit(refresh) => self.permit(refresh),
            News::Wrong(ask, trouble) => self.wrong(*ask, &trouble, t),
        }
    }

    fn file(&mut self, state: File) {
        if let (View::Read(r), Some(i)) = (&mut self.view, self.saving) {
            r.set_file(&mut self.desk, i, state);
        }
    }

    /// Un permesso nuovo: per una casella che si sta aggiungendo, o al posto di quello di prima.
    fn permit(&mut self, refresh: String) {
        if let View::Enroll(e) = &mut self.view
            && e.step() == Step::Code
        {
            if let Some(act) = e.permitted(&mut self.desk, refresh) {
                self.enroll(act);
            }
            return;
        }
        let account = match &mut self.trying {
            Some(a) => a,
            None => match self.accounts.get_mut(self.which) {
                Some(a) => a,
                None => return,
            },
        };
        if let Secret::Permit { refresh: r, .. } = &mut account.secret {
            *r = refresh;
        }
        if self.trying.is_none() {
            self.save_accounts();
        }
    }

    /// Si è entrati: la casella si conserva.
    fn accept(&mut self, account: Account) {
        let i = match self.accounts.iter().position(|a| a.address.eq_ignore_ascii_case(&account.address)) {
            Some(i) => (self.accounts[i] = account, i).1,
            None => (self.accounts.push(account), self.accounts.len() - 1).1,
        };
        if self.save_accounts() {
            return self.enter(i);
        }
        self.accounts.pop();
        let full = self.word(Word::Full);
        if let View::Enroll(e) = &mut self.view {
            e.fail(&mut self.desk, full, false);
        }
    }

    fn wrong(&mut self, ask: Ask, trouble: &Trouble, t: u64) {
        let why = explain(trouble, self.desk.lang);
        match ask {
            Ask::Folders | Ask::Invite { .. } if matches!(self.view, View::Enroll(_)) => {
                self.trying = None;
                let server = matches!(trouble, Trouble::Server | Trouble::Unsafe);
                if let View::Enroll(e) = &mut self.view {
                    e.fail(&mut self.desk, &why, server);
                }
            }
            Ask::Folders | Ask::Open(_) => self.shelf.set_note(&mut self.desk, &why, true),
            Ask::More { .. } => self.shelf.forgive(),
            // Non c'era niente di nuovo da sapere: si riprova più tardi.
            Ask::Check { .. } => self.look_at = t + LOOK_US,
            Ask::Read { uid, .. } => {
                if let View::Read(r) = &mut self.view
                    && r.uid == uid
                {
                    r.set_wrong(&mut self.desk, &why);
                }
            }
            Ask::Save { .. } => {
                self.file(File::Wrong(why));
                self.saving = None;
            }
            Ask::Send { .. } => {
                if let View::Write(w) = &mut self.view {
                    w.set_wrong(&mut self.desk, why);
                }
            }
            // L'elenco ha già creduto che riuscisse: si rilegge la verità.
            Ask::Mark { .. } | Ask::Carry { .. } => {
                if matches!(self.view, View::Shelf) {
                    self.open_folder(self.open);
                }
            }
            // Di una copia che non si è potuta fare non ci si può fare niente, e la lettera è arrivata.
            Ask::File { .. } | Ask::Invite { .. } => {}
        }
    }

    /// Un gesto. `false`: si esce dall'app.
    fn touch(&mut self, g: Gesture, t: u64) -> bool {
        match &mut self.view {
            View::Shelf => {
                let Some(act) = self.shelf.touch(&mut self.desk, g, t) else { return true };
                match act {
                    shelf::Act::Leave => return false,
                    shelf::Act::Accounts => self.show_accounts(),
                    shelf::Act::Write => self.write(Draft::default(), None),
                    shelf::Act::Folder(i) => self.open_folder(i),
                    shelf::Act::Letter(i) => self.open_letter(i),
                    shelf::Act::More => {}
                    shelf::Act::Again => self.enter(self.which),
                }
            }
            View::Read(r) => {
                if let Some(act) = r.touch(&mut self.desk, g, t) {
                    self.read(act);
                }
            }
            View::Write(w) => match w.touch(&mut self.desk, g, t) {
                Some(write::Act::Back) => self.show(View::Shelf),
                Some(write::Act::Send) => {
                    let (mut draft, answers) = (w.draft.clone(), w.answers);
                    let a = self.account();
                    draft.from = Person { name: a.name.clone(), address: a.address.clone() };
                    let sent = sent_folder(a, &self.folders);
                    self.ask(Ask::Send { draft: Box::new(draft), answers, sent });
                }
                None => {}
            },
            View::Enroll(e) => {
                if let Some(act) = e.touch(&mut self.desk, g, t) {
                    return self.enroll(act);
                }
            }
        }
        true
    }

    fn enroll(&mut self, act: enroll::Act) -> bool {
        match act {
            enroll::Act::Back if self.accounts.is_empty() => return false,
            enroll::Act::Back if self.courier.is_none() => self.enter(self.which.min(self.accounts.len() - 1)),
            enroll::Act::Back => self.show(View::Shelf),
            enroll::Act::Choose(i) => self.enter(i),
            enroll::Act::Remove(i) => {
                if i < self.accounts.len() {
                    self.accounts.remove(i);
                    self.save_accounts();
                    (self.courier, self.which) = (None, 0);
                    self.show_accounts();
                }
            }
            enroll::Act::Invite(client) => {
                // L'account vero si fa dopo: qui serve solo qualcuno che parli con Microsoft.
                let kind = rusty_mail::account::Kind::Microsoft;
                let (imap, smtp) = kind.servers("");
                let secret = Secret::Permit { client: client.clone(), refresh: String::new() };
                let courier = Courier::new(Account { kind, address: String::new(), name: String::new(), secret, imap, smtp }, self.trust.clone());
                courier.ask(Ask::Invite { client });
                self.courier = Some(courier);
            }
            enroll::Act::Try(account) => {
                let courier = Courier::new(account.clone(), self.trust.clone());
                courier.ask(Ask::Folders);
                (self.courier, self.trying) = (Some(courier), Some(account));
            }
            enroll::Act::Stop => (self.courier, self.trying) = (None, None),
        }
        true
    }

    fn read(&mut self, act: read::Act) {
        let View::Read(r) = &self.view else { return };
        let uid = r.uid;
        let head = self.find(uid).map(|i| self.heads[i].clone());
        match act {
            read::Act::Back => {
                if self.saving.take().is_some() {
                    // Un allegato lasciato a metà non si aspetta: si ricomincia con un collegamento nuovo.
                    self.restart();
                }
                self.show(View::Shelf);
            }
            read::Act::Unread => {
                self.set_seen(uid, false);
                self.show(View::Shelf);
            }
            read::Act::Delete => {
                if let (Some(to), Some(i)) = (self.trash().map(ToString::to_string), self.find(uid)) {
                    self.ask(Ask::Carry { uid, to });
                    self.heads.remove(i);
                    self.shelf.remove(&mut self.desk, i);
                    self.show(View::Shelf);
                }
            }
            read::Act::Reply { all } => {
                if let Some(h) = head {
                    let draft = Draft {
                        to: answer_to(&h, &self.account().address, all),
                        subject: about(&h.subject, "Re"),
                        text: self.quote(&h),
                        answers: h.id.clone(),
                        references: h.references.clone(),
                        ..Draft::default()
                    };
                    self.write(draft, Some(uid));
                }
            }
            read::Act::Forward => {
                if let Some(h) = head {
                    let lang = self.desk.lang;
                    let top = format!("\n\n---- {} ----\n{}\n{}\n{}\n\n", Word::Forwarded.get(lang), h.from.address, full(h.date, lang), h.subject);
                    let draft = Draft { subject: about(&h.subject, if lang == Lang::It { "I" } else { "Fwd" }), text: top + &self.text(), ..Draft::default() };
                    self.write(draft, None);
                }
            }
            read::Act::Save(i) => {
                if self.saving.is_none()
                    && let Some(piece) = head.as_ref().and_then(|h| h.attachments().nth(i))
                {
                    self.saving = Some(i);
                    self.file(File::Coming(0));
                    self.ask(Ask::Save { uid, piece: piece.clone() });
                }
            }
            read::Act::Launch(path) => {
                let folder = self.folders.get(self.open).map_or("", |f| f.path.as_str());
                // Torna solo se non si può: allora si resta qui.
                let _ = files::hand(&path, format!("{}\n{uid}\n{folder}", self.which).as_bytes());
            }
        }
    }

    /// Un fattorino nuovo sulla stessa cartella, senza toccare ciò che si vede.
    fn restart(&mut self) {
        let courier = Courier::new(self.account().clone(), self.trust.clone());
        if let Some(f) = self.folders.get(self.open) {
            courier.ask(Ask::Open(f.path.clone()));
        }
        self.courier = Some(courier);
    }

    /// Il testo della lettera aperta.
    fn text(&self) -> String {
        let View::Read(r) = &self.view else { return String::new() };
        r.plain()
    }

    /// La lettera aperta, sotto la risposta.
    fn quote(&self, h: &Head) -> String {
        let lang = self.desk.lang;
        let mut out = format!("\n\n{}, {} {}:\n", full(h.date, lang), h.from.shown(), Word::Wrote.get(lang));
        for l in self.text().lines().take(400) {
            out.push_str(if l.starts_with('>') { ">" } else { "> " });
            out.push_str(l);
            out.push('\n');
        }
        out
    }

    fn write(&mut self, draft: Draft, answers: Option<u32>) {
        let mut known: Vec<Person> = Vec::new();
        let me = self.account().address.clone();
        for p in self.heads.iter().flat_map(|h| core::iter::once(&h.from).chain(&h.to)) {
            if !p.address.eq_ignore_ascii_case(&me) && known.iter().all(|k| !k.address.eq_ignore_ascii_case(&p.address)) {
                known.push(p.clone());
            }
        }
        let w = Writer::new(&mut self.desk, draft, answers, known);
        self.show(View::Write(Box::new(w)));
    }

    fn typing(&self) -> bool {
        match &self.view {
            View::Write(w) => w.typing(),
            View::Enroll(e) => e.typing(),
            _ => false,
        }
    }

    /// Fa passare il tempo, e dice quando richiamarlo se non succede altro.
    fn tick(&mut self, t: u64) -> u64 {
        while let Some(news) = self.courier.as_mut().and_then(Courier::turn) {
            self.news(news, t);
        }
        let mut next = u64::MAX;
        match &mut self.view {
            View::Shelf => {
                if self.shelf.tick(&mut self.desk, t) == Some(shelf::Act::More) {
                    self.ask(Ask::More { below: self.below });
                }
                next = next.min(self.shelf.next(t));
            }
            View::Read(r) => {
                r.tick(&mut self.desk, t);
                next = next.min(r.next(t));
            }
            View::Write(w) => {
                w.tick(&mut self.desk, t);
                next = next.min(w.next());
            }
            View::Enroll(e) => {
                e.tick(&mut self.desk, t);
                next = next.min(e.next());
            }
        }
        if t >= self.look_at {
            self.look_at = u64::MAX;
            self.ask(Ask::Check { had: self.below + self.heads.len() as u32 });
        }
        next.min(self.look_at).min(self.courier.as_ref().map_or(u64::MAX, |c| c.next(t)))
    }
}

/// Solo ciò che si disegna: lo fanno due fili insieme, e il fattorino non si può spartire.
struct Show<'a>(&'a Desk, &'a Shelf, &'a View);

impl rusty_sdk::Picture for Show<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        let p = &mut Painter::new(rows, width, y as i32, &DARK);
        p.fill(Rect::new(0, 0, 1024, 600), Color::Screen);
        match self.2 {
            View::Shelf => self.1.paint(self.0, p),
            View::Read(r) => r.paint(self.0, p),
            View::Write(w) => w.paint(self.0, p),
            View::Enroll(e) => e.paint(self.0, p),
        }
    }
}

pub fn main(app: App) {
    run(app, Trust::web());
}

/// Come [`main`], fidandosi di chi si vuole: per provarla contro un server finto.
pub fn run(mut app: App, trust: Trust) {
    let mut mail = Mail::new(&app, trust);
    let (mut pointer, mut buffers) = (Pointer::new(), Buffers::<{ abi::FRAMES }>::new());
    // Il dito che ha aperto l'app non tocca niente di ciò che c'è dentro.
    pointer.ignore(&input().0);
    loop {
        let t = now();
        for g in pointer.update(&input().0, mail.typing()).into_iter().flatten() {
            if !mail.touch(g, t) {
                return;
            }
        }
        let next = mail.tick(t);
        let bands = buffers.plan(mail.desk.dirty.take(), app.screen.back_index());
        if !bands.is_empty() {
            app.screen.draw(&Show(&mail.desk, &mail.shelf, &mail.view), bands.iter());
            app.screen.show();
        } else {
            wait_until(next);
        }
    }
}

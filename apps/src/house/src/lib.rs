//! Home Assistant (sotto-piano H): la casa dal tablet. Il dialogo col server è in `rusty-house`, le schermate in [`face`];
//! qui ci sono i tocchi, il controller e i lavori in corso.
//!
//! La password va solo al server e si dimentica subito: il sistema tiene, nella memoria della scheda, l'indirizzo e il
//! *refresh token*, che "Scollega" fa cancellare anche al server.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod face;

use alloc::{boxed::Box, format, rc::Rc, string::String, vec::Vec};
use core::{future::Future, pin::pin, task::Poll};
use face::{COLUMNS, Cell, Face, Focus, Form, Open, PAGES, Page, What};
use rusty_house::{
    Trouble,
    control::{self, Call, Control, Dial},
    link::{self, Line},
    login::{self, Step as Door, Tokens},
    model::{Entity, House, News, alphabetical},
    words,
};
use rusty_sdk::{
    App,
    files::{Task, poll},
    input, log, now, wait_until,
};
use rusty_ui::{
    Bands, Buffers, Painter, Rect,
    input::{Gesture, Pointer},
    keyboard::{KeyEvent, Keyboard},
    steer::{Step, Steer},
    strings::Lang,
    theme::DARK,
};
use rusty_web::{Error, net::Net};

/// Quanto si aspetta che un indirizzo risponda, e che finisca un accesso.
const KNOCK: u64 = 6_000_000;
const ENTER: u64 = 20_000_000;
/// Dopo quanto uno stato mostrato in anticipo, e mai confermato, torna com'era.
const HOPE: u64 = 4_000_000;
/// I tocchi su meno e più si raccolgono: parte solo l'ultimo valore.
const SETTLE: u64 = 500_000;
const TOAST: u64 = 4_000_000;
/// Ogni quanto si rifanno i conti dei gruppi mentre gli stati cambiano.
const RECOUNT: u64 = 500_000;

/// `work`, ma non oltre `patience` microsecondi.
async fn within<T>(patience: u64, work: impl Future<Output = Result<T, Trouble>>) -> Result<T, Trouble> {
    let limit = now() + patience;
    let mut work = pin!(work);
    core::future::poll_fn(|cx| match work.as_mut().poll(cx) {
        Poll::Pending if now() > limit => Poll::Ready(Err(Trouble::Net(Error::Late))),
        r => r,
    })
    .await
}

/// Cerca il server fra gli indirizzi possibili ed entra. Torna l'indirizzo buono.
async fn enter(addresses: Vec<String>, user: String, password: String) -> Result<(String, Door), Trouble> {
    let mut last = Trouble::Net(Error::Url);
    for base in addresses {
        match within(KNOCK, login::begin(&mut Net::web(), &base)).await {
            Ok(flow) => {
                let door = within(ENTER, login::password(&mut Net::web(), &base, &flow, &user, &password)).await?;
                return Ok((base, door));
            }
            // Se da una parte risponde qualcuno e dall'altra nessuno, conta chi ha risposto.
            Err(e) if !matches!(last, Trouble::Server(_)) => last = e,
            Err(_) => {}
        }
    }
    Err(last)
}

async fn confirm(base: String, flow: String, code: String) -> Result<(String, Door), Trouble> {
    let door = within(ENTER, login::code(&mut Net::web(), &base, &flow, &code)).await?;
    Ok((base, door))
}

async fn renew(base: String, refresh: String) -> Result<String, Trouble> {
    within(ENTER, login::renew(&mut Net::web(), &base, &refresh)).await
}

async fn talk(base: String, access: String, line: Rc<Line>) -> Trouble {
    let mut seed = [0; 4];
    rusty_sdk::random(&mut seed);
    link::run(&mut Net::web(), &base, &access, u32::from_le_bytes(seed), &line).await
}

/// L'indirizzo e il refresh token, come li tiene il sistema.
fn remembered() -> Option<(String, String)> {
    let mut room = alloc::vec![0; rusty_sdk::abi::KEPT];
    let n = rusty_sdk::kept(&mut room)?;
    let (base, refresh) = core::str::from_utf8(&room[..n]).ok()?.split_once('\n')?;
    Some((base.into(), refresh.into()))
}

/// Il riquadro dell'area dentro un dispositivo, e nella scelta dell'area "come il dispositivo". "Senza area" è la chiave vuota.
const AREA: &str = "\u{1}area";
const FOLLOW: &str = "\u{1}segue";

/// Che cosa si sposta fra le aree.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Device(String),
    Entity(String),
}

/// La scelta dell'area, e com'era la pagina prima.
struct Moving {
    target: Target,
    name: String,
    /// La chiave dell'area di adesso.
    now: String,
    /// Il dispositivo dell'entità, se ne ha uno: si può seguirlo.
    device: Option<usize>,
    open: Option<Open>,
    scroll: i32,
}

/// Uno stato mostrato prima che il server lo confermi.
struct Hope {
    call: u32,
    entity: String,
    old: String,
    since: u64,
}

struct Home {
    face: Face,
    house: House,
    line: Rc<Line>,
    /// L'indirizzo e il refresh token, se si è entrati.
    pass: Option<(String, String)>,
    /// Il gruppo aperto: l'area, il dispositivo o il tipo.
    group: Option<String>,
    /// Dov'era scorsa la pagina dei gruppi.
    above: i32,
    // I lavori in corso.
    entering: Option<Task<Result<(String, Door), Trouble>>>,
    /// L'accesso in due passi: l'indirizzo e il modulo che aspetta il codice.
    second: Option<(String, String)>,
    renewing: Option<Task<Result<String, Trouble>>>,
    talking: Option<Task<Trouble>>,
    leaving: Option<Task<Result<(), Trouble>>>,
    retry: u64,
    pause: u64,
    asked: bool,
    began: u64,
    hopes: Vec<Hope>,
    /// La scelta dell'area aperta, e gli spostamenti che aspettano il sì del server.
    moving: Option<Moving>,
    moves: Vec<(u32, Target, Option<String>)>,
    /// Il regolatore da mandare, e quando; dopo, quando smettere di mostrarlo se il server tace.
    send_at: Option<u64>,
    forget_at: u64,
    toast_until: u64,
    recount: Option<u64>,
    now: i64,
    // Il dito e il controller.
    down: Option<(i32, i32)>,
    dragged: bool,
    from: i32,
    held: Option<usize>,
    steer: Steer,
    dirty: Bands,
}

impl Home {
    fn new(language: u8) -> Self {
        let mut h = Self {
            face: Face::new(Lang::from_code(language)),
            house: House::default(),
            line: Rc::default(),
            pass: remembered(),
            group: None,
            above: 0,
            entering: None,
            second: None,
            renewing: None,
            talking: None,
            leaving: None,
            retry: 0,
            pause: 0,
            asked: false,
            began: now(),
            hopes: Vec::new(),
            moving: None,
            moves: Vec::new(),
            send_at: None,
            forget_at: u64::MAX,
            toast_until: 0,
            recount: None,
            now: 0,
            down: None,
            dragged: false,
            from: 0,
            held: None,
            steer: Steer::new(),
            dirty: Bands::ALL,
        };
        match h.pass {
            Some(_) => h.fill(),
            None => h.show_form(None),
        }
        h
    }

    fn redraw(&mut self) {
        self.dirty = Bands::ALL;
    }

    fn toast(&mut self, text: String) {
        self.face.toast = Some(text);
        self.toast_until = now() + TOAST;
        self.redraw();
    }

    fn show_form(&mut self, note: Option<&'static str>) {
        let address = self.pass.take().map(|p| p.0).unwrap_or_default();
        let which = !address.is_empty() as usize;
        self.face.form = Some(Form { text: [address, String::new(), String::new()], which, show: false, code: false, busy: false, note, keyboard: Keyboard::new(face::H - Keyboard::HEIGHT) });
        (self.renewing, self.talking, self.face.live, self.face.open, self.group) = (None, None, false, None, None);
        self.house = House::default();
        self.redraw();
    }

    // ---- L'accesso ----

    fn submit(&mut self) {
        let Some(f) = self.face.form.as_mut() else { return };
        if f.busy || !f.full() {
            return;
        }
        if f.code {
            let Some((base, flow)) = self.second.clone() else { return };
            self.entering = Some(Box::pin(confirm(base, flow, f.text[0].clone())));
        } else {
            let addresses = login::addresses(&f.text[0]);
            if addresses.is_empty() {
                f.note = Some(self.face.words.bad_address);
                self.redraw();
                return;
            }
            self.entering = Some(Box::pin(enter(addresses, f.text[1].trim().into(), f.text[2].clone())));
        }
        (f.busy, f.note) = (true, None);
        self.redraw();
    }

    fn entered(&mut self, r: Result<(String, Door), Trouble>) {
        let w = self.face.words;
        let Some(f) = self.face.form.as_mut() else { return };
        f.busy = false;
        match r {
            Ok((base, Door::In(Tokens { refresh, access }))) => {
                if rusty_sdk::keep(format!("{base}\n{refresh}").as_bytes()).is_err() {
                    log!("casa: il sistema non ha tenuto l'accesso");
                }
                log!("casa: accesso riuscito");
                self.face.form = None;
                self.second = None;
                self.pass = Some((base, refresh));
                self.connect(access);
                self.fill();
            }
            Ok((base, Door::Code(flow))) => {
                self.second = Some((base, flow));
                f.text = Default::default();
                (f.code, f.which, f.show) = (true, 0, true);
            }
            Err(t) => {
                log!("casa: accesso non riuscito, {t:?}");
                f.note = Some(match t {
                    Trouble::Wrong if f.code => w.wrong_code,
                    Trouble::Wrong | Trouble::Denied => w.wrong,
                    Trouble::Server(_) => w.not_house,
                    Trouble::Net(_) => w.no_server,
                });
                // Dopo un errore il server può aver chiuso il modulo: col codice si riprova dallo stesso, e se non c'è
                // più si ricomincia.
                if f.code && !matches!(t, Trouble::Wrong) {
                    self.show_form(Some(w.denied));
                }
            }
        }
        self.redraw();
    }

    fn connect(&mut self, access: String) {
        let Some((base, _)) = &self.pass else { return };
        self.line = Rc::default();
        self.asked = false;
        self.began = now();
        self.talking = Some(Box::pin(talk(base.clone(), access, self.line.clone())));
    }

    /// "Scollega": lo dimenticano sia il tablet sia il server.
    fn forget(&mut self) {
        if let Some((base, refresh)) = self.pass.take() {
            self.leaving = Some(Box::pin(async move { within(KNOCK, login::revoke(&mut Net::web(), &base, &refresh)).await }));
        }
        let _ = rusty_sdk::keep(&[]);
        self.face.sure = false;
        self.show_form(None);
    }

    fn type_key(&mut self, e: KeyEvent) {
        let Some(f) = self.face.form.as_mut() else { return };
        self.dirty = Bands::ALL;
        if f.busy {
            return;
        }
        let i = f.which;
        match e {
            KeyEvent::Char(c) if f.text[i].chars().count() < 128 => f.text[i].push(c),
            KeyEvent::Char(_) => {}
            KeyEvent::Backspace => _ = f.text[i].pop(),
            KeyEvent::Enter => match (0..f.fields()).map(|k| (i + 1 + k) % f.fields()).find(|&k| f.text[k].trim().is_empty()) {
                Some(k) => f.which = k,
                None => self.submit(),
            },
        }
    }

    // ---- Ciò che si vede ----

    fn cell_of(&self, e: &Entity) -> Cell {
        Cell {
            key: e.id.clone(),
            title: e.name.clone(),
            detail: words::state(e, self.face.english, self.now),
            sign: face::sign(e.domain(), &e.text("device_class").unwrap_or_default()),
            on: control::active(e),
            lost: e.lost(),
            taps: control::tap(e).is_some(),
        }
    }

    /// A quale gruppo della pagina appartiene un'entità.
    fn key_of(&self, e: &Entity) -> Option<String> {
        let h = &self.house;
        match self.face.page {
            Page::Areas => (!e.hidden).then(|| e.area.map(|a| h.areas[a].id.clone()).unwrap_or_default()),
            Page::Devices => e.device.map(|d| h.devices[d].id.clone()),
            Page::Types => (!e.hidden).then(|| e.domain().into()),
            _ => None,
        }
    }

    fn title_of(&self, key: &str) -> String {
        let h = &self.house;
        match self.face.page {
            Page::Areas => h.areas.iter().find(|a| a.id == key).map_or_else(|| self.face.words.no_area.into(), |a| a.name.clone()),
            Page::Devices => h.devices.iter().find(|d| d.id == key).map_or_else(String::new, |d| d.name.clone()),
            _ => words::domain(key, self.face.english),
        }
    }

    /// Rifà i riquadri della pagina scelta.
    fn fill(&mut self) {
        if self.moving.is_some() {
            return self.fill_areas();
        }
        let mut cells: Vec<(usize, Cell)> = Vec::new();
        let grouped = matches!(self.face.page, Page::Areas | Page::Devices | Page::Types);
        if grouped && self.group.is_none() {
            // Quante cose ha ogni gruppo, e quante in funzione.
            let mut count: Vec<(String, usize, usize)> = Vec::new();
            for e in &self.house.entities {
                let Some(key) = self.key_of(e) else { continue };
                let on = control::active(e) as usize;
                match count.iter_mut().find(|c| c.0 == key) {
                    Some(c) => (c.1, c.2) = (c.1 + 1, c.2 + on),
                    None => count.push((key, 1, on)),
                }
            }
            for (key, all, on) in count {
                let w = self.face.words;
                let mut detail = format!("{all} {}", w.things[(all != 1) as usize]);
                if on > 0 {
                    detail.push_str(&format!(" · {on} {}", w.on[(on != 1) as usize]));
                }
                let (rank, sign) = match self.face.page {
                    Page::Types => (words::rank(&key), face::sign(&key, "")),
                    Page::Devices => (0, face::DEVICE),
                    // "Senza area" in fondo.
                    _ => (key.is_empty() as usize, face::FOLDER),
                };
                cells.push((rank, Cell { title: self.title_of(&key), key, detail, sign, on: on > 0 && self.face.page != Page::Devices, lost: false, taps: false }));
            }
        } else if self.face.page != Page::Server {
            for e in &self.house.entities {
                let mine = match self.face.page {
                    Page::Automations => e.domain() == "automation",
                    Page::Scenes => matches!(e.domain(), "scene" | "script"),
                    _ => self.key_of(e) == self.group,
                };
                if mine {
                    // Dentro un dispositivo, ciò che è di servizio sta in fondo.
                    cells.push((words::rank(e.domain()) + if e.hidden { 1000 } else { 0 }, self.cell_of(e)));
                }
            }
        }
        cells.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| alphabetical(&a.1.title, &b.1.title)));
        self.face.cells = cells.into_iter().map(|c| c.1).collect();
        // Dentro un dispositivo, per prima la sua area: toccandola si cambia.
        if self.face.page == Page::Devices
            && let Some(d) = self.group.as_ref().and_then(|g| self.house.devices.iter().find(|d| &d.id == g))
        {
            let area = d.area.as_ref().and_then(|a| self.house.areas.iter().find(|x| &x.id == a)).map_or(self.face.words.no_area, |a| a.name.as_str());
            let cell = Cell { key: AREA.into(), title: area.into(), detail: self.face.words.area_hint.into(), sign: face::FOLDER, on: false, lost: false, taps: false };
            self.face.cells.insert(0, cell);
        }
        self.face.inside = self.group.as_ref().map(|g| self.title_of(g));
        self.face.scroll = self.face.scroll.min(self.face.most_scroll());
        self.face.status = match (self.house.ready, self.face.cells.is_empty()) {
            (false, _) => Some(self.face.words.loading),
            (_, true) => Some(self.face.words.empty),
            _ => None,
        };
        let h = &self.house;
        self.face.server = [self.pass.as_ref().map(|p| p.0.clone()).unwrap_or_default(), h.version.clone(), format!("{}", h.areas.len()), format!("{}", h.devices.len()), format!("{}", h.entities.len())];
        self.recount = None;
        self.redraw();
    }

    /// La scelta dell'area: le aree, e poi "senza area"; per un'entità con un dispositivo, "come il dispositivo" al posto di
    /// "senza area", perché per Home Assistant sono la stessa cosa. Quella di adesso è accesa.
    fn fill_areas(&mut self) {
        let Some(m) = &self.moving else { return };
        let (h, w) = (&self.house, self.face.words);
        let name_of = |id: &Option<String>| id.as_ref().and_then(|a| h.areas.iter().find(|x| &x.id == a)).map_or(w.no_area, |a| a.name.as_str());
        let cell = |key: &str, title: &str, detail: &str, sign| Cell { key: key.into(), title: title.into(), detail: detail.into(), sign, on: m.now == key, lost: false, taps: false };
        let mut cells = Vec::new();
        if let Some(d) = m.device {
            cells.push(cell(FOLLOW, w.follow, name_of(&h.devices[d].area), face::DEVICE));
        }
        for a in &h.areas {
            cells.push(cell(&a.id, &a.name, if m.now == a.id { w.here } else { "" }, face::FOLDER));
        }
        if m.device.is_none() {
            cells.push(cell("", w.no_area, if m.now.is_empty() { w.here } else { "" }, face::FOLDER));
        }
        self.face.cells = cells;
        self.face.inside = Some(format!("{} {}", w.move_to, m.name));
        self.face.status = None;
        self.face.scroll = self.face.scroll.min(self.face.most_scroll());
        self.redraw();
    }

    /// Apre la scelta dell'area per `target`.
    fn want_move(&mut self, mut target: Target) {
        let h = &self.house;
        // L'entità principale del dispositivo sta dove sta lui: si sposta lui, come nella pagina web.
        if let Target::Entity(id) = &target
            && h.area_is_device(id)
            && let Some(d) = h.find(id).and_then(|i| h.entities[i].device)
        {
            target = Target::Device(h.devices[d].id.clone());
        }
        let (name, now, device) = match &target {
            Target::Device(id) => {
                let Some(d) = h.devices.iter().find(|d| &d.id == id) else { return };
                (d.name.clone(), d.area.clone().unwrap_or_default(), None)
            }
            Target::Entity(id) => {
                let (Some(i), Some(own)) = (h.find(id), h.own_area(id)) else { return };
                let device = h.entities[i].device;
                let now = match own {
                    Some(a) => a.into(),
                    None if device.is_some() => FOLLOW.into(),
                    None => String::new(),
                };
                (h.entities[i].name.clone(), now, device)
            }
        };
        self.settle();
        let (open, scroll) = (self.face.open.take(), core::mem::take(&mut self.face.scroll));
        self.moving = Some(Moving { target, name, now, device, open, scroll });
        self.face.focus = None;
        self.fill();
    }

    /// Torna dove si era prima della scelta.
    fn end_move(&mut self) {
        let Some(m) = self.moving.take() else { return };
        (self.face.open, self.face.scroll, self.face.focus) = (m.open, m.scroll, None);
        self.fill();
        self.refresh_open();
    }

    /// L'area del riquadro `i` della scelta.
    fn choose_area(&mut self, i: usize) {
        let (Some(m), Some(key)) = (&self.moving, self.face.cells.get(i).map(|c| c.key.clone())) else { return };
        if key == m.now {
            return self.end_move();
        }
        if !self.face.live {
            return self.toast(self.face.words.again.into());
        }
        let area = (!key.is_empty() && key != FOLLOW).then_some(key);
        let target = m.target.clone();
        let n = match &target {
            Target::Device(id) => self.house.move_device(&self.line, id, area.as_deref()),
            Target::Entity(id) => self.house.move_entity(&self.line, id, area.as_deref()),
        };
        self.moves.push((n, target, area));
        self.end_move();
    }

    fn go(&mut self, page: Page) {
        self.settle();
        self.moving = None;
        (self.group, self.face.open, self.face.page, self.face.sure) = (None, None, page, false);
        self.face.scroll = 0;
        self.fill();
    }

    /// Un passo indietro: dalla scheda ai riquadri, dai riquadri ai gruppi.
    fn back(&mut self) {
        if self.moving.is_some() {
            self.end_move();
        } else if self.face.open.is_some() {
            self.settle();
            self.face.open = None;
            self.fill();
        } else if self.group.take().is_some() {
            self.face.scroll = self.above;
            self.fill();
        }
    }

    /// Apre un riquadro.
    fn open(&mut self, i: usize) {
        let Some(c) = self.face.cells.get(i) else { return };
        let key = c.key.clone();
        if self.moving.is_some() {
            return self.choose_area(i);
        }
        if key == AREA {
            if let Some(g) = self.group.clone() {
                self.want_move(Target::Device(g));
            }
            return;
        }
        if matches!(self.face.page, Page::Areas | Page::Devices | Page::Types) && self.group.is_none() {
            self.group = Some(key);
            self.above = core::mem::take(&mut self.face.scroll);
            self.fill();
        } else {
            self.face.open = Some(Open { id: key, ..Open::default() });
            self.refresh_open();
        }
    }

    /// Rifà la scheda aperta dallo stato della sua entità.
    fn refresh_open(&mut self) {
        let Some(id) = self.face.open.as_ref().map(|o| o.id.clone()) else { return };
        let Some(i) = self.house.find(&id) else { return self.back() };
        let (e, w, english) = (&self.house.entities[i], self.face.words, self.face.english);
        let mut facts = Vec::new();
        if let Some(t) = e.changed {
            facts.push((String::from(w.changed), words::ago(t, self.now, english)));
        }
        if let Some(a) = e.area {
            facts.push((String::from(if english { "Area" } else { "Area" }), self.house.areas[a].name.clone()));
        }
        if let Some(d) = e.device {
            let d = &self.house.devices[d];
            facts.push((String::from(if english { "Device" } else { "Dispositivo" }), d.name.clone()));
            let made = [d.maker.as_str(), d.model.as_str()].join(" ");
            if !made.trim().is_empty() {
                facts.push((String::from(if english { "Made by" } else { "Modello" }), made.trim().into()));
            }
        }
        facts.push((String::from(if english { "Entity" } else { "Entità" }), e.id.clone()));
        for (name, value) in rusty_house::Json(&e.attributes).members() {
            // Ciò che si vede già, o che serve solo alla pagina web.
            if matches!(name, "friendly_name" | "supported_features" | "icon" | "entity_picture" | "attribution") {
                continue;
            }
            let text = match value.0.as_bytes().first() {
                Some(b'"') => value.str().map(|s| s.into_owned()).unwrap_or_default(),
                Some(b'[') => value.items().map(|v| v.str().map_or_else(|| v.0.into(), |s| s.into_owned())).collect::<Vec<_>>().join(", "),
                _ if value.0 == "null" => continue,
                _ => value.0.into(),
            };
            facts.push((name.replace('_', " "), text.chars().take(120).collect()));
        }
        let (name, state, controls) = (e.name.clone(), words::state(e, english, self.now), control::controls(e));
        // Le si può dare un'area se è nel registro.
        let area = self.house.own_area(&id).map(|_| e.area.map_or_else(|| self.face.words.no_area.into(), |a| self.house.areas[a].name.clone()));
        let o = self.face.open.as_mut().unwrap();
        (o.name, o.state, o.controls, o.facts, o.area) = (name, state, controls, facts, area);
        for side in 0..2 {
            o.scroll[side] = o.scroll[side].min(o.most_scroll(side, english));
        }
        self.redraw();
    }

    // ---- I comandi ----

    /// Manda una chiamata, e se si sa come va a finire lo mostra subito.
    fn send(&mut self, id: &str, call: Call, then: Option<&'static str>) {
        if !self.face.live {
            return self.toast(self.face.words.again.into());
        }
        let n = call.send(&self.line, id);
        if let (Some(then), Some(i)) = (then, self.house.find(id)) {
            let old = core::mem::replace(&mut self.house.entities[i].state, then.into());
            self.hopes.retain(|h| h.entity != id);
            self.hopes.push(Hope { call: n, entity: id.into(), old, since: now() });
            self.show(i);
        }
    }

    /// L'icona del riquadro `i`: agisce subito, o apre.
    fn tap_icon(&mut self, i: usize) {
        let Some(id) = self.face.cells.get(i).filter(|c| c.taps).map(|c| c.key.clone()) else { return self.open(i) };
        if let Some((call, then)) = self.house.find(&id).and_then(|e| control::tap(&self.house.entities[e])) {
            self.send(&id, call, then);
        }
    }

    /// Un pezzo della scheda, toccato o premuto col controller.
    fn press(&mut self, what: What) {
        let Some(o) = &self.face.open else { return };
        let id = o.id.clone();
        let Some(i) = self.house.find(&id) else { return };
        match what {
            What::Switch(_) => {
                let (call, then) = control::switch(&self.house.entities[i]);
                self.send(&id, call, then);
            }
            What::Press(c, k) => {
                if let Some(Control::Buttons { items, .. }) = o.controls.get(c) {
                    let call = items[k].2.clone();
                    self.send(&id, call, None);
                }
            }
            What::Area => self.want_move(Target::Entity(id)),
            _ => {}
        }
    }

    /// Porta il regolatore `i` a `value`, o di un passo in su o in giù. Parte quando il dito si ferma.
    fn turn(&mut self, i: usize, how: Turn) {
        let Some(o) = self.face.open.as_mut() else { return };
        let Some(Control::Slider { what, value, min, max, step, .. }) = o.controls.get(i) else { return };
        let shown = o.wanted.filter(|w| w.0 == *what).map_or(*value, |w| w.1);
        // Un tocco su meno o più: abbastanza da vedersi, mai meno di ciò che il server accetta.
        let nudge = match what {
            Dial::Brightness | Dial::Volume | Dial::Saturation | Dial::Speed | Dial::Position | Dial::Tilt => step.max(5.0),
            Dial::Kelvin => 200.0,
            Dial::Hue => 10.0,
            _ => *step,
        };
        let raw = match how {
            Turn::To(part) => min + part * (max - min),
            Turn::By(d) => shown + d as f32 * nudge,
        };
        // Sui gradini del server, che partono dal minimo.
        let steps = libm::roundf((raw - min) / step.max(0.001));
        let v = (min + steps * step).clamp(*min, *max);
        let what = *what;
        if o.wanted != Some((what, v)) {
            o.wanted = Some((what, v));
            self.redraw();
        }
        self.send_at = if self.held.is_some() { None } else { Some(now() + if matches!(how, Turn::By(_)) { SETTLE } else { 0 }) };
        self.forget_at = u64::MAX;
    }

    /// Manda subito il regolatore che aspetta.
    fn settle(&mut self) {
        if self.send_at.take().is_none() {
            return;
        }
        let Some((id, Some((what, value)))) = self.face.open.as_ref().map(|o| (o.id.clone(), o.wanted)) else { return };
        if let Some(i) = self.house.find(&id) {
            let call = control::set(&self.house.entities[i], what, value);
            self.send(&id, call, None);
            self.forget_at = now() + HOPE;
        }
    }

    /// L'entità `i` è cambiata: si ridisegna solo dov'è.
    fn show(&mut self, i: usize) {
        let e = &self.house.entities[i];
        if let Some(o) = &self.face.open {
            if o.id == e.id {
                self.refresh_open();
            }
            return;
        }
        if let Some(k) = self.face.cells.iter().position(|c| c.key == e.id) {
            self.face.cells[k] = self.cell_of(e);
            let r = self.face.cell(k);
            if r.bottom() > 0 && r.y < face::H {
                self.dirty.mark(Rect::new(0, r.y.max(0), face::W, r.h.min(face::H - r.y.max(0))));
            }
        } else if self.group.is_none() && self.recount.is_none() {
            self.recount = Some(now() + RECOUNT);
        }
    }

    // ---- Il dito ----

    fn gesture(&mut self, g: Gesture, t: u64) -> bool {
        if self.face.form.is_some() {
            return self.form_gesture(g, t);
        }
        match g {
            Gesture::Down { x, y } => {
                (self.down, self.dragged, self.face.focus) = (Some((x, y)), false, None);
                self.from = match &self.face.open {
                    Some(o) => o.scroll[(x >= face::FACTS.x) as usize],
                    None => self.face.scroll,
                };
                if let Some((i, part)) = self.dial_at(x, y) {
                    self.held = Some(i);
                    self.turn(i, Turn::To(part));
                }
            }
            Gesture::Move { x, y } => {
                let Some((x0, y0)) = self.down else { return true };
                if let Some(i) = self.held {
                    let part = self.part_of(i, x);
                    self.turn(i, Turn::To(part));
                    return true;
                }
                if x0 < face::GRID.x || y0 < face::GRID.y || !(self.dragged || (y - y0).abs() > 14) {
                    return true;
                }
                self.dragged = true;
                let to = self.from + y0 - y;
                let english = self.face.english;
                let most = self.face.most_scroll();
                let at = match self.face.open.as_mut() {
                    Some(o) => {
                        let side = (x0 >= face::FACTS.x) as usize;
                        let most = o.most_scroll(side, english);
                        (&mut o.scroll[side], most)
                    }
                    None => (&mut self.face.scroll, most),
                };
                let to = to.clamp(0, at.1);
                if core::mem::replace(at.0, to) != to {
                    self.redraw();
                }
            }
            Gesture::Up => {
                let Some((x, y)) = self.down.take() else { return true };
                if self.held.take().is_some() {
                    self.send_at = Some(t);
                    self.settle();
                } else if !self.dragged {
                    return self.tap(x, y);
                }
            }
        }
        true
    }

    fn form_gesture(&mut self, g: Gesture, t: u64) -> bool {
        let Some(f) = self.face.form.as_mut() else { return true };
        if let Gesture::Down { x, y } = g {
            self.down = Some((x, y));
        }
        let Some((x, y)) = self.down else { return true };
        if g == Gesture::Up {
            self.down = None;
        }
        if f.keyboard.rect().contains(x, y) {
            let e = f.keyboard.touch(g, t, &mut self.dirty);
            if let Some(e) = e {
                self.type_key(e);
            }
            return true;
        }
        if g != Gesture::Up {
            return true;
        }
        if face::LEAVE.contains(x, y) {
            return false;
        }
        if face::CONNECT.contains(x, y) {
            self.submit();
        } else if !f.code && face::EYE.contains(x, y) {
            f.show = !f.show;
        } else if let Some(i) = (0..f.fields()).find(|&i| face::field(i).contains(x, y)) {
            f.which = i;
        }
        self.redraw();
        true
    }

    /// Il binario di un regolatore sotto il dito, e a che punto.
    fn dial_at(&self, x: i32, y: i32) -> Option<(usize, f32)> {
        if !face::CONTROLS.contains(x, y) {
            return None;
        }
        let (parts, _) = self.face.open.as_ref()?.lay(self.face.english);
        parts.into_iter().find_map(|(r, w)| match w {
            What::Dial(i) if face::track(r).contains(x, y) => Some((i, self.part_of(i, x))),
            _ => None,
        })
    }

    fn part_of(&self, i: usize, x: i32) -> f32 {
        let Some(o) = &self.face.open else { return 0.0 };
        let Some((r, _)) = o.lay(self.face.english).0.into_iter().find(|p| p.1 == What::Dial(i)) else { return 0.0 };
        let t = face::track(r);
        ((x - t.x - 12) as f32 / (t.w - 24) as f32).clamp(0.0, 1.0)
    }

    fn tap(&mut self, x: i32, y: i32) -> bool {
        if face::EXIT.contains(x, y) {
            return false;
        }
        if let Some(i) = (0..PAGES).find(|&i| face::rail_item(i).contains(x, y)) {
            self.go(Page::ALL[i]);
        } else if self.face.deep() && face::BACK.contains(x, y) {
            self.back();
        } else if let Some(o) = &self.face.open {
            if face::CONTROLS.contains(x, y)
                && let Some((r, what)) = o.lay(self.face.english).0.into_iter().find(|p| p.0.contains(x, y))
            {
                match what {
                    What::Dial(i) if face::minus(r).contains(x, y) => self.turn(i, Turn::By(-1)),
                    What::Dial(i) if face::plus(r).contains(x, y) => self.turn(i, Turn::By(1)),
                    What::Area if !face::area_button(r, o.area.as_deref().unwrap_or_default()).contains(x, y) => {}
                    _ => self.press(what),
                }
            }
        } else if self.face.page == Page::Server {
            if face::FORGET.contains(x, y) {
                self.want_forget();
            }
        } else if let Some(i) = self.face.cell_at(x, y) {
            if Face::knob(self.face.cell(i)).inset(-12).contains(x, y) { self.tap_icon(i) } else { self.open(i) }
        }
        true
    }

    /// Il primo tocco chiede, il secondo scollega.
    fn want_forget(&mut self) {
        if self.face.sure {
            self.forget();
        } else {
            self.face.sure = true;
            self.redraw();
        }
    }

    // ---- Il controller ----

    /// Un passo del controller. `false`: uscire.
    fn step(&mut self, s: Step) -> bool {
        use rusty_hal::button as b;
        if self.face.form.is_some() {
            // Per scrivere serve lo schermo: qui si esce soltanto.
            return s != Step::Press(b::B);
        }
        let rail = Focus::Rail(self.face.page as usize);
        let parts = self.face.open.as_ref().map(|o| o.lay(self.face.english).0).unwrap_or_default();
        // Ciò che si può scegliere nella scheda, in ordine.
        let stops: Vec<usize> = parts.iter().enumerate().filter(|p| matches!(p.1.1, What::Switch(_) | What::Dial(_) | What::Press(..) | What::Area)).map(|p| p.0).collect();
        let first = match stops.first() {
            Some(&n) => Focus::Part(n),
            None if self.face.open.is_some() => rail,
            None => Focus::Cell(0),
        };
        let focus = match (self.face.focus.unwrap_or(rail), self.face.open.is_some()) {
            (Focus::Cell(_), true) | (Focus::Part(_), false) => first,
            (f, _) => f,
        };
        let mut next = focus;
        match (s, focus) {
            (Step::Press(b::B), _) => {
                if self.face.deep() {
                    self.back();
                    next = Focus::Cell(0);
                } else if matches!(focus, Focus::Rail(_)) {
                    return false;
                } else {
                    next = rail;
                }
            }
            (Step::Press(b::A), Focus::Rail(PAGES)) => return false,
            (Step::Press(b::A), Focus::Rail(i)) => {
                self.go(Page::ALL[i]);
                next = Focus::Cell(0);
            }
            (Step::Press(b::A), Focus::Cell(_)) if self.face.page == Page::Server => self.want_forget(),
            // Come il dito: A apre, X agisce subito.
            (Step::Press(b::A), Focus::Cell(i)) => self.open(i),
            (Step::Press(b::X), Focus::Cell(i)) => self.tap_icon(i),
            (Step::Press(b::A), Focus::Part(n)) => {
                if let Some(p) = parts.get(n) {
                    self.press(p.1);
                }
            }
            (Step::Left(d), Focus::Rail(i)) => next = Focus::Rail((i as i32 + d as i32).clamp(0, PAGES as i32) as usize),
            (Step::Across(1), Focus::Rail(_)) => next = first,
            (Step::Across(-1), Focus::Cell(i)) if i % COLUMNS == 0 => next = rail,
            (Step::Across(d), Focus::Cell(i)) => next = Focus::Cell((i as i32 + d as i32).clamp(0, self.face.cells.len().max(1) as i32 - 1) as usize),
            (Step::Left(d), Focus::Cell(i)) => {
                let j = i as i32 + d as i32 * COLUMNS as i32;
                if j >= 0 && (j as usize) < self.face.cells.len() {
                    next = Focus::Cell(j as usize);
                }
            }
            (Step::Across(d), Focus::Part(n)) if matches!(parts.get(n), Some((_, What::Dial(_)))) => {
                if let What::Dial(i) = parts[n].1 {
                    self.turn(i, Turn::By(d as i32));
                }
            }
            (Step::Left(d) | Step::Across(d), Focus::Part(n)) => {
                let at = stops.iter().position(|&s| s == n).unwrap_or(0) as i32 + d as i32;
                next = if at < 0 && matches!(s, Step::Across(_)) { rail } else { stops.get(at.max(0) as usize).map_or(focus, |&n| Focus::Part(n)) };
            }
            (Step::Right(d), _) => {
                let english = self.face.english;
                if let Some(o) = self.face.open.as_mut() {
                    o.scroll[1] = (o.scroll[1] + d as i32 * 108).clamp(0, o.most_scroll(1, english));
                } else {
                    self.face.scroll = (self.face.scroll + d as i32 * face::CELL.1).clamp(0, self.face.most_scroll());
                }
            }
            _ => {}
        }
        match next {
            Focus::Cell(i) if self.face.page != Page::Server => self.face.show_cell(i),
            Focus::Part(n) => {
                // Il pezzo scelto resta in vista.
                let english = self.face.english;
                if let (Some(&(r, _)), Some(o)) = (parts.get(n), self.face.open.as_mut()) {
                    let over = (r.bottom() + 12 - face::H).max(0) - (face::CONTROLS.y + 12 - r.y).max(0);
                    o.scroll[0] = (o.scroll[0] + over).clamp(0, o.most_scroll(0, english));
                }
            }
            _ => {}
        }
        self.face.focus = Some(next);
        self.redraw();
        true
    }

    // ---- I lavori ----

    /// Porta avanti i lavori; torna entro quando ripassare. La rete sveglia l'app da sola.
    fn work(&mut self, t: u64) -> u64 {
        let mut next = t + 500_000;
        if let Some(c) = rusty_sdk::clock() {
            self.now = c / 1_000_000;
        }
        poll(&mut self.leaving);
        if let Some(r) = poll(&mut self.entering) {
            self.entered(r);
        }
        if let Some(r) = poll(&mut self.renewing) {
            match r {
                Ok(access) => self.connect(access),
                Err(Trouble::Denied) => {
                    log!("casa: il server non riconosce più il tablet");
                    let _ = rusty_sdk::keep(&[]);
                    self.show_form(Some(self.face.words.denied));
                }
                Err(e) => self.later(t, e),
            }
        }
        if let Some(e) = poll(&mut self.talking) {
            self.face.live = false;
            self.later(t, e);
            self.redraw();
        }
        while let Some(m) = self.line.take() {
            self.hear(&m, t);
        }
        // Senza collegamento se ne fa un altro, col token breve nuovo.
        if let Some((base, refresh)) = &self.pass
            && self.talking.is_none()
            && self.renewing.is_none()
            && t >= self.retry
        {
            self.renewing = Some(Box::pin(renew(base.clone(), refresh.clone())));
        }
        if self.send_at.is_some_and(|at| t >= at) {
            self.settle();
        }
        if t >= self.forget_at {
            self.forget_at = u64::MAX;
            if let Some(o) = self.face.open.as_mut() {
                o.wanted = None;
            }
            self.redraw();
        }
        // Stati mostrati in anticipo e mai confermati.
        while let Some(k) = self.hopes.iter().position(|h| t >= h.since + HOPE) {
            self.give_up(k);
        }
        if self.face.toast.is_some() && t >= self.toast_until {
            self.face.toast = None;
            self.redraw();
        }
        if self.recount.is_some_and(|at| t >= at) {
            self.fill();
        }
        if let Some(f) = self.face.form.as_mut() {
            if let Some(e) = f.keyboard.tick(t) {
                self.type_key(e);
            }
            let f = self.face.form.as_mut().unwrap();
            let ready = f.which < f.fields() && !f.text[f.which].trim().is_empty();
            f.keyboard.set_ready(ready, &mut self.dirty);
            if let Some(at) = f.keyboard.repeats_at() {
                next = next.min(at);
            }
        }
        for at in [self.send_at, self.recount].into_iter().flatten() {
            next = next.min(at);
        }
        if self.entering.is_some() || self.renewing.is_some() || !self.face.live {
            next = next.min(t + 50_000);
        }
        next
    }

    fn later(&mut self, t: u64, why: Trouble) {
        self.pause = (self.pause * 2).clamp(2_000_000, 30_000_000);
        self.retry = t + self.pause;
        log!("casa: collegamento finito, {why:?}; si riprova fra {} s", self.pause / 1_000_000);
    }

    /// Un messaggio del server.
    fn hear(&mut self, m: &str, t: u64) {
        let was = self.house.ready;
        let news = self.house.message(m);
        if !self.asked {
            // Il primo è `auth_ok`: si è dentro.
            self.asked = true;
            self.pause = 0;
            self.face.live = true;
            self.house.ask(&self.line);
            log!("casa: collegata in {} ms", (t - self.began) / 1000);
            return self.fill();
        }
        match news {
            News::Nothing => {}
            News::Everything => {
                let read = now();
                if self.house.ready && !was {
                    log!("casa: {} entità, {} aree, {} dispositivi, {} KB di stati, {} ms dal collegamento", self.house.entities.len(), self.house.areas.len(), self.house.devices.len(), m.len() / 1024, (now() - self.began) / 1000);
                }
                self.fill();
                self.refresh_open();
                if self.house.ready && !was {
                    log!("casa: disposti in {} ms", (now() - read) / 1000);
                    #[cfg(target_os = "none")]
                    log!("casa: memoria {:?}", rusty_sdk::memory());
                }
            }
            News::One(i) => {
                let id = &self.house.entities[i].id;
                if let Some(k) = self.hopes.iter().position(|h| &h.entity == id) {
                    log!("casa: confermato in {} ms", (now() - self.hopes.remove(k).since) / 1000);
                }
                // Il server ha risposto: vale ciò che dice lui, a meno che si stia ancora regolando.
                if self.held.is_none()
                    && self.send_at.is_none()
                    && let Some(o) = self.face.open.as_mut().filter(|o| &o.id == id)
                {
                    o.wanted = None;
                    self.forget_at = u64::MAX;
                }
                self.show(i);
            }
            News::Answer(id, Ok(())) => {
                if let Some(k) = self.moves.iter().position(|m| m.0 == id) {
                    let (_, target, area) = self.moves.remove(k);
                    match target {
                        Target::Device(d) => self.house.device_moved(&d, area),
                        Target::Entity(e) => self.house.entity_moved(&e, area),
                    }
                    log!("casa: spostato");
                    self.fill();
                    self.refresh_open();
                }
            }
            News::Answer(id, Err(why)) => {
                // Cambiare la casa è degli amministratori: lo si dice in chiaro.
                if let Some(k) = self.moves.iter().position(|m| m.0 == id) {
                    let (_, target, _) = self.moves.remove(k);
                    // Ciò che risponde il server: il motivo, senza nomi della casa.
                    log!("casa: spostamento {} rifiutato: {why}", if matches!(target, Target::Device(_)) { "di un dispositivo" } else { "di un'entità" });
                    if why.contains("nauthorized") {
                        return self.toast(self.face.words.admin.into());
                    }
                }
                if let Some(k) = self.hopes.iter().position(|h| h.call == id) {
                    self.give_up(k);
                }
                self.toast(if why.is_empty() { self.face.words.refused.into() } else { format!("{}: {why}", self.face.words.refused) });
            }
        }
    }

    /// Rimette lo stato di prima.
    fn give_up(&mut self, k: usize) {
        let h = self.hopes.remove(k);
        if let Some(i) = self.house.find(&h.entity) {
            self.house.entities[i].state = h.old;
            self.show(i);
        }
    }
}

#[derive(Clone, Copy)]
enum Turn {
    /// A un punto del binario, da 0 a 1.
    To(f32),
    /// Di un passo.
    By(i32),
}

struct View<'a>(&'a Face);

impl rusty_sdk::Picture for View<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        self.0.paint(&mut Painter::new(rows, width, y as i32, &DARK));
    }
}

pub fn main(mut app: App) {
    let mut home = Home::new(app.language);
    let (mut pointer, mut buffers) = (Pointer::new(), Buffers::<{ rusty_sdk::abi::FRAMES }>::new());
    let (touch, pad) = input();
    pointer.ignore(&touch);
    home.steer.ignore(&pad);
    loop {
        let t = now();
        let (touch, pad) = input();
        // Sulla tastiera un secondo dito chiude il tasto del primo: si scrive svelti.
        for g in pointer.update(&touch, home.face.form.is_some()).into_iter().flatten() {
            if !home.gesture(g, t) {
                return;
            }
        }
        let mut steps = Vec::new();
        home.steer.update(&pad, t, |s| steps.push(s));
        for s in steps {
            if !home.step(s) {
                return;
            }
        }
        let next = home.work(t);
        let bands = buffers.plan(home.dirty.take(), app.screen.back_index());
        if !bands.is_empty() {
            app.screen.draw(&View(&home.face), bands.iter());
            app.screen.show();
        } else {
            wait_until(if home.steer.holding() { t + 16_000 } else { next });
        }
    }
}

#[cfg(test)]
mod tests;

//! Il foglio: si legge, si tocca, si scrive.

use crate::{
    lay::{Lay, USUAL, ZOOMS},
    panel::{self, Now, Panel},
    words::Word,
};
use alloc::{format, string::String, vec::Vec};
use rusty_desk::{
    Desk,
    album::Album,
    shell::{Act, BACK, Pane, Paper, Saved},
    slide::{Felt, Slide},
};
use rusty_hal::TouchState;
use rusty_ui::{
    Icon, Painter, R12, R16, Rect,
    input::Gesture,
    keyboard::{KeyEvent, Keyboard},
    strings::Text,
    theme::Color,
    widgets::{Button, Style, TextField},
};
use rusty_word::{Change, Doc, Para, Reach, Spot, Trouble, look::Face};

/// La colonna del testo: i fianchi sono dei pulsanti, che non si muovono mai.
const COLUMN: Rect = Rect::new(100, 0, 824, 600);
/// Spazio sopra alla prima riga e sotto all'ultima.
const PAD: i32 = 20;
const FIELD: Rect = Rect::new(100, 12, 824, 60);
/// Un paragrafo più lungo non è testo: impaginarlo vorrebbe troppa memoria.
const LONGEST: usize = 150_000;

const fn slot(x: i32, i: i32) -> Rect {
    Rect::new(x, 12 + 76 * i, 72, 72)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Back,
    Look,
    Keys,
    Search,
    Save,
    Undo,
    Redo,
}

const TOOLS: [(Tool, Icon, Rect); 6] = [
    (Tool::Back, Icon::Back, BACK),
    (Tool::Keys, Icon::Keyboard, slot(12, 2)),
    (Tool::Search, Icon::Search, slot(12, 3)),
    (Tool::Save, Icon::Save, slot(940, 0)),
    (Tool::Undo, Icon::Undo, slot(940, 1)),
    (Tool::Redo, Icon::Redo, slot(940, 2)),
];
/// Quello con le lettere disegnate.
const LOOK: Rect = slot(12, 1);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Bottom {
    Nothing,
    Keys,
    Panel,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Do {
    Copy,
    Cut,
    Paste,
    All,
}

const DOS: [(Do, Icon, Word); 4] = [(Do::Copy, Icon::Copy, Word::Copy), (Do::Cut, Icon::Cut, Word::Cut), (Do::Paste, Icon::Paste, Word::Paste), (Do::All, Icon::Fit, Word::All)];

/// Un dito che sposta un capo del pezzo scelto, o il cursore.
struct Drag {
    /// Quello che sta fermo. `None`: si sposta il cursore.
    still: Option<Spot>,
    /// Da dove si tocca a dove si guarda.
    off: (i32, i32),
    at: (i32, i32),
}

pub struct Page {
    doc: Doc,
    lay: Lay,
    slide: Slide,
    album: Album,
    /// Il pezzo scelto. Se i due capi sono lo stesso posto, è il cursore.
    chosen: Reach,
    /// Le lettere che si scriveranno qui, se non sono come quelle prima.
    dress: Option<u16>,
    clip: Vec<Para>,
    strip: bool,
    dos: Vec<(Do, Button)>,
    bottom: Bottom,
    keyboard: Keyboard,
    panel: Panel,
    find: Option<TextField>,
    tools: [Button; 6],
    look: Button,
    drag: Option<Drag>,
    pinch: Option<(f32, usize)>,
    /// C'è da impaginare, e se il cursore deve finire dove si vede.
    stale: bool,
    follow: bool,
    /// Parole e lettere, contate a questo punto delle modifiche.
    count: (u32, (usize, usize)),
    scrolled_at: u64,
}

impl Page {
    fn with(d: &mut Desk, doc: Doc) -> Self {
        let mut lay = Lay::new(COLUMN.w);
        lay.zoom = USUAL;
        lay.reset(&doc);
        d.redraw();
        Self {
            doc,
            lay,
            slide: Slide::default(),
            album: Album::default(),
            chosen: Reach::default(),
            dress: None,
            clip: Vec::new(),
            strip: false,
            dos: Vec::new(),
            bottom: Bottom::Nothing,
            keyboard: Keyboard::new(600 - Keyboard::HEIGHT),
            panel: Panel::new(d),
            find: None,
            tools: TOOLS.map(|t| Button::new(t.2)),
            look: Button::new(LOOK),
            drag: None,
            pinch: None,
            stale: true,
            follow: false,
            count: (u32::MAX, (0, 0)),
            scrolled_at: 0,
        }
    }

    /// Dove si vede il testo.
    fn view(&self) -> Rect {
        let top = if self.find.is_some() { FIELD.bottom() + 8 } else { 0 };
        let bottom = if self.bottom == Bottom::Nothing { 600 } else { panel::TOP };
        Rect::new(COLUMN.x, top, COLUMN.w, bottom - top)
    }

    fn y(&self) -> i32 {
        self.slide.y - PAD
    }

    fn mark(&mut self, d: &mut Desk) {
        d.dirty.mark(Rect::new(0, 0, 1024, self.view().bottom()));
        self.stale = true;
    }

    /// Tutto a posto perché si possa disegnare.
    fn settle(&mut self, d: &mut Desk) {
        if !core::mem::take(&mut self.stale) {
            return;
        }
        let follow = core::mem::take(&mut self.follow);
        let h = self.view().h;
        for (at, old, new) in self.doc.news().into_iter().map(|s| (s.at, s.old, s.new)) {
            self.lay.splice(&self.doc, at, old, new);
        }
        if follow && self.lay.caret(&self.doc, self.chosen.1).is_none() {
            let block = self.lay.block_of(self.chosen.1.para);
            self.slide.y = (self.lay.top(block) + PAD - h / 3).max(0);
        }
        // Impaginando cambiano le altezze, e quindi ciò che si vede: di solito basta un giro.
        for _ in 0..6 {
            let shift = self.lay.show(&self.doc, &mut d.t, self.y(), h);
            self.slide.shift(shift);
            let before = self.slide.y;
            self.slide.limit(0, self.lay.total + 2 * PAD + 40 - h);
            if follow && let Some(c) = self.lay.caret(&self.doc, self.chosen.1) {
                let y = self.slide.y.min(c.y + PAD - 12).max(c.bottom() + PAD + 28 - h);
                self.slide.go(0, y);
            }
            if self.slide.y == before && shift == 0 {
                break;
            }
        }
        let seen: Vec<_> = self.lay.pictures(self.y(), h).collect();
        for (n, size) in seen {
            // Oltre non è un'immagine da mettere in un documento.
            self.album.want(n as u32, size, || self.doc.picture(n, 5 << 20));
        }
        if self.bottom == Bottom::Panel {
            self.tell(d);
        }
    }

    /// Le lettere a cui si riferisce il pannello, e il loro numero.
    fn face(&self) -> (Face, u16) {
        let (a, z) = self.chosen;
        let p = &self.doc.paras[a.para];
        let kind = self.dress.unwrap_or_else(|| p.run_at(if a == z { a.at } else { a.at + 1 }).kind);
        (self.doc.face(self.doc.base(p), kind), kind)
    }

    fn tell(&mut self, d: &mut Desk) {
        if self.count.0 != self.doc.edits() {
            self.count = (self.doc.edits(), self.doc.count());
        }
        let p = &self.doc.paras[self.chosen.0.para];
        let now = Now { face: self.face().0, form: self.doc.form(p), kind: self.doc.kind(p), ordered: self.doc.ordered(p) };
        self.panel.tell(d, now, self.count.1);
    }

    fn choose(&mut self, d: &mut Desk, to: Reach) {
        self.chosen = to;
        self.dress = None;
        self.mark(d);
    }

    fn set_bottom(&mut self, d: &mut Desk, to: Bottom) {
        if self.bottom != to {
            self.keyboard.reset(&mut d.dirty);
            self.keyboard.set_ready(true, &mut d.dirty);
            self.panel.cancel(&mut d.dirty);
            self.bottom = to;
            // Ciò che si stava scrivendo resta in vista.
            self.follow = to != Bottom::Nothing;
            self.stale = true;
            d.redraw();
        }
    }

    fn set_strip(&mut self, d: &mut Desk, on: bool) {
        self.strip = on;
        let some = self.chosen.0 != self.chosen.1;
        let fits = |w: &Do| match w {
            Do::Copy | Do::Cut => some,
            Do::Paste => !self.clip.is_empty(),
            Do::All => true,
        };
        let list: Vec<Do> = DOS.iter().map(|x| x.0).filter(|w| on && fits(w)).collect();
        let x = COLUMN.x + (COLUMN.w - 170 * list.len() as i32 + 10) / 2;
        let y = self.strip_top();
        self.dos = list.iter().enumerate().map(|(i, w)| (*w, Button::new(Rect::new(x + 170 * i as i32, y, 160, 60)))).collect();
        self.mark(d);
    }

    /// I pulsanti stanno in fondo al testo, o in cima se in fondo c'è il pezzo scelto.
    fn strip_top(&self) -> i32 {
        let view = self.view();
        let low = |s: Spot| self.lay.caret(&self.doc, s).is_some_and(|c| (view.bottom() - 150..view.bottom()).contains(&(c.y - self.y() + view.y)));
        if low(self.chosen.1) || low(self.chosen.0) { view.y + 8 } else { view.bottom() - 76 }
    }

    fn act(&mut self, d: &mut Desk, what: Do) {
        let (a, z) = self.chosen;
        match what {
            Do::Copy => {
                self.clip = self.doc.copy((a, z));
                self.choose(d, (z, z));
            }
            Do::Cut => {
                self.clip = self.doc.copy((a, z));
                let at = self.doc.erase((a, z));
                self.moved(d, at);
            }
            Do::Paste => {
                let at = self.doc.erase((a, z));
                let at = self.doc.paste(at, &self.clip);
                self.moved(d, at);
            }
            Do::All => {
                let last = self.doc.paras.len() - 1;
                self.choose(d, (Spot::default(), Spot::new(last, self.doc.paras[last].text.len())));
                return self.set_strip(d, true);
            }
        }
        self.set_strip(d, false);
    }

    /// Il documento è cambiato, e il cursore adesso è qui.
    fn moved(&mut self, d: &mut Desk, at: Spot) {
        self.choose(d, (at, at));
        self.follow = true;
    }

    fn key(&mut self, d: &mut Desk, e: KeyEvent) {
        if let Some(f) = &mut self.find {
            match e {
                KeyEvent::Char(c) => f.push(c, &mut d.dirty),
                KeyEvent::Backspace => f.pop(&mut d.dirty),
                KeyEvent::Enter => {}
            }
            // Chi continua a scrivere la parola resta dov'è, se lì c'è ancora.
            let from = if e == KeyEvent::Enter { self.chosen.1 } else { self.chosen.0 };
            if let Some(found) = self.doc.find(f.text(), from) {
                self.choose(d, found);
                self.follow = true;
            }
            return;
        }
        let (a, z) = self.chosen;
        if self.strip {
            self.set_strip(d, false);
        }
        if a != z {
            let at = self.doc.erase((a, z));
            self.moved(d, at);
            if e == KeyEvent::Backspace {
                return;
            }
        }
        let at = self.chosen.0;
        let to = match e {
            KeyEvent::Char(c) => {
                let dress = self.dress.take();
                self.doc.write(at, c.encode_utf8(&mut [0; 4]), dress)
            }
            KeyEvent::Backspace => self.doc.backspace(at),
            KeyEvent::Enter => self.doc.enter(at),
        };
        self.moved(d, to);
    }

    fn change(&mut self, d: &mut Desk, what: Change) {
        let (a, z) = self.chosen;
        if what.letters() && a == z {
            // Dentro a una parola si cambia la parola; altrove, ciò che si scriverà.
            let w = self.doc.word(a);
            if w.start < a.at && a.at < w.end {
                self.doc.change((Spot::new(a.para, w.start), Spot::new(a.para, w.end)), what);
            } else {
                let (_, kind) = self.face();
                let base = self.doc.base(&self.doc.paras[a.para]);
                self.dress = Some(self.doc.dress(base, kind, what));
            }
        } else {
            self.doc.change((a, z), what);
        }
        self.follow = true;
        self.mark(d);
    }

    fn back_to(&mut self, d: &mut Desk, to: Option<Reach>) {
        if let Some((a, z)) = to {
            let inside = |s: Spot| {
                let para = s.para.min(self.doc.paras.len() - 1);
                let text = &self.doc.paras[para].text;
                Spot::new(para, if text.is_char_boundary(s.at) { s.at } else { text.len() })
            };
            let to = (inside(a), inside(z));
            self.choose(d, to);
            self.follow = true;
            self.set_strip(d, false);
        }
    }

    fn set_zoom(&mut self, d: &mut Desk, zoom: usize, (x, y): (i32, i32)) {
        let view = self.view();
        let s = self.lay.hit(&self.doc, x - view.x, y - view.y + self.y());
        self.lay.zoom = zoom;
        // Tutto va rifatto, modifiche comprese.
        self.doc.news();
        self.lay.reset(&self.doc);
        self.slide.y = (self.lay.top(self.lay.block_of(s.para)) + PAD - (y - view.y)).max(0);
        self.mark(d);
        self.settle(d);
        if let Some(c) = self.lay.caret(&self.doc, s) {
            self.slide.go(0, c.y + PAD - (y - view.y) + c.h / 2);
        }
        self.mark(d);
    }

    /// I pomelli: dove sono, sullo schermo, e quale capo tengono.
    fn knobs(&self) -> impl Iterator<Item = (Rect, bool)> {
        let (a, z) = self.chosen;
        let view = self.view();
        let shown = self.find.is_none() && (a != z || self.bottom != Bottom::Nothing);
        let one = move |s: Spot, last: bool| {
            let c = self.lay.caret(&self.doc, s).filter(|_| shown)?;
            let (x, y) = (view.x + c.x, c.bottom() - self.y() + view.y);
            let left = if a == z { x - 12 } else if last { x - 2 } else { x - 22 };
            (y > view.y && y < view.bottom()).then_some((Rect::new(left, y, 24, 24), last))
        };
        [one(z, true), one(a, false).filter(|_| a != z)].into_iter().flatten()
    }

    /// Un dito che trascina un pomello.
    fn pull(&mut self, d: &mut Desk) {
        let Some(g) = &self.drag else { return };
        let view = self.view();
        let (x, y) = (g.at.0 + g.off.0, (g.at.1 + g.off.1).clamp(view.y, view.bottom() - 1));
        let to = self.lay.hit(&self.doc, x - view.x, y - view.y + self.y());
        let new = match g.still {
            None => (to, to),
            // Un pezzo scelto non si svuota: si resta a una lettera.
            Some(s) if s == to => return,
            Some(s) => (s.min(to), s.max(to)),
        };
        if new != self.chosen {
            self.choose(d, new);
        }
    }

    fn tool(&mut self, d: &mut Desk, t: Tool) -> Act {
        match t {
            Tool::Back => return Act::Back,
            Tool::Save => return Act::Save,
            Tool::Look => {
                self.find = None;
                self.set_bottom(d, if self.bottom == Bottom::Panel { Bottom::Keys } else { Bottom::Panel });
            }
            Tool::Keys => {
                let to = if self.bottom == Bottom::Keys { Bottom::Nothing } else { Bottom::Keys };
                self.find = None;
                self.set_bottom(d, to);
                self.mark(d);
            }
            Tool::Search => {
                if self.find.take().is_none() {
                    let mut f = TextField::new(FIELD);
                    f.reveal();
                    self.find = Some(f);
                    self.set_strip(d, false);
                    self.set_bottom(d, Bottom::Keys);
                } else {
                    self.set_bottom(d, Bottom::Nothing);
                }
                d.redraw();
                self.mark(d);
            }
            Tool::Undo => {
                let to = self.doc.undo();
                self.back_to(d, to);
            }
            Tool::Redo => {
                let to = self.doc.redo();
                self.back_to(d, to);
            }
        }
        Act::Nothing
    }

    /// I pulsanti che adesso ci sono: con la tastiera il posto è meno.
    fn there(&self, t: Tool) -> bool {
        t != Tool::Search || self.bottom == Bottom::Nothing || self.find.is_some()
    }
}

impl Paper for Page {
    type Pane = Self;
    const TITLE: &'static str = "Rusty-W0rd";
    const NEW: (&'static str, &'static str) = ("Nuovo", "New");
    const ENDING: &'static str = ".docx";
    const MOST: usize = 6 << 20;

    fn blank(d: &mut Desk) -> Self {
        let mut p = Self::with(d, Doc::new());
        p.set_bottom(d, Bottom::Keys);
        p
    }

    fn open(d: &mut Desk, bytes: Vec<u8>) -> Result<Self, &'static str> {
        let old = bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]);
        let doc = Doc::open(bytes).map_err(|e| match e {
            _ if old => Word::Old,
            Trouble::Locked => Word::Locked,
            Trouble::Big => Word::Big,
            Trouble::Not | Trouble::Old | Trouble::Unknown => Word::NotOne,
            Trouble::Broken => Word::Broken,
        });
        let doc = doc.and_then(|x| if x.paras.iter().any(|p| p.text.len() > LONGEST) { Err(Word::Big) } else { Ok(x) });
        doc.map(|x| Self::with(d, x)).map_err(|w| w.get(d.lang))
    }

    fn save(&mut self) -> Vec<u8> {
        self.doc.save()
    }

    fn edits(&self) -> u32 {
        self.doc.edits()
    }

    fn copy(&self) -> bool {
        self.doc.template()
    }

    fn name(&self, d: &Desk) -> String {
        let n = self.doc.first_words();
        if n.is_empty() { Word::Untitled.get(d.lang).into() } else { n }
    }

    fn place(&self) -> String {
        let s = self.lay.hit(&self.doc, 0, self.y().max(0));
        let block = self.lay.block_of(s.para);
        format!("{}:{}:{}", s.para, self.y() - self.lay.top(block), self.lay.zoom)
    }

    fn go(&mut self, d: &mut Desk, place: &str) {
        let mut parts = place.split(':').map(|n| n.parse::<i32>());
        let (Some(Ok(para)), Some(Ok(off)), Some(Ok(zoom))) = (parts.next(), parts.next(), parts.next()) else { return };
        let zoom = (zoom.max(0) as usize).min(ZOOMS.len() - 1);
        if zoom != self.lay.zoom {
            self.lay.zoom = zoom;
            self.lay.reset(&self.doc);
        }
        // Se il documento è cambiato altrove il segno può cadere fuori: si va dove si può.
        let block = self.lay.block_of(para.max(0) as usize);
        self.slide.y = (self.lay.top(block) + off.clamp(-PAD, 4000) + PAD).max(0);
        self.mark(d);
    }

    fn touch(&mut self, d: &mut Desk, g: Gesture, t: u64) -> Act {
        // Un pomello preso non lascia niente agli altri.
        if let Some(drag) = &mut self.drag {
            match g {
                Gesture::Move { x, y } => drag.at = (x, y),
                _ => {
                    self.drag = None;
                    let some = self.chosen.0 != self.chosen.1;
                    self.set_strip(d, some);
                    return Act::Nothing;
                }
            }
            self.pull(d);
            return Act::Nothing;
        }
        let mut hit = None;
        for (i, b) in self.tools.iter_mut().enumerate() {
            if b.touch(g, &mut d.dirty) {
                hit = Some(TOOLS[i].0);
            }
        }
        if !self.doc.plain() && self.look.touch(g, &mut d.dirty) {
            hit = Some(Tool::Look);
        }
        if let Some(t) = hit.filter(|t| self.there(*t)) {
            return self.tool(d, t);
        }
        match self.bottom {
            Bottom::Keys => {
                if let Some(e) = self.keyboard.touch(g, t, &mut d.dirty) {
                    self.key(d, e);
                }
            }
            Bottom::Panel => {
                if let Some(c) = self.panel.touch(g, &mut d.dirty) {
                    self.change(d, c);
                }
            }
            Bottom::Nothing => {}
        }
        let mut done = None;
        let mut over = false;
        for (w, b) in &mut self.dos {
            over |= matches!(g, Gesture::Down { x, y } if b.rect.contains(x, y));
            if b.touch(g, &mut d.dirty) {
                done = Some(*w);
            }
        }
        if let Some(w) = done {
            self.act(d, w);
            return Act::Nothing;
        }
        if over {
            return Act::Nothing;
        }
        if let Gesture::Down { x, y } = g {
            let near = |r: &Rect| (r.x + r.w / 2 - x).pow(2) + (r.y + r.h / 2 - y).pow(2);
            let knob = self.knobs().filter(|(r, _)| near(r) < 32 * 32).min_by_key(|(r, _)| near(r));
            if let Some((_, last)) = knob {
                let (a, z) = self.chosen;
                let (moving, still) = if last { (z, a) } else { (a, z) };
                if let Some(c) = self.lay.caret(&self.doc, moving) {
                    let view = self.view();
                    let eye = (view.x + c.x, c.y + c.h / 2 - self.y() + view.y);
                    self.drag = Some(Drag { still: (a != z).then_some(still), off: (eye.0 - x, eye.1 - y), at: (x, y) });
                    self.set_strip(d, false);
                    return Act::Nothing;
                }
            }
        }
        let view = self.view();
        match self.slide.touch(g, view, t) {
            Felt::Moved => {
                self.scrolled_at = t;
                self.mark(d);
            }
            Felt::Tap { x, y, twice } => {
                let s = self.lay.hit(&self.doc, x - view.x, y - view.y + self.y());
                if twice {
                    self.take_word(d, s);
                } else {
                    self.choose(d, (s, s));
                    self.set_strip(d, false);
                    self.find = None;
                    if self.bottom == Bottom::Nothing {
                        self.set_bottom(d, Bottom::Keys);
                    }
                }
            }
            Felt::Nothing => {}
        }
        Act::Nothing
    }

    fn pinch(&mut self, d: &mut Desk, f: &TouchState, _t: u64) -> bool {
        if f.count < 2 {
            self.pinch = None;
            return true;
        }
        let [a, b] = [f.points[0], f.points[1]].map(|p| (p.x as i32, p.y as i32));
        let apart = rusty_math::hypotf((a.0 - b.0) as f32, (a.1 - b.1) as f32).max(40.0);
        self.slide.stop();
        self.drag = None;
        let (first, zoom) = *self.pinch.get_or_insert((apart, self.lay.zoom));
        // Le grandezze sono poche e fisse: le lettere restano nitide, e quelle già disegnate servono ancora.
        let want = ZOOMS[zoom] as f32 * apart / first;
        let away = |z: &i32| rusty_math::fabsf(*z as f32 - want);
        let to = (0..ZOOMS.len()).min_by(|i, j| away(&ZOOMS[*i]).total_cmp(&away(&ZOOMS[*j]))).unwrap_or(zoom);
        if to != self.lay.zoom {
            self.set_zoom(d, to, ((a.0 + b.0) / 2, (a.1 + b.1) / 2));
        }
        true
    }

    fn typing(&self) -> bool {
        self.bottom == Bottom::Keys
    }

    fn tick(&mut self, d: &mut Desk, t: u64) -> u64 {
        let mut next = u64::MAX;
        if self.album.tick() {
            self.mark(d);
        }
        if self.bottom == Bottom::Keys {
            if let Some(e) = self.keyboard.tick(t) {
                self.key(d, e);
            }
            next = next.min(self.keyboard.repeats_at().unwrap_or(u64::MAX));
        }
        if self.slide.tick(t) {
            self.mark(d);
        }
        if let Some((x, y)) = self.slide.held(t) {
            let view = self.view();
            let s = self.lay.hit(&self.doc, x - view.x, y - view.y + self.y());
            self.take_word(d, s);
        }
        if let Some(g) = &self.drag {
            // Vicino ai bordi il testo scorre, tanto più in fretta quanto più si è in là.
            let view = self.view();
            let y = g.at.1 + g.off.1;
            let out = (y - (view.bottom() - 36)).max(0) - (view.y + 36 - y).max(0);
            if out != 0 {
                if t >= self.scrolled_at + 16_000 {
                    self.scrolled_at = t;
                    if self.slide.go(0, self.slide.y + (out / 3).clamp(-24, 24)) {
                        self.mark(d);
                        self.settle(d);
                        self.pull(d);
                    }
                }
                next = next.min(t + 16_000);
            }
        }
        self.settle(d);
        if self.slide.gliding() {
            next = t + 8_000;
        }
        next.min(self.slide.hold_at().unwrap_or(u64::MAX))
    }

    fn pane(&self) -> &Self {
        self
    }
}

impl Pane for Page {
    fn paint(&self, d: &Desk, p: &mut Painter, saved: Saved) {
        let view = self.view();
        let chosen = Some(self.chosen).filter(|c| c.0 != c.1);
        self.lay.paint(&self.doc, &d.t, p, (view, self.y()), chosen, |p, n, r| self.album.paint(p, n as u32, r));
        if p.touches(view) {
            // Un pomello sporge dalla colonna.
            let p = &mut p.clipped(Rect::new(view.x - 14, view.y, view.w + 28, view.h));
            if self.chosen.0 == self.chosen.1 && self.bottom != Bottom::Nothing && self.find.is_none() {
                if let Some(c) = self.lay.caret(&self.doc, self.chosen.0) {
                    p.fill(Rect::new(view.x + c.x - 1, c.y - self.y() + view.y + c.h / 10, 2, c.h - c.h / 5), Color::Accent);
                }
            }
            for (r, _) in self.knobs() {
                p.round(r, R12, Color::Accent, Color::Screen);
            }
            if let (Some((_, a)), Some((_, z))) = (self.dos.first(), self.dos.last()) {
                p.round(Rect::new(a.rect.x - 8, a.rect.y - 8, z.rect.right() - a.rect.x + 16, a.rect.h + 16), R16, Color::Panel, Color::Screen);
            }
            for (w, b) in &self.dos {
                let (_, icon, label) = DOS[DOS.iter().position(|x| x.0 == *w).unwrap_or(0)];
                b.paint(p, label.get(d.lang), Some(icon), Style::Normal, true, Color::Panel);
            }
        }
        self.rails(d, p, saved);
        if let Some(f) = &self.find {
            f.paint(p);
        }
        match self.bottom {
            Bottom::Keys => self.keyboard.paint(p, d.lang, if self.find.is_some() { Text::Next } else { Text::NewLine }),
            Bottom::Panel => self.panel.paint(&d.t, p),
            Bottom::Nothing => {}
        }
    }
}

impl Page {
    /// Sceglie la parola in cui sta `s`, se c'è, e mostra che cosa se ne può fare.
    fn take_word(&mut self, d: &mut Desk, s: Spot) {
        let w = self.doc.word(s);
        self.choose(d, (Spot::new(s.para, w.start), Spot::new(s.para, w.end)));
        self.set_strip(d, true);
    }

    fn rails(&self, d: &Desk, p: &mut Painter, saved: Saved) {
        let (undo, redo) = self.doc.can_undo();
        for (b, (t, icon, _)) in self.tools.iter().zip(TOOLS) {
            let ink = match t {
                Tool::Save => match saved {
                    Saved::Yes => Color::Dim,
                    Saved::No => Color::Accent,
                    Saved::Now => Color::AccentPressed,
                },
                Tool::Undo if !undo => Color::Pressed,
                Tool::Redo if !redo => Color::Pressed,
                Tool::Keys if self.bottom == Bottom::Keys && self.find.is_none() => Color::Accent,
                Tool::Search if self.find.is_some() => Color::Accent,
                _ => Color::Text,
            };
            if self.there(t) {
                b.paint_icon(p, icon, ink, Color::Screen);
            }
        }
        if !self.doc.plain() && p.touches(LOOK) {
            let face = if self.look.pressed() { Color::Pressed } else { Color::Screen };
            if self.look.pressed() {
                p.round(LOOK, R12, face, Color::Screen);
            }
            let ramp = p.theme().ramp(face, if self.bottom == Bottom::Panel { Color::Accent } else { Color::Text });
            self.panel.sign(&d.t, p, LOOK, ramp);
        }
    }
}

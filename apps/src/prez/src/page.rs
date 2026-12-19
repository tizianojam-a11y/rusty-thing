//! Una presentazione aperta: si guarda, si tocca, si scrive.

use crate::{
    easel::{Back, Gallery, Sheet},
    grab::{self, Grab},
    panel::{Letters, Now, Wish},
    show::Show,
    view::{self, Bottom, Chooser, Do, Over, PAD, Sight, STRIP, THUMB, Thumb, Tool},
    words::Word,
};
use alloc::{borrow::ToOwned, boxed::Box, format, string::String, sync::Arc, vec::Vec};
use rusty_desk::{
    Desk, Ink as Inks, load,
    pick::{self, Pick, Picked},
    shell::{Act, Paper},
    slide::{Felt, Slide},
};
use rusty_image::Want;
use rusty_pen::P;
use rusty_sdk::{
    files::{self, Error, Task},
    jpeg, now,
};
use rusty_show::{
    Trouble,
    blank::blank,
    body::{Body, Change, Shape},
    color::Rgba,
    deck::{Deck, Figure, Sort},
    flow::Looks,
    look::Bullet,
    scene::{Choice, Mark, Scene, Spot},
    stage::Frame,
};
use rusty_type::{Look, flow::line};
use rusty_ui::{
    input::Gesture,
    keyboard::KeyEvent,
    widgets::SLOP,
};

/// Dopo quanto tempo fermi si rifà la miniatura di ciò che si sta scrivendo.
const CALM_US: u64 = 700_000;
/// Quante miniature si tengono.
const THUMBS: usize = 40;
const NOTE_US: u64 = 4_000_000;

/// Il testo che si sta scrivendo.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Edit {
    node: usize,
    /// Quale dei testi di quell'oggetto: una tabella ne ha uno per casella.
    nth: usize,
    /// Il pezzo scelto. Se i due capi sono lo stesso, è il cursore.
    a: usize,
    b: usize,
}

/// Un dito che sposta un oggetto.
struct Drag {
    grab: Grab,
    from: P,
    /// Com'era, e com'è adesso.
    was: Frame,
    now: Frame,
    keep: bool,
    live: bool,
    down: (i32, i32),
}

/// Un dito che sposta un capo del pezzo scelto, o il cursore.
struct Pull {
    /// Quello che sta fermo. `None`: si sposta il cursore.
    still: Option<usize>,
    off: (i32, i32),
}

/// Che cosa sta dipingendo il secondo filo.
enum For {
    Thumb(u32, usize),
    Card(usize),
    Show,
}

pub struct Page {
    deck: Deck,
    s: Sight,
    gallery: Gallery,
    back: Back,
    back_for: For,
    /// Le immagini della diapositiva.
    needs: Vec<(u32, u32, u32)>,
    picked: Option<usize>,
    edit: Option<Edit>,
    drag: Option<Drag>,
    pull: Option<Pull>,
    feel: Slide,
    /// Il passo a cui appartiene ciò che si scrive.
    step: u64,
    /// L'aspetto di ciò che si scriverà, se non è quello di prima.
    wishes: Vec<Wish>,
    clip: String,
    colors: Vec<(Rgba, String)>,
    /// C'è da rifare cursore, cornice e pannello.
    stale: bool,
    /// Il cursore deve finire dove si vede.
    follow: bool,
    edited_at: u64,
    soon: Option<(u32, Arc<Scene>)>,
    pick: Option<Pick>,
    folder: String,
    photo: Option<Task<Result<Vec<u8>, Error>>>,
}

fn meet(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

impl Page {
    fn with(d: &mut Desk, deck: Deck) -> Self {
        let s = Sight::new(d, deck.size);
        let mut p = Self {
            deck,
            s,
            gallery: Gallery::default(),
            back: Back::default(),
            back_for: For::Show,
            needs: Vec::new(),
            picked: None,
            edit: None,
            drag: None,
            pull: None,
            feel: Slide::default(),
            step: 1,
            wishes: Vec::new(),
            clip: String::new(),
            colors: Vec::new(),
            stale: true,
            follow: false,
            edited_at: 0,
            soon: None,
            pick: None,
            folder: pick::ROOT.into(),
            photo: None,
        };
        p.go_to(d, 0);
        p
    }

    fn at(&self) -> usize {
        self.s.at
    }

    // ── La diapositiva ───────────────────────────────────────────────────────────────────────────────────────────────

    /// Mostra la diapositiva `i`, o quella più vicina.
    fn go_to(&mut self, d: &mut Desk, i: usize) {
        self.close_edit(d);
        self.s.at = i.min(self.deck.len().saturating_sub(1));
        (self.picked, self.drag, self.s.moving) = (None, None, None);
        self.s.dos.clear();
        self.colors = self.deck.colors(self.s.at);
        self.count(d);
        self.renew(d);
        // La sua miniatura in vista.
        let (pitch, at) = (self.s.pitch(), self.s.at as i32);
        let y = self.s.strip.y.min(at * pitch).max((at + 1) * pitch - STRIP.h);
        self.s.strip.go(0, y);
        self.set_tools(d);
        d.redraw();
    }

    /// Quante sono, e come sono adesso.
    fn count(&mut self, d: &mut Desk) {
        let n = self.deck.len();
        self.s.stamps.clear();
        self.s.stamps.extend((0..n).filter_map(|i| self.deck.slide(i)).map(|s| s.stamp));
        self.s.strip.limit(0, n as i32 * self.s.pitch() + 4 - STRIP.h);
        self.s.can = (self.deck.can_undo(), self.deck.can_redo());
        d.dirty.mark(STRIP);
    }

    /// La scena da capo, e la tela tutta.
    fn renew(&mut self, d: &mut Desk) {
        self.s.sheet.spoil(None);
        self.s.scene = (!self.deck.is_empty()).then(|| Arc::new(self.deck.scene(&self.s.faces, self.s.at, true)));
        self.scened(d);
    }

    fn scened(&mut self, d: &mut Desk) {
        self.needs = self.s.scene.as_ref().map_or(Vec::new(), |s| s.photos(self.s.sheet.scale));
        self.s.prints = self.gallery.prints(&self.needs);
        self.stale = true;
        d.dirty.mark(self.s.stage());
    }

    /// È cambiato un oggetto: si rifà la scena, e la tela dov'era e dov'è.
    fn remake(&mut self, d: &mut Desk, node: usize) {
        let before = self.s.scene.as_ref().and_then(|s| s.bounds(node));
        let scene = self.deck.scene(&self.s.faces, self.s.at, true);
        let part = [before, scene.bounds(node)].into_iter().flatten().reduce(meet);
        self.s.sheet.spoil(Some(part.unwrap_or_default()));
        self.s.scene = Some(Arc::new(scene));
        self.edited_at = now();
        self.count(d);
        self.scened(d);
    }

    /// Tutto a posto perché si possa disegnare.
    fn settle(&mut self, d: &mut Desk) {
        if let Some(scene) = &self.s.scene {
            let deck = &self.deck;
            self.gallery.want(&self.needs, |n| deck.photo(n));
            let choice = Choice { hints: true, without: self.s.moving.map(|m| m.0) };
            if self.s.sheet.draw(scene, &self.s.faces, self.s.prints.clone(), choice) {
                d.dirty.mark(self.s.stage());
            }
        }
        if core::mem::take(&mut self.stale) {
            self.scroll();
            self.s.signs = self.signs();
            d.dirty.mark(self.s.stage());
            if self.s.bottom == Bottom::Panel {
                self.tell(d);
            }
        }
    }

    // ── Chi è scelto ─────────────────────────────────────────────────────────────────────────────────────────────────

    /// L'oggetto a cui si riferiscono i pulsanti.
    fn chosen(&self) -> Option<usize> {
        self.edit.map(|e| e.node).or(self.picked)
    }

    fn pick_node(&mut self, d: &mut Desk, node: Option<usize>) {
        self.picked = node;
        self.s.dos.clear();
        self.stale = true;
        self.set_tools(d);
        d.redraw();
    }

    fn set_tools(&mut self, d: &mut Desk) {
        let chosen = self.chosen();
        let sort = chosen.map(|n| self.deck.sort(self.at(), n));
        let writes = chosen.is_some_and(|n| self.can_write(n));
        let looks = writes || matches!(sort, Some(Sort::Shape | Sort::Line | Sort::Photo));
        self.s.tools = view::tools(self.s.bottom, !self.deck.is_empty(), chosen.is_some(), writes, looks);
        d.dirty.mark(rusty_ui::Rect::new(0, 0, 1024, 240));
    }

    fn can_write(&self, node: usize) -> bool {
        self.s.scene.as_ref().is_some_and(|s| s.spots(node).next().is_some()) || self.deck.sort(self.at(), node) == Sort::Shape
    }

    /// Il testo che si sta scrivendo, nella scena di adesso.
    fn spot(&self) -> Option<(&Scene, &Spot)> {
        let (scene, e) = (self.s.scene.as_ref()?, self.edit?);
        scene.spots(e.node).nth(e.nth).map(|s| (&**scene, s))
    }

    fn body(&self) -> Option<(Body, usize)> {
        let (_, spot) = self.spot()?;
        Some((self.deck.body(self.at(), spot.node, spot.at)?, spot.at))
    }

    fn set_bottom(&mut self, d: &mut Desk, to: Bottom) {
        if self.s.bottom != to {
            self.s.keyboard.reset(&mut d.dirty);
            self.s.keyboard.set_ready(true, &mut d.dirty);
            self.s.panel.cancel(&mut d.dirty);
            self.s.bottom = to;
            (self.follow, self.stale) = (true, true);
            self.s.dos.clear();
            self.set_tools(d);
            d.redraw();
        }
    }

    /// Comincia a scrivere in un testo dell'oggetto: quello sotto al punto, se c'è.
    fn write_in(&mut self, d: &mut Desk, node: usize, at: Option<P>) {
        if self.edit.is_some_and(|e| e.node != node) {
            self.close_edit(d);
        }
        let empty = self.s.scene.as_ref().is_none_or(|s| s.spots(node).next().is_none());
        if empty {
            if !self.deck.open_text(self.at(), node) {
                return;
            }
            self.remake(d, node);
        }
        let Some(scene) = self.s.scene.clone() else { return };
        let local = |s: &Spot| at.and_then(|p| Some(scene.text(s).1.back()?.at(p)));
        let inside = |s: &Spot| local(s).is_some_and(|[x, y]| (s.rect[0]..=s.rect[2]).contains(&x) && (s.rect[1]..=s.rect[3]).contains(&y));
        let nth = scene.spots(node).position(inside).unwrap_or(0);
        let Some(spot) = scene.spots(node).nth(nth) else { return };
        let len = self.deck.body(self.at(), node, spot.at).map_or(0, |b| b.len());
        let to = local(spot).map_or(len, |[x, y]| scene.text(spot).0.hit(x, y)).min(len);
        self.edit = Some(Edit { node, nth, a: to, b: to });
        self.picked = Some(node);
        self.choose(d, to, to);
        self.s.dos.clear();
        if self.s.bottom == Bottom::Nothing {
            self.set_bottom(d, Bottom::Keys);
        }
        self.set_tools(d);
    }

    fn choose(&mut self, d: &mut Desk, a: usize, b: usize) {
        if let Some(e) = &mut self.edit {
            (e.a, e.b) = (a, b);
        }
        self.wishes.clear();
        self.step += 1;
        (self.stale, self.follow) = (true, true);
        d.dirty.mark(self.s.stage());
    }

    /// Finito di scrivere. Una casella rimasta vuota non serve a nessuno.
    fn close_edit(&mut self, d: &mut Desk) {
        let empty = self.body().is_some_and(|b| b.0.is_empty());
        if let Some(e) = self.edit.take() {
            self.step += 1;
            self.deck.pause();
            if empty && self.deck.slide(self.at()).and_then(|s| s.nodes.get(e.node)).is_some_and(|n| n.contains(" txBox=\"1\"")) {
                self.deck.remove(self.at(), e.node);
                self.picked = None;
                self.count(d);
                self.renew(d);
            }
        }
        self.s.dos.clear();
        self.set_bottom(d, Bottom::Nothing);
    }

    // ── Scrivere ─────────────────────────────────────────────────────────────────────────────────────────────────────

    /// Scrive un testo nuovo nell'oggetto, e mette il cursore.
    fn put_body(&mut self, d: &mut Desk, body: &Body, at: usize, (a, b): (usize, usize)) {
        let Some(e) = self.edit else { return };
        let i = self.at();
        self.deck.begin(self.step);
        self.deck.set_body(i, e.node, at, body);
        self.deck.fit(&self.s.faces, i, e.node, at);
        self.edit = Some(Edit { a, b, ..e });
        self.follow = true;
        self.remake(d, e.node);
    }

    fn insert(&mut self, d: &mut Desk, text: &str) {
        let (Some(e), Some((mut body, at))) = (self.edit, self.body()) else { return };
        body.erase(e.a..e.b);
        let to = body.insert(e.a, text);
        for w in core::mem::take(&mut self.wishes) {
            self.restyle(&mut body, e.a..to, w);
        }
        self.put_body(d, &body, at, (to, to));
    }

    fn key(&mut self, d: &mut Desk, key: KeyEvent) {
        if !self.s.dos.is_empty() {
            self.s.dos.clear();
        }
        match key {
            KeyEvent::Char(c) => self.insert(d, c.encode_utf8(&mut [0; 4])),
            KeyEvent::Enter => self.insert(d, "\n"),
            KeyEvent::Backspace => {
                let (Some(e), Some((mut body, at))) = (self.edit, self.body()) else { return };
                let from = if e.a == e.b { e.a.saturating_sub(1) } else { e.a };
                if from < e.b {
                    body.erase(from..e.b);
                    self.put_body(d, &body, at, (from, from));
                }
            }
        }
    }

    /// Cambia l'aspetto di un pezzo di testo.
    fn restyle(&self, body: &mut Body, range: core::ops::Range<usize>, w: Wish) {
        let ink;
        let change = match w {
            Wish::Bold(b) => Change::Bold(b),
            Wish::Italic(b) => Change::Italic(b),
            Wish::Under(b) => Change::Under(b),
            Wish::Size(s) => Change::Size(u32::from(s) * 100),
            Wish::Ink(i) => {
                let Some((_, xml)) = self.colors.get(i) else { return };
                ink = format!("<a:solidFill>{xml}</a:solidFill>");
                Change::Ink(&ink)
            }
            Wish::Align(a) => return body.reshape(range, Shape::Align(a)),
            Wish::List(l) => {
                return body.reshape(
                    range,
                    match l {
                        None => Shape::Plain,
                        Some(false) => Shape::Dot,
                        Some(true) => Shape::Number,
                    },
                );
            }
            Wish::Level(_) | Wish::Fill(_) | Wish::Edge(_) => return,
        };
        body.restyle(range, change);
    }

    fn wish(&mut self, d: &mut Desk, w: Wish) {
        let (i, Some(node)) = (self.at(), self.chosen()) else { return };
        if let Wish::Fill(c) | Wish::Edge(c) = w {
            let xml = c.and_then(|c| self.colors.get(c)).map(|c| c.1.clone());
            self.deck.begin(0);
            if matches!(w, Wish::Fill(_)) {
                self.deck.set_fill(i, node, xml.as_deref());
            } else {
                self.deck.set_line(i, node, xml.as_deref());
            }
            return self.remake(d, node);
        }
        // Chi sta scrivendo cambia il pezzo scelto, la parola, o ciò che scriverà; chi ha scelto l'oggetto, tutto il suo testo.
        let Some(e) = self.edit else {
            self.step += 1;
            for nth in 0..self.s.scene.as_ref().map_or(0, |s| s.spots(node).count()) {
                let Some(at) = self.s.scene.as_ref().and_then(|s| s.spots(node).nth(nth)).map(|s| s.at) else { continue };
                let Some(mut body) = self.deck.body(i, node, at) else { continue };
                let all = 0..body.len();
                self.apply(&mut body, all, w, node, nth);
                self.deck.begin(self.step);
                self.deck.set_body(i, node, at, &body);
                self.deck.fit(&self.s.faces, i, node, at);
                self.remake(d, node);
            }
            return;
        };
        let Some((mut body, at)) = self.body() else { return };
        let mut range = e.a..e.b;
        if w.letters() && range.is_empty() {
            let word = body.word(e.a);
            if word.start < e.a && e.a < word.end {
                range = word;
            } else {
                // Di ogni genere vale l'ultimo.
                self.wishes.retain(|x| core::mem::discriminant(x) != core::mem::discriminant(&w));
                self.wishes.push(w);
                self.stale = true;
                return;
            }
        }
        self.step += 1;
        self.apply(&mut body, range, w, e.node, e.nth);
        self.put_body(d, &body, at, (e.a, e.b));
        self.step += 1;
    }

    fn apply(&self, body: &mut Body, range: core::ops::Range<usize>, w: Wish, node: usize, nth: usize) {
        if let Wish::Level(deeper) = w {
            let level = self.s.scene.as_ref().and_then(|s| s.spots(node).nth(nth)).and_then(|s| s.looks.get(body.find(range.start).0)).map_or(0, |l| l.level);
            return body.reshape(range, Shape::Level(if deeper { (level + 1).min(4) } else { level.saturating_sub(1) }));
        }
        self.restyle(body, range, w);
    }

    /// Dice al pannello com'è ciò che è scelto.
    fn tell(&mut self, d: &mut Desk) {
        let Some(node) = self.chosen() else { return };
        let i = self.at();
        let mut now = Now::default();
        if matches!(self.deck.sort(i, node), Sort::Shape | Sort::Line | Sort::Photo) {
            let [fill, edge] = self.deck.dress(i, node).map(|x| {
                let xml = x?;
                if xml.is_empty() { Some(None) } else { self.colors.iter().position(|c| c.1 == xml).map(Some) }
            });
            now.fill = (self.deck.sort(i, node) == Sort::Shape).then_some(fill);
            now.edge = Some(edge);
        }
        let (nth, at) = self.edit.map_or((0, 0), |e| (e.nth, if e.a == e.b { e.a } else { e.a + 1 }));
        let spot = self.s.scene.as_ref().and_then(|s| s.spots(node).nth(nth));
        if let Some((looks, body)) = spot.and_then(|s| Some((&s.looks, self.deck.body(i, node, s.at)?))) {
            now.letters = self.letters(looks, &body, at);
        }
        let colors: Vec<Rgba> = self.colors.iter().map(|c| c.0).collect();
        self.s.panel.tell(d, now, &colors);
    }

    /// Com'è il testo prima di un carattere, con ciò che si è già chiesto per quello che si scriverà.
    fn letters(&self, looks: &[Looks], body: &Body, at: usize) -> Option<Letters> {
        let (p, x) = body.find(at);
        let l = looks.get(p)?;
        let mut left = x;
        let run = body.paras[p].runs.iter().position(|r| {
            let n = r.text.chars().count();
            let here = left <= n;
            left = left.saturating_sub(n);
            here
        });
        let c = run.and_then(|r| l.runs.get(r)).copied().unwrap_or(l.end);
        let list = match l.para.bullet {
            Bullet::Number(..) => Some(true),
            Bullet::None => None,
            _ => Some(false),
        };
        let mut n = Letters { bold: c.bold, italic: c.italic, under: c.under, size: c.size, color: c.color, align: l.para.align, list };
        for w in &self.wishes {
            match *w {
                Wish::Bold(b) => n.bold = b,
                Wish::Italic(b) => n.italic = b,
                Wish::Under(b) => n.under = b,
                Wish::Size(s) => n.size = s.into(),
                Wish::Ink(i) => n.color = self.colors.get(i).map_or(n.color, |c| c.0),
                _ => {}
            }
        }
        Some(n)
    }

    // ── Ciò che sta sopra alla diapositiva ───────────────────────────────────────────────────────────────────────────

    fn signs(&self) -> Vec<Mark> {
        let scale = self.s.sheet.scale;
        let mut all = Vec::new();
        if let (Some(e), Some((scene, spot))) = (self.edit, self.spot()) {
            let (flow, to) = scene.text(spot);
            if e.a != e.b {
                all.extend(flow.cover(e.a..e.b).map(|r| view::slab(r, to, view::accent(90))));
            } else if self.s.bottom != Bottom::Nothing {
                let (x, top, bottom) = flow.caret(e.a);
                let w = 1.0 / scale / to.scale();
                // Con il filo bianco si vede anche sul suo stesso colore.
                all.push(view::slab([x - 2.0 * w, top, x + 2.0 * w, bottom], to, [255; 4]));
                all.push(view::slab([x - w, top, x + w, bottom], to, view::accent(255)));
            }
            for (p, _) in self.handles() {
                all.push(view::disc(p, 12.5 / scale, [255; 4]));
                all.push(view::disc(p, 11.0 / scale, view::accent(255)));
            }
            return all;
        }
        let Some((node, f)) = self.framed() else { return all };
        let line = self.deck.sort(self.at(), node) == Sort::Line;
        let corners: Vec<P> = if line { grab::ends(&f).into() } else { grab::corners(&f).into() };
        let live = self.drag.as_ref().filter(|g| g.live);
        let knobs = if live.is_some() { Vec::new() } else { self.knobs(node, &f) };
        if let Some(g) = live.filter(|g| g.grab == Grab::Move) {
            // Le due linee di mezzo, quando ci si è sopra.
            let [w, h] = self.deck.size;
            let is_mid = |i: usize| (g.now.off[i] + g.now.size[i] / 2.0 - self.deck.size[i] / 2.0).abs() < 0.01;
            if is_mid(0) {
                all.push(view::path(&[[w / 2.0, 0.0], [w / 2.0, h]], false, 1.0 / scale, view::accent(200)));
            }
            if is_mid(1) {
                all.push(view::path(&[[0.0, h / 2.0], [w, h / 2.0]], false, 1.0 / scale, view::accent(200)));
            }
        }
        all.extend(view::frame_signs(&corners, &knobs, line, scale));
        all
    }

    /// L'oggetto scelto, e dov'è.
    fn framed(&self) -> Option<(usize, Frame)> {
        let node = self.picked?;
        if let Some(g) = self.drag.as_ref().filter(|g| g.live) {
            return Some((node, g.now));
        }
        Some((node, self.deck.frame(&self.s.faces, self.at(), node)?))
    }

    fn movable(&self, node: usize) -> bool {
        self.s.scene.as_ref().is_some_and(|s| s.things.get(node).is_some_and(|t| t.placed))
    }

    fn knobs(&self, node: usize, f: &Frame) -> Vec<(Grab, P)> {
        let sort = self.deck.sort(self.at(), node);
        if !self.movable(node) || sort == Sort::Table || self.s.bottom != Bottom::Nothing {
            return Vec::new();
        }
        let mut all = grab::knobs(f, sort == Sort::Line, 44.0 / self.s.sheet.scale);
        if self.s.scene.as_ref().is_some_and(|_| sort == Sort::Other) {
            all.retain(|k| k.0 != Grab::Turn);
        }
        all
    }

    /// I pomelli del pezzo scelto, sulla diapositiva: dove sono, e quale capo tengono.
    fn handles(&self) -> Vec<(P, bool)> {
        let (Some(e), Some((scene, spot))) = (self.edit, self.spot()) else { return Vec::new() };
        if self.s.bottom == Bottom::Nothing {
            return Vec::new();
        }
        let (flow, to) = scene.text(spot);
        let down = 11.0 / self.s.sheet.scale / to.scale();
        let one = |at: usize, last: bool| {
            let (x, _, bottom) = flow.caret(at);
            (to.at([x, bottom + down]), last)
        };
        if e.a == e.b { [one(e.a, true)].into() } else { [one(e.b, true), one(e.a, false)].into() }
    }

    /// Con la tastiera si vede solo un pezzo di diapositiva: quello giusto.
    fn scroll(&mut self) {
        let follow = core::mem::take(&mut self.follow);
        if self.s.bottom == Bottom::Nothing {
            return;
        }
        let h = self.s.stage().h;
        self.s.scroll.limit(0, self.s.sheet.h + 2 * PAD + 16 - h);
        if !follow {
            return;
        }
        let row = |y: f32| (y * self.s.sheet.scale) as i32 + PAD;
        let caret = self.edit.zip(self.spot()).map(|(e, (scene, spot))| {
            let (flow, to) = scene.text(spot);
            let (x, top, bottom) = flow.caret(e.b);
            let (a, b) = (to.at([x, top]), to.at([x, bottom]));
            (row(a[1].min(b[1])), row(a[1].max(b[1])))
        });
        let Some((top, bottom)) = caret.or_else(|| self.framed().map(|(_, f)| (row(f.off[1]), row(f.off[1] + f.size[1])))) else { return };
        // Se non ci sta tutto, conta di più la cima.
        let y = self.s.scroll.y.max(bottom + 30 - h).min(top - 12);
        self.s.scroll.go(0, y);
    }

    // ── Il dito ──────────────────────────────────────────────────────────────────────────────────────────────────────

    fn grab_at(&self, x: i32, y: i32) -> Option<Drag> {
        let (node, f) = self.framed()?;
        if !self.movable(node) || self.s.bottom != Bottom::Nothing {
            return None;
        }
        let p = self.s.to_slide(x, y);
        let far = |k: &P| rusty_math::hypotf(k[0] - p[0], k[1] - p[1]) * self.s.sheet.scale;
        let knob = self.knobs(node, &f).into_iter().filter(|k| far(&k.1) < 30.0).min_by(|a, b| far(&a.1).total_cmp(&far(&b.1)));
        let scene = self.s.scene.as_ref()?;
        let grab = match knob {
            Some(k) => k.0,
            None if scene.hit(p, 8.0 / self.s.sheet.scale) == Some(node) => Grab::Move,
            None => return None,
        };
        let keep = self.deck.sort(self.at(), node) == Sort::Photo;
        Some(Drag { grab, from: p, was: f, now: f, keep, live: false, down: (x, y) })
    }

    /// Il dito si è mosso: l'oggetto lo segue.
    fn drag_to(&mut self, d: &mut Desk, x: i32, y: i32) {
        let to = self.s.to_slide(x, y);
        let (i, page, near) = (self.at(), self.deck.size, 7.0 / self.s.sheet.scale);
        let (Some(g), Some(node)) = (&mut self.drag, self.picked) else { return };
        if !g.live {
            if (x - g.down.0).abs().max((y - g.down.1).abs()) < SLOP {
                return;
            }
            g.live = true;
            // Da qui in poi l'oggetto non è più sulla tela.
            let bounds = self.s.scene.as_ref().and_then(|s| s.bounds(node));
            self.s.sheet.spoil(Some(bounds.unwrap_or_default()));
            self.s.moving = Some((node, [0.0; 2]));
            self.s.dos.clear();
            if g.grab != Grab::Move {
                self.deck.begin(0);
            }
        }
        g.now = grab::pull(g.grab, &g.was, g.from, to, g.keep, page, near);
        if g.grab == Grab::Move {
            self.s.moving = Some((node, [g.now.off[0] - g.was.off[0], g.now.off[1] - g.was.off[1]]));
        } else {
            let new = g.now;
            self.deck.set_frame(i, node, new);
            // La tela non cambia: l'oggetto lo si disegna sopra.
            self.s.scene = Some(Arc::new(self.deck.scene(&self.s.faces, i, true)));
            self.scened(d);
        }
        self.stale = true;
        d.dirty.mark(self.s.stage());
    }

    /// Il dito si è alzato. `true`: aveva spostato qualcosa.
    fn drop_it(&mut self, d: &mut Desk) -> bool {
        let (Some(g), Some(node)) = (self.drag.take(), self.picked) else { return false };
        if !g.live {
            return false;
        }
        let i = self.at();
        if g.grab == Grab::Move {
            self.deck.begin(0);
            self.deck.set_frame(i, node, g.now);
        }
        // Una casella che segue il suo testo si riadatta alla larghezza nuova.
        let at = self.s.scene.as_ref().and_then(|s| s.spots(node).next()).map(|s| s.at);
        if let Some(at) = at.filter(|_| matches!(g.grab, Grab::Side(..))) {
            self.deck.fit(&self.s.faces, i, node, at);
        }
        self.s.moving = None;
        self.remake(d, node);
        true
    }

    fn tap(&mut self, d: &mut Desk, (x, y): (i32, i32), twice: bool) {
        let p = self.s.to_slide(x, y);
        let Some(scene) = self.s.scene.clone() else { return };
        if !self.s.dos.is_empty() && self.edit.is_none() {
            self.s.dos.clear();
            return d.dirty.mark(self.s.stage());
        }
        let hit = scene.hit(p, 10.0 / self.s.sheet.scale);
        if let Some(e) = self.edit {
            if hit != Some(e.node) && hit.is_none_or(|n| !self.can_write(n)) {
                // Fuori da tutto: si è finito di scrivere.
                self.close_edit(d);
                return self.pick_node(d, hit);
            }
        }
        let Some(node) = hit else { return self.pick_node(d, None) };
        // Un posto vuoto si comincia subito a riempire.
        let vacant = scene.marks_of(node).iter().any(|m| m.hint);
        if self.edit.is_some() || self.picked == Some(node) || vacant && self.can_write(node) {
            if self.can_write(node) {
                self.write_in(d, node, Some(p));
                if twice {
                    self.take_word(d);
                }
            }
        } else {
            self.pick_node(d, Some(node));
        }
    }

    fn take_word(&mut self, d: &mut Desk) {
        let (Some(e), Some((body, _))) = (self.edit, self.body()) else { return };
        let w = body.word(e.a);
        self.choose(d, w.start, w.end);
        self.offer(d);
    }

    /// Che cosa si può fare con il pezzo scelto.
    fn offer(&mut self, d: &mut Desk) {
        let Some(e) = self.edit else { return };
        let some = e.a != e.b;
        let list: Vec<Do> = [(Do::Copy, some), (Do::Cut, some), (Do::Paste, !self.clip.is_empty()), (Do::All, true)].into_iter().filter(|x| x.1).map(|x| x.0).collect();
        // In fondo, o in cima se in fondo c'è il pezzo scelto.
        self.scroll();
        let low = self.handles().iter().any(|(p, _)| (p[1] * self.s.sheet.scale) as i32 + self.s.corner().1 > 140);
        self.s.set_dos(d, &list, low);
    }

    fn act(&mut self, d: &mut Desk, what: Do) {
        self.s.dos.clear();
        d.redraw();
        let i = self.at();
        match what {
            Do::Copy | Do::Cut => {
                let (Some(e), Some((body, _))) = (self.edit, self.body()) else { return };
                self.clip = body.text().chars().skip(e.a).take(e.b - e.a).collect();
                if what == Do::Cut { self.insert(d, "") } else { self.choose(d, e.b, e.b) }
            }
            Do::Paste => {
                let text = self.clip.clone();
                self.step += 1;
                self.insert(d, &text);
                self.step += 1;
            }
            Do::All => {
                let len = self.body().map_or(0, |b| b.0.len());
                self.choose(d, 0, len);
                self.offer(d);
            }
            Do::Twin => {
                self.deck.duplicate(i);
                self.go_to(d, i + 1);
            }
            Do::Up | Do::Down => {
                let to = if what == Do::Up { i.saturating_sub(1) } else { (i + 1).min(self.deck.len() - 1) };
                self.deck.shift(i, to);
                self.go_to(d, to);
                self.slide_menu(d);
            }
            Do::Delete => {
                self.deck.delete(i);
                self.go_to(d, i);
            }
        }
    }

    /// Che cosa si può fare con la diapositiva.
    fn slide_menu(&mut self, d: &mut Desk) {
        let (i, n) = (self.at(), self.deck.len());
        let list: Vec<Do> = [(Do::Twin, true), (Do::Up, i > 0), (Do::Down, i + 1 < n), (Do::Delete, true)].into_iter().filter(|x| x.1).map(|x| x.0).collect();
        self.s.set_dos(d, &list, false);
    }

    // ── I pulsanti ───────────────────────────────────────────────────────────────────────────────────────────────────

    fn add(&mut self, d: &mut Desk, what: Figure) {
        let [w, h] = self.deck.size;
        let size = match what {
            Figure::Text => [w * 0.4, 40.0],
            Figure::Line => [w * 0.3, 0.0],
            Figure::Arrow => [w * 0.22, h * 0.16],
            Figure::Ellipse => [h * 0.35; 2],
            _ => [w * 0.28, h * 0.28],
        };
        // Una sull'altra non si vedrebbero.
        let off = (self.deck.slide(self.at()).map_or(0, |s| s.nodes.len()) % 5) as f32 * 14.0;
        let f = Frame { off: [(w - size[0]) / 2.0 + off, (h - size[1]) / 2.0 + off], size, ..Frame::default() };
        let node = self.deck.add(self.at(), what, f);
        self.added(d, node);
        if what == Figure::Text {
            self.write_in(d, node, None);
        }
    }

    fn added(&mut self, d: &mut Desk, node: usize) {
        self.remake(d, node);
        self.pick_node(d, Some(node));
    }

    fn back_to(&mut self, d: &mut Desk, to: Option<usize>) {
        let Some(i) = to else { return };
        let edit = self.edit.filter(|_| i == self.at());
        let bottom = self.s.bottom;
        let picked = self.picked.filter(|_| i == self.at());
        // Ciò che si stava scrivendo c'è ancora? Allora si resta lì.
        self.edit = None;
        self.s.bottom = Bottom::Nothing;
        self.go_to(d, i);
        let there = |n: usize| self.deck.slide(i).is_some_and(|s| n < s.nodes.len());
        self.picked = picked.filter(|n| there(*n));
        if let Some(e) = edit.filter(|e| there(e.node)) {
            self.edit = Some(e);
            if let Some((body, _)) = self.body() {
                let len = body.len();
                self.edit = Some(Edit { a: e.a.min(len), b: e.b.min(len), ..e });
                self.s.bottom = bottom;
            } else {
                self.edit = None;
            }
        }
        (self.follow, self.stale) = (true, true);
        self.step += 1;
        self.set_tools(d);
    }

    fn tool(&mut self, d: &mut Desk, t: Tool, time: u64) -> Act {
        let i = self.at();
        match t {
            Tool::Back if self.s.bottom != Bottom::Nothing => {
                let node = self.chosen();
                self.close_edit(d);
                self.picked = self.picked.and(node);
                self.pick_node(d, self.picked);
            }
            Tool::Back => return Act::Back,
            Tool::Save => return Act::Save,
            Tool::Add => {
                let all: Vec<(usize, String)> = if self.deck.is_empty() { self.deck.layouts(0) } else { self.deck.layouts(i) }.map(|(n, l)| (n, l.name.clone())).collect();
                let all = all.into_iter().map(|(n, name)| (n, name, self.deck.sample(&self.s.faces, n))).collect();
                self.s.over = Over::Choose(Chooser::new(d, self.deck.size, all));
            }
            Tool::Play => {
                if !self.deck.is_empty() {
                    self.close_edit(d);
                    let show = Show::new(d, &mut self.deck, &self.s.faces, i, time);
                    self.s.over = Over::Show(Box::new(show));
                }
            }
            Tool::Text => self.add(d, Figure::Text),
            Tool::Rect => self.add(d, Figure::Rect),
            Tool::Oval => self.add(d, Figure::Ellipse),
            Tool::Arrow => self.add(d, Figure::Arrow),
            Tool::Line => self.add(d, Figure::Line),
            Tool::Photo => {
                let (pick, sight) = Pick::new(d, Word::Photos.get(d.lang), &self.folder, &[".jpg", ".jpeg", ".png", ".gif", ".bmp"]);
                (self.pick, self.s.over) = (Some(pick), Over::Pick(Box::new(sight)));
            }
            Tool::Keys => {
                if self.s.bottom == Bottom::Keys {
                    self.close_edit(d);
                    self.pick_node(d, self.picked);
                } else if let Some(n) = self.chosen() {
                    if self.edit.is_none() {
                        self.write_in(d, n, None);
                    }
                    if self.edit.is_some() {
                        self.set_bottom(d, Bottom::Keys);
                    }
                }
            }
            Tool::Look => {
                let to = match (self.s.bottom, self.edit) {
                    (Bottom::Panel, Some(_)) => Bottom::Keys,
                    (Bottom::Panel, None) => Bottom::Nothing,
                    _ => Bottom::Panel,
                };
                self.set_bottom(d, to);
                self.stale = true;
            }
            Tool::Twin => {
                if let Some(n) = self.picked {
                    let node = self.deck.copy(&self.s.faces, i, n);
                    self.added(d, node);
                }
            }
            Tool::Raise | Tool::Lower => {
                if let Some(n) = self.picked {
                    let to = self.deck.lift(i, n, t == Tool::Raise);
                    if to != n {
                        self.renew(d);
                        self.count(d);
                        self.edited_at = time;
                        self.pick_node(d, Some(to));
                    }
                }
            }
            Tool::Trash => {
                if let Some(n) = self.picked.take() {
                    self.deck.remove(i, n);
                    self.renew(d);
                    self.count(d);
                    self.pick_node(d, None);
                }
            }
            Tool::Undo => {
                let to = self.deck.undo();
                self.back_to(d, to);
            }
            Tool::Redo => {
                let to = self.deck.redo();
                self.back_to(d, to);
            }
        }
        Act::Nothing
    }

    fn say(&mut self, d: &mut Desk, what: &str) {
        self.s.note = Some((now() + NOTE_US, line(&mut d.t, what, Look::new(18), Inks::TEXT, 860)));
        d.redraw();
    }

    /// Mette un'immagine scelta dalla scheda.
    fn put_photo(&mut self, d: &mut Desk, data: Vec<u8>) {
        let kind = match &data[..] {
            [0xFF, 0xD8, ..] => "jpeg",
            [0x89, b'P', ..] => "png",
            [b'G', b'I', ..] => "gif",
            [b'B', b'M', ..] => "bmp",
            _ => return self.say(d, Word::NoPhoto.get(d.lang)),
        };
        if self.deck.weight() + data.len() > Self::MOST - (64 << 10) {
            return self.say(d, Word::Heavy.get(d.lang));
        }
        let Some(small) = jpeg::decode(&data, Want { width: 32, height: 32, under: [0; 3], as_is: true }) else { return self.say(d, Word::NoPhoto.get(d.lang)) };
        let [w, h] = self.deck.size;
        let (pw, ph) = (small.full.0.max(1) as f32, small.full.1.max(1) as f32);
        let k = (w * 0.5 / pw).min(h * 0.6 / ph);
        let size = [pw * k, ph * k];
        let f = Frame { off: [(w - size[0]) / 2.0, (h - size[1]) / 2.0], size, ..Frame::default() };
        let node = self.deck.add_photo(self.at(), data, kind, f);
        self.added(d, node);
    }

    /// Le schermate che coprono il resto. `true`: il gesto era loro.
    fn touch_over(&mut self, d: &mut Desk, g: Gesture, t: u64) -> bool {
        match &mut self.s.over {
            Over::Nothing => return false,
            Over::Show(s) => {
                if !s.touch(d, &mut self.deck, &self.s.faces, &mut self.back, g, t) {
                    self.leave_show(d);
                }
            }
            Over::Pick(s) => {
                let Some(p) = &mut self.pick else { return false };
                let got = p.touch(d, s, g, t);
                if got != Picked::Nothing {
                    self.folder = p.path().to_owned();
                    (self.pick, self.s.over) = (None, Over::Nothing);
                    d.redraw();
                }
                if let Picked::File(path) = got {
                    self.photo = Some(Box::pin(async move { load(&path, Self::MOST).await }));
                }
            }
            Over::Choose(c) => {
                let mut done = c.back.touch(g, &mut d.dirty);
                let mut new = None;
                match c.slide.touch(g, c.view(), t) {
                    Felt::Moved => d.redraw(),
                    Felt::Tap { x, y, .. } => new = c.hit(x, y).map(|i| c.cards[i].layout),
                    Felt::Nothing => {}
                }
                if let Some(layout) = new {
                    let to = if self.deck.is_empty() { 0 } else { self.s.at + 1 };
                    self.deck.insert(to, layout);
                    self.s.over = Over::Nothing;
                    self.go_to(d, to);
                    done = true;
                }
                if done {
                    self.s.over = Over::Nothing;
                    d.redraw();
                }
            }
        }
        true
    }

    fn leave_show(&mut self, d: &mut Desk) {
        if let Over::Show(s) = core::mem::replace(&mut self.s.over, Over::Nothing) {
            self.go_to(d, s.at);
        }
    }

    /// Con il secondo filo libero: i modi di fare una diapositiva, e le miniature che si vedono. Dice quando riprovare.
    fn idle(&mut self, t: u64) -> u64 {
        if !self.back.is_free() {
            return u64::MAX;
        }
        let deck = &mut self.deck;
        if let Over::Choose(c) = &mut self.s.over {
            for (i, card) in c.cards.iter_mut().enumerate() {
                let Some(sheet) = card.sheet.take_if(|s| s.is_stale()) else { continue };
                let needs = card.scene.photos(sheet.scale);
                if self.gallery.want(&needs, |n| deck.photo(n)) {
                    self.back.start(sheet, &card.scene, &self.s.faces, self.gallery.prints(&needs), Choice { hints: true, without: None });
                    self.back_for = For::Card(i);
                } else {
                    card.sheet = Some(sheet);
                }
                break;
            }
            return u64::MAX;
        }
        if !matches!(self.s.over, Over::Nothing) || self.s.bottom != Bottom::Nothing || self.drag.as_ref().is_some_and(|g| g.live) {
            return u64::MAX;
        }
        let old = |i: &usize| self.s.thumb(*i).is_none_or(|t| t.stamp != self.s.stamps[*i]);
        let Some(i) = self.s.seen_thumbs().find(old) else {
            self.soon = None;
            return u64::MAX;
        };
        if i == self.s.at && t < self.edited_at + CALM_US {
            return self.edited_at + CALM_US;
        }
        let stamp = self.s.stamps[i];
        if self.soon.as_ref().is_none_or(|s| s.0 != stamp) {
            let scene = match &self.s.scene {
                Some(s) if i == self.s.at => s.clone(),
                _ => Arc::new(deck.scene(&self.s.faces, i, false)),
            };
            self.soon = Some((stamp, scene));
        }
        let Some((_, scene)) = &self.soon else { return u64::MAX };
        let sheet = Sheet::new(deck.size, (THUMB, 200));
        let needs = scene.photos(sheet.scale);
        if self.gallery.want(&needs, |n| deck.photo(n)) {
            self.back.start(sheet, scene, &self.s.faces, self.gallery.prints(&needs), Choice { hints: false, without: None });
            self.back_for = For::Thumb(stamp, i);
        }
        u64::MAX
    }

    /// Ritira ciò che ha fatto il secondo filo.
    fn collect(&mut self, d: &mut Desk) {
        if let Some(n) = self.gallery.tick() {
            if self.needs.iter().any(|x| x.0 == n) {
                self.s.prints = self.gallery.prints(&self.needs);
                self.s.sheet.spoil(None);
            }
            if let Over::Show(s) = &mut self.s.over {
                s.arrived();
            }
        }
        let Some(sheet) = self.back.tick() else { return };
        match (&self.back_for, &mut self.s.over) {
            (For::Show, Over::Show(s)) => s.take(sheet),
            (For::Card(i), Over::Choose(c)) => {
                if let Some(c) = c.cards.get_mut(*i) {
                    c.sheet = Some(sheet);
                    d.redraw();
                }
            }
            (For::Thumb(stamp, index), _) => {
                let (stamp, index) = (*stamp, *index);
                self.s.thumbs.retain(|t| t.index != index && t.stamp != stamp);
                if self.s.thumbs.len() >= THUMBS {
                    self.s.thumbs.remove(0);
                }
                self.s.thumbs.push(Thumb { stamp, index, sheet });
                d.dirty.mark(STRIP);
            }
            _ => {}
        }
    }
}

impl Paper for Page {
    type Pane = Sight;
    const TITLE: &'static str = "Rusty-Pr3z";
    const NEW: (&'static str, &'static str) = ("Nuova", "New");
    const ENDING: &'static str = ".pptx";
    const MOST: usize = 6 << 20;

    fn blank(d: &mut Desk) -> Self {
        let deck = Deck::open(blank(false)).unwrap_or_else(|_| unreachable!("la scriviamo noi"));
        Self::with(d, deck)
    }

    fn open(d: &mut Desk, bytes: Vec<u8>) -> Result<Self, &'static str> {
        let old = bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]);
        let deck = Deck::open(bytes).map_err(|e| match e {
            _ if old => Word::Old,
            Trouble::Locked => Word::Locked,
            Trouble::Big => Word::Big,
            Trouble::Not | Trouble::Old | Trouble::Unknown => Word::NotOne,
            Trouble::Broken => Word::Broken,
        });
        deck.map(|x| Self::with(d, x)).map_err(|w| w.get(d.lang))
    }

    fn save(&mut self) -> Vec<u8> {
        // Il file da leggere e quello da scrivere stanno in memoria insieme: se sono grandi le immagini fanno posto.
        if self.deck.weight() > 3 << 20 {
            self.gallery.clear();
        }
        self.deck.save()
    }

    fn edits(&self) -> u32 {
        self.deck.edits()
    }

    fn copy(&self) -> bool {
        self.deck.template()
    }

    fn name(&self, d: &Desk) -> String {
        let first = self.deck.slide(0).and_then(|s| s.nodes.first()).and_then(|n| Some(self.deck.body(0, 0, n.find("<p:txBody")?)?.text()));
        let name: String = first.unwrap_or_default().chars().map(|c| if c < ' ' { ' ' } else { c }).take(40).collect();
        if name.trim().is_empty() { Word::Untitled.get(d.lang).into() } else { name.trim().into() }
    }

    fn place(&self) -> String {
        format!("{}", self.at())
    }

    fn go(&mut self, d: &mut Desk, place: &str) {
        if let Ok(i) = place.parse() {
            self.go_to(d, i);
        }
    }

    fn touch(&mut self, d: &mut Desk, g: Gesture, t: u64) -> Act {
        if self.touch_over(d, g, t) {
            return Act::Nothing;
        }
        // Un pomello del testo preso non lascia niente agli altri.
        if let Some(p) = &self.pull {
            match g {
                Gesture::Move { x, y } => {
                    let (still, at) = (p.still, self.s.to_slide(x + p.off.0, y + p.off.1));
                    let to = self.spot().and_then(|(scene, spot)| {
                        let (flow, to) = scene.text(spot);
                        let [x, y] = to.back()?.at(at);
                        Some(flow.hit(x, y))
                    });
                    match (to, still) {
                        (Some(to), None) => self.choose(d, to, to),
                        (Some(to), Some(s)) if s != to => self.choose(d, s.min(to), s.max(to)),
                        _ => {}
                    }
                }
                _ => {
                    self.pull = None;
                    if self.edit.is_some_and(|e| e.a != e.b) {
                        self.offer(d);
                    }
                }
            }
            return Act::Nothing;
        }
        if let (Gesture::Move { x, y }, true) = (g, self.drag.is_some()) {
            self.drag_to(d, x, y);
            if self.drag.as_ref().is_some_and(|g| g.live) {
                self.feel.stop();
                return Act::Nothing;
            }
        }
        if g == Gesture::Up && self.drop_it(d) {
            return Act::Nothing;
        }
        let mut hit = None;
        for (t, _, b) in &mut self.s.tools {
            if b.touch(g, &mut d.dirty) {
                hit = Some(*t);
            }
        }
        if let Some(tool) = hit {
            return self.tool(d, tool, t);
        }
        match self.s.bottom {
            Bottom::Keys => {
                if let Some(e) = self.s.keyboard.touch(g, t, &mut d.dirty) {
                    self.key(d, e);
                }
            }
            Bottom::Panel => {
                if let Some(w) = self.s.panel.touch(g, &mut d.dirty) {
                    self.wish(d, w);
                }
            }
            Bottom::Nothing => match self.s.strip.touch(g, STRIP, t) {
                Felt::Moved => d.dirty.mark(STRIP),
                Felt::Tap { y, .. } => {
                    let i = ((y - STRIP.y + self.s.strip.y) / self.s.pitch()) as usize;
                    if i < self.deck.len() {
                        if i != self.at() { self.go_to(d, i) } else { self.slide_menu(d) }
                    }
                }
                Felt::Nothing => {}
            },
        }
        let mut done = None;
        let mut over = false;
        for (w, b) in &mut self.s.dos {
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
        let stage = self.s.stage();
        if let Gesture::Down { x, y } = g {
            if stage.contains(x, y) {
                let corner = self.s.corner();
                let scale = self.s.sheet.scale;
                let screen = |p: P| ((p[0] * scale) as i32 + corner.0, (p[1] * scale) as i32 + corner.1);
                let far = |p: P| rusty_math::hypotf((screen(p).0 - x) as f32, (screen(p).1 - y) as f32);
                let knob = self.handles().into_iter().filter(|h| far(h.0) < 30.0).min_by(|a, b| far(a.0).total_cmp(&far(b.0)));
                if let (Some((p, last)), Some(e)) = (knob, self.edit) {
                    let k = screen(p);
                    // Si mira alla riga, che sta sopra al pomello.
                    self.pull = Some(Pull { still: (e.a != e.b).then_some(if last { e.a } else { e.b }), off: (k.0 - x, k.1 - y - 24) });
                    self.s.dos.clear();
                    return Act::Nothing;
                }
                self.drag = self.grab_at(x, y);
            }
        }
        let felt = if self.s.bottom == Bottom::Nothing { self.feel.touch(g, stage, t) } else { self.s.scroll.touch(g, stage, t) };
        match felt {
            Felt::Moved => {
                self.stale = true;
                d.dirty.mark(stage);
            }
            Felt::Tap { x, y, twice } => self.tap(d, (x, y), twice),
            Felt::Nothing => {}
        }
        Act::Nothing
    }

    fn typing(&self) -> bool {
        self.s.bottom == Bottom::Keys && matches!(self.s.over, Over::Nothing)
    }

    fn tick(&mut self, d: &mut Desk, t: u64) -> u64 {
        let mut next = u64::MAX;
        self.collect(d);
        if let Some(got) = files::poll(&mut self.photo) {
            match got {
                Ok(data) => self.put_photo(d, data),
                Err(e) => self.say(d, if e == Error::Full { Word::Heavy } else { Word::NoPhoto }.get(d.lang)),
            }
        }
        if let Some((until, _)) = &self.s.note {
            if t >= *until {
                self.s.note = None;
                d.redraw();
            } else {
                next = next.min(*until);
            }
        }
        match &mut self.s.over {
            Over::Show(s) => {
                self.back_for = For::Show;
                return match s.tick(d, &mut self.deck, &self.s.faces, &mut self.gallery, &mut self.back, t) {
                    Some(n) => n,
                    None => {
                        self.leave_show(d);
                        t
                    }
                };
            }
            Over::Pick(s) => return self.pick.as_mut().map_or(next, |p| p.tick(d, s, t)),
            Over::Choose(c) => {
                if c.slide.tick(t) {
                    d.redraw();
                }
                if c.slide.gliding() {
                    next = t + 8_000;
                }
                return next.min(self.idle(t));
            }
            Over::Nothing => {}
        }
        if self.s.bottom == Bottom::Keys {
            if let Some(e) = self.s.keyboard.tick(t) {
                self.key(d, e);
            }
            next = next.min(self.s.keyboard.repeats_at().unwrap_or(u64::MAX));
        }
        if self.s.strip.tick(t) {
            d.dirty.mark(STRIP);
        }
        if self.s.scroll.tick(t) {
            self.stale = true;
            d.dirty.mark(self.s.stage());
        }
        // Tenere premuto: la diapositiva, o la parola.
        if let Some((_, y)) = self.s.strip.held(t) {
            let i = ((y - STRIP.y + self.s.strip.y) / self.s.pitch()) as usize;
            if i < self.deck.len() {
                if i != self.at() {
                    self.go_to(d, i);
                }
                self.slide_menu(d);
            }
        }
        if let Some((x, y)) = self.s.scroll.held(t) {
            self.tap(d, (x, y), true);
        }
        self.settle(d);
        next = next.min(self.idle(t));
        if self.s.strip.gliding() || self.s.scroll.gliding() {
            next = t + 8_000;
        }
        [self.s.strip.hold_at(), self.s.scroll.hold_at()].into_iter().flatten().fold(next, u64::min)
    }

    fn pane(&self) -> &Sight {
        &self.s
    }

    fn told(&mut self, d: &mut Desk, what: &str) {
        self.say(d, what);
    }
}

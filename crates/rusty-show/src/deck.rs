//! Una presentazione: le sue diapositive, come sono fatte, e come si cambiano.
//!
//! Di una diapositiva si tiene l'XML, un pezzo per oggetto: è lui la verità, e il disegno se ne ricava. Cambiare vuol dire
//! riscrivere un pezzo, e ciò che non conosciamo resta dov'era. Annullare vuol dire riprendere l'elenco di prima: i pezzi
//! che non sono cambiati sono gli stessi, e non costano niente.

use crate::{
    body::Body,
    color::{Map, Palette, Rgba, Theme},
    look::EMU,
    node::{Node, nodes, place},
    patch::{attribute, child, rebuild, swap},
    scene::{Ink, Scene, Under},
    stage::{Filled, Frame, Holder, Shelf, Source, Space, Stage},
};
use alloc::{borrow::ToOwned, collections::BTreeSet, format, string::String, sync::Arc, vec, vec::Vec};
use rusty_type::faces::Faces;
use rusty_zip::{
    Archive, Packer, Trouble,
    parts::{self, Link, append, links, links_of, without},
};

/// Quanto può essere grande una parte di testo.
const MOST: usize = 8 << 20;
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const FILLS: &[&str] = &["noFill", "solidFill", "gradFill", "blipFill", "pattFill", "grpFill"];
/// Quante volte si torna indietro.
const STEPS: usize = 60;

#[derive(Clone)]
pub struct Slide {
    /// La parte da cui viene, se c'è nel file.
    part: Option<String>,
    id: u32,
    layout: usize,
    head: String,
    pub nodes: Vec<Arc<str>>,
    tail: String,
    rels: String,
    links: Vec<Link>,
    changed: bool,
    /// Cambia a ogni modifica, e non si ripete.
    pub stamp: u32,
}

/// Un modo di fare una diapositiva: dove vanno il titolo e il resto.
pub struct Layout {
    pub name: String,
    master: usize,
    map: Option<Map>,
    xml: String,
    part: String,
    links: Vec<Link>,
    holders: Vec<Holder>,
    /// Si vedono anche gli oggetti del modello.
    all: bool,
    under: Option<Arc<Under>>,
}

struct Master {
    theme: Theme,
    theme_links: Vec<Link>,
    map: Map,
    styles: [String; 3],
    xml: String,
    links: Vec<Link>,
    holders: Vec<Holder>,
}

/// Una parte che nel file non c'era.
struct Extra {
    part: String,
    data: Data,
    rels: String,
    links: Vec<Link>,
    /// Che cos'è, se non lo dice già la fine del nome.
    kind: String,
}

enum Data {
    /// Un'immagine aggiunta.
    Own(Arc<[u8]>),
    /// Come un'altra del file.
    Like(String),
}

/// Le parti che due diapositive possono usare insieme. Le altre (grafici, schemi) sono di una sola: PowerPoint non apre un
/// documento in cui sono in comune.
fn shared(kind: &str) -> bool {
    matches!(kind, "slideLayout" | "image" | "media" | "video" | "audio" | "slide" | "hyperlink")
}

/// Le diapositive in un momento.
type Moment = Vec<Arc<Slide>>;

pub struct Deck {
    archive: Archive,
    /// La parte principale, il suo testo e i suoi collegamenti.
    main: String,
    xml: String,
    links: Vec<Link>,
    pub size: [f32; 2],
    defaults: String,
    tables: String,
    masters: Vec<Master>,
    layouts: Vec<Layout>,
    slides: Moment,
    shelf: Shelf,
    /// Le parti aggiunte.
    extra: Vec<Extra>,
    past: Vec<Moment>,
    future: Vec<Moment>,
    /// Che cosa si stava facendo: se si va avanti a farlo è tutto un passo.
    doing: u64,
    first: i32,
    /// Quante modifiche, in tutto.
    edits: u32,
}

fn holders(xml: &str) -> Vec<Holder> {
    let tree = Node::first(xml).and_then(|m| m.deep(&["cSld", "spTree"]));
    let read = |n: Node| {
        let ph = n.kids().next()?.deep(&["nvPr", "ph"])?;
        Some(Holder { kind: ph.tag.get("type").map_or("obj".to_owned(), |t| t.into_owned()), index: ph.number("idx"), raw: n.raw.to_owned() })
    };
    tree.into_iter().flat_map(|t| t.kids()).filter(|k| matches!(k.name(), "sp" | "pic")).filter_map(read).collect()
}

fn held(n: &Node) -> bool {
    n.kids().next().is_some_and(|nv| nv.deep(&["nvPr", "ph"]).is_some())
}

impl Slide {
    fn read(xml: &str, part: Option<String>, id: u32, layout: usize, rels: String, links: Vec<Link>) -> Option<Self> {
        let tree = Node::first(xml)?.deep(&["cSld", "spTree"])?;
        let start = place(xml, tree.inner);
        let (mut from, mut to) = (start.start, None);
        let mut nodes = Vec::new();
        for k in tree.kids() {
            let r = k.place(xml);
            match k.name() {
                "nvGrpSpPr" | "grpSpPr" => from = r.end,
                "extLst" => {}
                _ => {
                    nodes.push(Arc::from(k.raw));
                    to = Some(r.end);
                }
            }
        }
        Some(Self { part, id, layout, head: xml[..from].to_owned(), nodes, tail: xml[to.unwrap_or(from)..].to_owned(), rels, links, changed: false, stamp: id })
    }

    fn write(&self) -> String {
        let mut out = String::with_capacity(self.head.len() + self.tail.len() + self.nodes.iter().map(|n| n.len()).sum::<usize>());
        out.push_str(&self.head);
        self.nodes.iter().for_each(|n| out.push_str(n));
        out.push_str(&self.tail);
        out
    }

    /// Tutta, ma senza oggetti: per leggere ciò che sta fuori.
    fn shell(&self) -> String {
        [self.head.as_str(), &self.tail].concat()
    }

    /// Ciò che manca perché un oggetto scritto da noi si capisca.
    fn spaces(&self) -> String {
        [("p", P), ("a", A), ("r", R)].iter().filter(|(k, _)| !self.head.contains(&format!("xmlns:{k}="))).map(|(k, v)| format!(" xmlns:{k}=\"{v}\"")).collect()
    }

    fn next_id(&self) -> u32 {
        let ids = self.nodes.iter().flat_map(|n| n.split("cNvPr ").skip(1)).filter_map(|t| t.split("id=\"").nth(1)?.split('"').next()?.parse::<u32>().ok());
        ids.max().unwrap_or(1).min(u32::MAX / 2) + 1
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    /// Si può colorare, e ci si può scrivere.
    Shape,
    Line,
    Photo,
    /// È grande quanto le sue righe.
    Table,
    Other,
}

/// Le forme che si possono aggiungere.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Figure {
    Text,
    Rect,
    Round,
    Ellipse,
    Arrow,
    Line,
}

impl Figure {
    fn name(self) -> (&'static str, &'static str) {
        match self {
            Self::Text => ("rect", "Testo"),
            Self::Rect => ("rect", "Rettangolo"),
            Self::Round => ("roundRect", "Rettangolo tondo"),
            Self::Ellipse => ("ellipse", "Cerchio"),
            Self::Arrow => ("rightArrow", "Freccia"),
            Self::Line => ("line", "Linea"),
        }
    }
}

impl Deck {
    pub fn open(data: Vec<u8>) -> Result<Self, Trouble> {
        let archive = Archive::open(data)?;
        let text = |part: &str| archive.text(part, MOST).and_then(Result::ok);
        let main = links(&archive, "").into_iter().find(|l| l.kind == "officeDocument").map_or_else(|| "ppt/presentation.xml".to_owned(), |l| l.target);
        let xml = archive.text(&main, MOST).ok_or(Trouble::Not)??;
        let root = Node::first(&xml).filter(|n| n.name() == "presentation").ok_or(Trouble::Not)?;
        let all = links(&archive, &main);
        let size = root.kid("sldSz").map_or([720.0, 540.0], |s| [s.number("cx").unwrap_or(9_144_000) as f32 / EMU, s.number("cy").unwrap_or(6_858_000) as f32 / EMU].map(|v| v.clamp(72.0, 4032.0)));
        let find = |id: &str| all.iter().find(|l| l.id == id).map(|l| l.target.clone());

        let (mut masters, mut layouts): (Vec<Master>, Vec<Layout>) = (Vec::new(), Vec::new());
        for m in root.kid("sldMasterIdLst").into_iter().flat_map(|l| l.kids()) {
            let Some(part) = m.tag.attributes().find(|a| a.0.contains(':') && a.0.ends_with("id")).and_then(|a| find(a.1)) else { continue };
            let Some(mx) = text(&part) else { continue };
            let ml = links(&archive, &part);
            let theme = ml.iter().find(|l| l.kind == "theme").map(|l| l.target.clone()).unwrap_or_default();
            let Some(top) = Node::first(&mx) else { continue };
            let style = |name: &str| top.deep(&["txStyles", name]).map_or(String::new(), |n| n.raw.to_owned());
            let (map, styles) = (top.kid("clrMap").map(|c| Map::read(&c)).unwrap_or_default(), [style("titleStyle"), style("bodyStyle"), style("otherStyle")]);
            for l in ml.iter().filter(|l| l.kind == "slideLayout") {
                let Some(lx) = text(&l.target) else { continue };
                let Some(top) = Node::first(&lx) else { continue };
                let name = top.kid("cSld").and_then(|c| c.tag.get("name")).map_or(String::new(), |n| n.into_owned());
                let map = top.deep(&["clrMapOvr", "overrideClrMapping"]).map(|c| Map::read(&c));
                let shows = top.flag("showMasterSp").unwrap_or(true);
                layouts.push(Layout { name, master: masters.len(), map, part: l.target.clone(), links: links(&archive, &l.target), holders: holders(&lx), all: shows, under: None, xml: lx });
            }
            let holders = holders(&mx);
            masters.push(Master { theme: Theme::read(&text(&theme).unwrap_or_default()), theme_links: links(&archive, &theme), map, styles, links: ml, holders, xml: mx });
        }
        if layouts.is_empty() {
            return Err(Trouble::Broken);
        }
        let mut slides = Vec::new();
        for s in root.kid("sldIdLst").into_iter().flat_map(|l| l.kids()) {
            let Some(part) = s.tag.attributes().find(|a| a.0.contains(':') && a.0.ends_with("id")).and_then(|a| find(a.1)) else { continue };
            let Some(sx) = text(&part) else { continue };
            let sl = links(&archive, &part);
            let layout = sl.iter().find(|l| l.kind == "slideLayout").and_then(|l| layouts.iter().position(|k| k.part == l.target)).unwrap_or(0);
            let rels = text(&links_of(&part)).unwrap_or_default();
            if let Some(mut s) = Slide::read(&sx, Some(part), s.number("id").unwrap_or(0).max(0) as u32, layout, rels, sl) {
                s.stamp = slides.len() as u32;
                slides.push(Arc::new(s));
            }
        }
        let defaults = root.kid("defaultTextStyle").map_or(String::new(), |n| n.raw.to_owned());
        let tables = all.iter().find(|l| l.kind == "tableStyles").and_then(|l| text(&l.target)).unwrap_or_default();
        let first = root.number("firstSlideNum").unwrap_or(1);
        Ok(Self { main, size, defaults, tables, masters, layouts, slides, first, links: all, xml, archive, shelf: Shelf::default(), extra: Vec::new(), past: Vec::new(), future: Vec::new(), doing: 0, edits: 0 })
    }

    /// Viene da un modello, che non si riscrive.
    pub fn template(&self) -> bool {
        self.archive.text("[Content_Types].xml", MOST).and_then(Result::ok).is_some_and(|t| t.contains(".template.main+xml"))
    }

    pub fn len(&self) -> usize {
        self.slides.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slides.is_empty()
    }

    /// Una diapositiva, e se è ancora quella di prima: lo è se è lo stesso [`Arc`].
    pub fn slide(&self, i: usize) -> Option<&Arc<Slide>> {
        self.slides.get(i)
    }

    /// I modi di fare una diapositiva come `i`, con il loro numero.
    pub fn layouts(&self, i: usize) -> impl Iterator<Item = (usize, &Layout)> {
        let master = self.slides.get(i).map_or(0, |s| self.layouts[s.layout].master);
        self.layouts.iter().enumerate().filter(move |l| l.1.master == master)
    }

    /// I byte di un'immagine.
    pub fn photo(&self, n: u32) -> Option<Vec<u8>> {
        let part = self.shelf.part(n)?;
        self.bytes(&part)
    }

    fn bytes(&self, part: &str) -> Option<Vec<u8>> {
        match self.extra.iter().find(|e| e.part == part).map(|e| &e.data) {
            Some(Data::Own(b)) => Some(b.to_vec()),
            Some(Data::Like(p)) => self.archive.read(p, MOST)?.ok(),
            None => self.archive.read(part, MOST)?.ok(),
        }
    }

    /// Un nome che non ha nessuno, come `base1.ext`.
    fn fresh(&self, base: &str, end: &str) -> String {
        (1..).map(|n| format!("{base}{n}.{end}")).find(|p| !self.archive.has(p) && !self.extra.iter().any(|e| e.part == *p)).expect("i numeri non finiscono")
    }

    fn source<'a>(&'a self, faces: &'a Faces, layout: usize, map: Option<Map>, links: &'a [Link], page: &'a str, edit: bool) -> Source<'a> {
        let l = &self.layouts[layout];
        let m = &self.masters[l.master];
        Source {
            faces,
            archive: &self.archive,
            shelf: &self.shelf,
            theme: &m.theme,
            theme_links: &m.theme_links,
            map: map.or(l.map).unwrap_or(m.map),
            links,
            layout: &l.holders,
            master: &m.holders,
            styles: [&m.styles[0], &m.styles[1], &m.styles[2]],
            defaults: &self.defaults,
            tables: &self.tables,
            page,
            edit,
        }
    }

    /// Il fondo scritto in una parte, se c'è.
    fn back(&self, src: Source, xml: &str) -> Option<Ink> {
        let bg = Node::first(xml)?.deep(&["cSld", "bg"])?;
        let stage = Stage::new(src);
        let k = bg.kids().next()?;
        match k.name() {
            "bgPr" => match stage.fill_of(&k, self.size, None, None) {
                Filled::Some(i) => Some(i),
                _ => None,
            },
            _ => stage.numbered(&k, self.size),
        }
    }

    /// Ciò che sta sotto alle diapositive fatte in un modo.
    fn under(&self, faces: &Faces, layout: usize, map: Option<Map>, bare: bool) -> Under {
        let l = &self.layouts[layout];
        let m = &self.masters[l.master];
        let from = |links| self.source(faces, layout, map, links, "", false);
        let back = self.back(from(&l.links), &l.xml).or_else(|| self.back(from(&m.links), &m.xml));
        let mut marks = Vec::new();
        for (xml, links) in [(&m.xml, &m.links), (&l.xml, &l.links)] {
            if bare || (core::ptr::eq(xml, &m.xml) && !l.all) {
                continue;
            }
            let mut stage = Stage::new(from(links));
            for k in Node::first(xml).and_then(|n| n.deep(&["cSld", "spTree"])).into_iter().flat_map(|t| t.kids()).filter(|k| !held(k)) {
                stage.object(&k, &Space::SLIDE, None);
            }
            marks.append(&mut stage.marks);
        }
        Under { back: back.unwrap_or(Ink::Flat([255; 4])), marks }
    }

    /// Una diapositiva pronta da disegnare. `edit`: ci si lavora, e si vedono anche i posti vuoti.
    pub fn scene(&mut self, faces: &Faces, i: usize, edit: bool) -> Scene {
        let s = self.slides[i].clone();
        let shell = s.shell();
        let root = Node::first(&shell);
        let map = root.and_then(|r| r.deep(&["clrMapOvr", "overrideClrMapping"])).map(|c| Map::read(&c));
        let bare = root.and_then(|r| r.flag("showMasterSp")) == Some(false);
        let under = match (&self.layouts[s.layout].under, map.is_some() || bare) {
            (Some(u), false) => u.clone(),
            (_, own) => {
                let u = Arc::new(self.under(faces, s.layout, map, bare));
                if !own {
                    self.layouts[s.layout].under = Some(u.clone());
                }
                u
            }
        };
        let page = format!("{}", self.first + i as i32);
        let src = self.source(faces, s.layout, map, &s.links, &page, edit);
        let back = self.back(src, &shell);
        let mut stage = Stage::new(src);
        let (mut ranges, mut things) = (Vec::new(), Vec::new());
        for (n, raw) in s.nodes.iter().enumerate() {
            let from = stage.marks.len();
            (stage.node, stage.whole) = (n, raw);
            let thing = Node::first(raw).and_then(|k| stage.object(&k, &Space::SLIDE, None));
            ranges.push(from..stage.marks.len());
            let placed = !raw.contains(":AlternateContent");
            things.push(thing.map_or(crate::scene::Thing { to: rusty_pen::Move::STILL, size: [-1e6; 2], placed: false }, |t| crate::scene::Thing { placed: t.placed && placed, ..t }));
        }
        Scene { size: self.size, under, back, marks: stage.marks, nodes: ranges, things, spots: stage.spots }
    }

    /// I colori che si propongono: quelli del tema, come sono in questa diapositiva. Ognuno con il suo XML.
    pub fn colors(&self, i: usize) -> Vec<(Rgba, String)> {
        let Some(s) = self.slides.get(i) else { return Vec::new() };
        let l = &self.layouts[s.layout];
        let m = &self.masters[l.master];
        let pal = Palette { theme: &m.theme, map: l.map.unwrap_or(m.map), own: None };
        ["tx1", "bg1", "tx2", "bg2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6"]
            .iter()
            .filter_map(|n| {
                let xml = format!("<a:schemeClr val=\"{n}\"/>");
                Some((pal.color(&Node::first(&xml)?)?, xml))
            })
            .collect()
    }

    // ── Cambiare ─────────────────────────────────────────────────────────────────────────────────────────────────────

    /// Si sta per cambiare qualcosa. `doing` uguale a prima, e non zero: fa parte dello stesso passo.
    pub fn begin(&mut self, doing: u64) {
        if doing == 0 || doing != self.doing {
            if self.past.len() == STEPS {
                self.past.remove(0);
            }
            self.past.push(self.slides.clone());
        }
        self.doing = doing;
        self.edits += 1;
        self.future.clear();
    }

    /// Il prossimo cambiamento è un passo nuovo.
    pub fn pause(&mut self) {
        self.doing = 0;
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    /// Torna indietro, e dice la prima diapositiva che è cambiata.
    pub fn undo(&mut self) -> Option<usize> {
        let before = self.past.pop()?;
        let now = core::mem::replace(&mut self.slides, before);
        self.doing = 0;
        self.edits += 1;
        let at = self.differs(&now);
        self.future.push(now);
        Some(at)
    }

    pub fn redo(&mut self) -> Option<usize> {
        let after = self.future.pop()?;
        let now = core::mem::replace(&mut self.slides, after);
        self.doing = 0;
        self.edits += 1;
        let at = self.differs(&now);
        self.past.push(now);
        Some(at)
    }

    fn differs(&self, other: &Moment) -> usize {
        let same = self.slides.iter().zip(other).take_while(|(a, b)| Arc::ptr_eq(a, b)).count();
        same.min(self.slides.len().saturating_sub(1))
    }

    fn change(&mut self, i: usize) -> &mut Slide {
        self.edits += 1;
        let stamp = self.stamp();
        let s = Arc::make_mut(&mut self.slides[i]);
        (s.changed, s.stamp) = (true, stamp);
        s
    }

    /// I numeri bassi sono di ciò che c'era nel file.
    fn stamp(&self) -> u32 {
        self.edits | 1 << 31
    }

    /// Cambia a ogni modifica, anche tornando indietro.
    pub fn edits(&self) -> u32 {
        self.edits
    }

    fn set(&mut self, i: usize, node: usize, raw: String) {
        self.change(i).nodes[node] = raw.into();
    }

    /// Il testo che comincia in un byte di un oggetto.
    pub fn body(&self, i: usize, node: usize, at: usize) -> Option<Body> {
        Body::read(Node::first(self.slides.get(i)?.nodes.get(node)?.get(at..)?)?.raw)
    }

    pub fn set_body(&mut self, i: usize, node: usize, at: usize, body: &Body) {
        let raw = self.slides[i].nodes[node].clone();
        if let Some(old) = raw.get(at..).and_then(Node::first) {
            self.set(i, node, swap(&raw, old.raw, &body.write()));
        }
    }

    /// Dopo aver scritto: se il testo deve stare nella sua forma, si segna quanto rimpicciolirlo; se è la forma a seguire il
    /// testo, la si allunga o accorcia.
    pub fn fit(&mut self, faces: &Faces, i: usize, node: usize, at: usize) {
        let s = self.slides[i].clone();
        let raw = s.nodes[node].clone();
        let Some(n) = Node::first(&raw) else { return };
        let mut stage = Stage::new(self.source(faces, s.layout, None, &s.links, "", true));
        (stage.whole, stage.refit) = (&raw, true);
        let thing = stage.object(&n, &Space::SLIDE, None);
        let Some(spot) = stage.spots.iter().find(|p| p.at == at) else { return };
        let crate::scene::What::Text(f) = &stage.marks[spot.mark].what else { return };
        let (scale, high, room) = (f.scale, f.height, spot.rect);
        let Some(props) = raw.get(at..).and_then(Node::first).and_then(|t| t.kid("bodyPr")) else { return };
        let own = props.kid("normAutofit");
        let wanted = rusty_math::roundf(scale * 1000.0) as i32 * 100;
        let said = own.and_then(|a| a.number("fontScale")).unwrap_or(100_000);
        if props.kid("spAutoFit").is_some() && room[0].is_finite() {
            let inset = |name: &str| props.number(name).map_or(3.6, |v| v as f32 / EMU);
            let new = high + inset("tIns") + inset("bIns");
            if let Some(mut f) = self.frame(faces, i, node).filter(|f| thing.is_some() && (f.size[1] - new).abs() > 0.1) {
                f.size[1] = new;
                self.set_frame(i, node, f);
            }
        } else if wanted != said {
            let new = if wanted >= 100_000 { "<a:normAutofit/>".to_owned() } else { format!("<a:normAutofit fontScale=\"{wanted}\"/>") };
            let new = child(props.raw, &["normAutofit", "noAutofit", "spAutoFit"], &new, &["prstTxWarp"]);
            self.set(i, node, swap(&raw, props.raw, &new));
        }
    }

    /// Una forma in cui si può scrivere anche se non ha ancora un testo. Dice se c'è voluto un cambiamento.
    pub fn open_text(&mut self, i: usize, node: usize) -> bool {
        let raw = self.slides[i].nodes[node].clone();
        let Some(n) = Node::first(&raw).filter(|n| n.name() == "sp" && n.kid("txBody").is_none()) else { return false };
        let text = "<p:txBody><a:bodyPr rtlCol=\"0\" anchor=\"ctr\"/><a:lstStyle/><a:p><a:pPr algn=\"ctr\"/></a:p></p:txBody>";
        self.begin(0);
        self.set(i, node, child(n.raw, &[], text, &["spPr", "style"]));
        true
    }

    /// Dov'è un oggetto, secondo lui o secondo la disposizione.
    pub fn frame(&self, faces: &Faces, i: usize, node: usize) -> Option<Frame> {
        let s = self.slides.get(i)?;
        let raw = s.nodes.get(node)?;
        let n = Node::first(raw)?;
        let own = match n.name() {
            "graphicFrame" => n.kid("xfrm"),
            "grpSp" => n.deep(&["grpSpPr", "xfrm"]),
            _ => n.deep(&["spPr", "xfrm"]),
        };
        if let Some(f) = own.as_ref().and_then(Frame::read) {
            return Some(f);
        }
        let src = self.source(faces, s.layout, None, &s.links, "", false);
        Stage::new(src).inherited(&n)
    }

    pub fn set_frame(&mut self, i: usize, node: usize, f: Frame) {
        let raw = self.slides[i].nodes[node].clone();
        let Some(n) = Node::first(&raw) else { return };
        let emu = |v: f32| rusty_math::roundf(v * EMU) as i64;
        let place = format!("<a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/>", emu(f.off[0]), emu(f.off[1]), emu(f.size[0]).max(0), emu(f.size[1]).max(0));
        let dress = |x: &str| {
            let x = child(x, &["off", "ext"], &place, &[]);
            let turn = rusty_math::roundf(f.turn * 60_000.0) as i32;
            let x = attribute(&x, "rot", (turn != 0).then(|| format!("{turn}")).as_deref());
            let x = attribute(&x, "flipH", f.flip[0].then_some("1"));
            attribute(&x, "flipV", f.flip[1].then_some("1"))
        };
        let holder = match n.name() {
            "graphicFrame" => {
                let Some(x) = n.kid("xfrm") else { return };
                return self.set(i, node, swap(&raw, x.raw, &dress(x.raw)));
            }
            "grpSp" => n.kid("grpSpPr"),
            _ => n.kid("spPr"),
        };
        let Some(h) = holder else { return };
        let x = h.kid("xfrm").map_or_else(|| dress("<a:xfrm/>"), |x| dress(x.raw));
        self.set(i, node, swap(&raw, h.raw, &child(h.raw, &["xfrm"], &x, &[])));
    }

    /// Dà un colore al fondo di una forma, o glielo toglie.
    pub fn set_fill(&mut self, i: usize, node: usize, color: Option<&str>) {
        let new = color.map_or("<a:noFill/>".to_owned(), |c| format!("<a:solidFill>{c}</a:solidFill>"));
        self.redress(i, node, |h| child(h, FILLS, &new, &["xfrm", "custGeom", "prstGeom"]));
    }

    /// Dà un colore al bordo, o lo toglie.
    pub fn set_line(&mut self, i: usize, node: usize, color: Option<&str>) {
        let new = color.map_or("<a:noFill/>".to_owned(), |c| format!("<a:solidFill>{c}</a:solidFill>"));
        self.redress(i, node, |h| {
            let old = Node::first(h).and_then(|n| n.kid("ln")).map_or("<a:ln w=\"19050\"/>".to_owned(), |l| l.raw.to_owned());
            let after: Vec<&str> = ["xfrm", "custGeom", "prstGeom"].iter().chain(FILLS).copied().collect();
            child(h, &["ln"], &child(&old, FILLS, &new, &[]), &after)
        });
    }

    fn redress(&mut self, i: usize, node: usize, how: impl Fn(&str) -> String) {
        let raw = self.slides[i].nodes[node].clone();
        if let Some(h) = Node::first(&raw).filter(|n| n.name() != "grpSp").and_then(|n| n.kid("spPr")) {
            self.set(i, node, swap(&raw, h.raw, &how(h.raw)));
        }
    }

    /// Che cos'è un oggetto.
    pub fn sort(&self, i: usize, node: usize) -> Sort {
        let raw = self.slides.get(i).and_then(|s| s.nodes.get(node));
        match raw.and_then(|n| Node::first(n)).map(|n| n.name()) {
            Some("graphicFrame") if raw.is_some_and(|r| r.contains(":tbl>")) => Sort::Table,
            Some("sp") => Sort::Shape,
            Some("cxnSp") => Sort::Line,
            Some("pic") => Sort::Photo,
            _ => Sort::Other,
        }
    }

    /// I colori che una forma si è data, per il fondo e per il bordo: come li scrive [`Deck::colors`], vuoti se non ne vuole.
    pub fn dress(&self, i: usize, node: usize) -> [Option<String>; 2] {
        let raw = self.slides.get(i).and_then(|s| s.nodes.get(node));
        let Some(props) = raw.and_then(|r| Node::first(r)).and_then(|n| n.kid("spPr")) else { return [None, None] };
        let said = |n: Node| match n.kids().find(|k| FILLS.contains(&k.name()))? {
            k if k.name() == "noFill" => Some(String::new()),
            k => k.kids().next().filter(|_| k.name() == "solidFill").map(|c| c.raw.to_owned()),
        };
        [said(props), props.kid("ln").and_then(said)]
    }

    /// Quanti byte sarebbe il file, più o meno.
    pub fn weight(&self) -> usize {
        let own = |e: &Extra| if let Data::Own(d) = &e.data { d.len() } else { 0 };
        self.archive.weight() + self.extra.iter().map(own).sum::<usize>()
    }

    /// Si adatta al suo testo: cresce con quello.
    pub fn grows(&self, i: usize, node: usize) -> bool {
        self.slides.get(i).and_then(|s| s.nodes.get(node)).is_some_and(|n| Node::first(n).is_some_and(|n| n.deep(&["txBody", "bodyPr", "spAutoFit"]).is_some()))
    }

    pub fn remove(&mut self, i: usize, node: usize) {
        self.begin(0);
        self.change(i).nodes.remove(node);
    }

    /// Porta un oggetto sopra o sotto a quello accanto, e dice dov'è finito.
    pub fn lift(&mut self, i: usize, node: usize, up: bool) -> usize {
        let to = if up { (node + 1).min(self.slides[i].nodes.len() - 1) } else { node.saturating_sub(1) };
        if to != node {
            self.begin(0);
            self.change(i).nodes.swap(node, to);
        }
        to
    }

    fn put(&mut self, i: usize, raw: String) -> usize {
        self.begin(0);
        let s = self.change(i);
        s.nodes.push(raw.into());
        s.nodes.len() - 1
    }

    /// Copia un oggetto, un po' più in là.
    pub fn copy(&mut self, faces: &Faces, i: usize, node: usize) -> usize {
        let raw = renumbered(&self.slides[i].nodes[node], self.slides[i].next_id());
        let at = self.put(i, raw);
        if let Some(mut f) = self.frame(faces, i, at) {
            f.off = f.off.map(|v| v + 14.0);
            self.set_frame(i, at, f);
        }
        at
    }

    /// Aggiunge una forma, e dice il suo numero.
    pub fn add(&mut self, i: usize, what: Figure, f: Frame) -> usize {
        let (geom, name) = what.name();
        let s = &self.slides[i];
        let (id, spaces) = (s.next_id(), s.spaces());
        let style = "<p:style><a:lnRef idx=\"0\"><a:schemeClr val=\"accent1\"/></a:lnRef><a:fillRef idx=\"1\"><a:schemeClr val=\"accent1\"/></a:fillRef><a:effectRef idx=\"0\"><a:schemeClr val=\"accent1\"/></a:effectRef><a:fontRef idx=\"minor\"><a:schemeClr val=\"lt1\"/></a:fontRef></p:style>";
        let shape = format!("<a:prstGeom prst=\"{geom}\"><a:avLst/></a:prstGeom>");
        let raw = match what {
            Figure::Line => format!(
                "<p:cxnSp{spaces}><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"{name} {id}\"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr>{shape}\
                 <a:ln w=\"28575\"><a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill></a:ln></p:spPr></p:cxnSp>"
            ),
            Figure::Text => format!(
                "<p:sp{spaces}><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name} {id}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{shape}<a:noFill/></p:spPr>\
                 <p:txBody><a:bodyPr wrap=\"square\" rtlCol=\"0\"><a:spAutoFit/></a:bodyPr><a:lstStyle/><a:p><a:endParaRPr sz=\"2400\"/></a:p></p:txBody></p:sp>"
            ),
            _ => format!(
                "<p:sp{spaces}><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name} {id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{shape}</p:spPr>{style}\
                 <p:txBody><a:bodyPr rtlCol=\"0\" anchor=\"ctr\"/><a:lstStyle/><a:p><a:pPr algn=\"ctr\"/></a:p></p:txBody></p:sp>"
            ),
        };
        let at = self.put(i, raw);
        self.set_frame(i, at, f);
        at
    }

    /// Aggiunge un'immagine. `kind` è `jpeg` o `png`.
    pub fn add_photo(&mut self, i: usize, data: Vec<u8>, kind: &str, f: Frame) -> usize {
        let folder = self.main.rsplit_once('/').map_or("", |p| p.0);
        let part = self.fresh(&parts::path(folder, "media/rusty"), kind);
        self.extra.push(Extra { part: part.clone(), data: Data::Own(data.into()), rels: String::new(), links: Vec::new(), kind: String::new() });
        let s = &self.slides[i];
        let (id, spaces) = (s.next_id(), s.spaces());
        let link = (1..).map(|n| format!("rIdR{n}")).find(|l| !s.links.iter().any(|k| k.id == *l)).expect("i numeri non finiscono");
        let raw = format!(
            "<p:pic{spaces}><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Immagine {id}\"/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr>\
             <p:blipFill><a:blip r:embed=\"{link}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>"
        );
        let at = self.put(i, raw);
        let s = self.change(i);
        s.rels = append(&whole(&s.rels), &format!("<Relationship Id=\"{link}\" Type=\"{R}/image\" Target=\"/{part}\"/>"));
        s.links.push(Link { id: link, kind: "image".into(), target: part, outside: false });
        self.set_frame(i, at, f);
        at
    }

    // ── Le diapositive ───────────────────────────────────────────────────────────────────────────────────────────────

    /// Il modo di fare una diapositiva che viene bene dopo `i`.
    pub fn next_layout(&self, i: usize) -> usize {
        let Some(s) = self.slides.get(i) else { return 0 };
        let titled = |l: &Layout| l.holders.iter().any(|h| h.kind == "ctrTitle");
        if !titled(&self.layouts[s.layout]) {
            return s.layout;
        }
        // Dopo la copertina viene una pagina con titolo e testo.
        let full = |l: &Layout| l.holders.iter().any(|h| h.kind == "title") && l.holders.iter().any(|h| matches!(&*h.kind, "obj" | "body"));
        let usual = |l: &Layout| Node::first(&l.xml).is_some_and(|n| n.is("type", "obj"));
        self.layouts(i).find(|l| usual(l.1)).or_else(|| self.layouts(i).find(|l| full(l.1))).map_or(s.layout, |l| l.0)
    }

    fn empty(&self, layout: usize) -> Slide {
        let l = &self.layouts[layout];
        let mut nodes: Vec<Arc<str>> = Vec::new();
        for h in l.holders.iter().filter(|h| !matches!(&*h.kind, "dt" | "ftr" | "sldNum" | "hdr")) {
            let id = nodes.len() + 2;
            let kind = if h.kind == "obj" { String::new() } else { format!(" type=\"{}\"", h.kind) };
            let index = h.index.map_or(String::new(), |i| format!(" idx=\"{i}\""));
            let name = Node::first(&h.raw).and_then(|n| n.kids().next()?.kid("cNvPr")?.tag.attributes().find(|a| a.0 == "name").map(|a| a.1)).unwrap_or("Testo").to_owned();
            nodes.push(
                format!(
                    "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph{kind}{index}/></p:nvPr></p:nvSpPr><p:spPr/>\
                     <p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody></p:sp>"
                )
                .into(),
            );
        }
        let head = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sld xmlns:a=\"{A}\" xmlns:r=\"{R}\" xmlns:p=\"{P}\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
             <p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>"
        );
        let tail = "</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>".to_owned();
        let rels = append(&whole(""), &format!("<Relationship Id=\"rId1\" Type=\"{R}/slideLayout\" Target=\"/{}\"/>", l.part));
        let links = vec![Link { id: "rId1".into(), kind: "slideLayout".into(), target: l.part.clone(), outside: false }];
        Slide { part: None, id: 0, layout, head, nodes, tail, rels, links, changed: true, stamp: self.stamp() }
    }

    /// Una diapositiva nuova, vuota, al posto `at`.
    pub fn insert(&mut self, at: usize, layout: usize) {
        self.begin(0);
        let s = self.empty(layout);
        self.slides.insert(at, Arc::new(s));
    }

    /// Come sarebbe una diapositiva nuova.
    pub fn sample(&mut self, faces: &Faces, layout: usize) -> Scene {
        let s = self.empty(layout);
        self.slides.push(Arc::new(s));
        let scene = self.scene(faces, self.slides.len() - 1, true);
        self.slides.pop();
        scene
    }

    pub fn duplicate(&mut self, i: usize) {
        let mut s = (*self.slides[i]).clone();
        // Le note e i commenti sono di una diapositiva sola.
        let alone = |kind: &str| matches!(kind, "notesSlide" | "comments");
        s.rels = without(&s.rels, &|t| t.get("Type").is_some_and(|k| alone(k.rsplit('/').next().unwrap_or(""))));
        s.links.retain(|l| !alone(&l.kind));
        (s.rels, s.links) = self.twins(core::mem::take(&mut s.rels), core::mem::take(&mut s.links), 0);
        self.begin(0);
        (s.part, s.id, s.changed, s.stamp) = (None, 0, true, self.stamp());
        self.slides.insert(i + 1, Arc::new(s));
    }

    /// Dei collegamenti, una copia che porta a copie di ciò che non si può avere in comune.
    fn twins(&mut self, mut rels: String, mut links: Vec<Link>, depth: usize) -> (String, Vec<Link>) {
        for l in links.iter_mut().filter(|l| !l.outside && !shared(&l.kind)) {
            let new = self.twin(&l.target, depth);
            let old = rels.clone();
            if let Some(n) = Node::first(&old).into_iter().flat_map(|r| r.kids()).find(|n| n.is("Id", &l.id)) {
                rels = swap(&old, n.raw, &attribute(n.raw, "Target", Some(&format!("/{new}"))));
            }
            l.target = new;
        }
        (rels, links)
    }

    fn twin(&mut self, part: &str, depth: usize) -> String {
        let (old, rels, mut from, kind) = match self.extra.iter().find(|e| e.part == part) {
            Some(e) => (if let Data::Like(p) = &e.data { p.clone() } else { part.to_owned() }, e.rels.clone(), e.links.clone(), e.kind.clone()),
            None => {
                let types = self.archive.text("[Content_Types].xml", MOST).and_then(Result::ok).unwrap_or_default();
                let name = format!("/{part}");
                let kind = Node::first(&types).into_iter().flat_map(|r| r.kids()).find(|n| n.is("PartName", &name)).and_then(|n| n.tag.get("ContentType")).map_or(String::new(), |t| t.into_owned());
                let rels = self.archive.text(&links_of(part), MOST).and_then(Result::ok).unwrap_or_default();
                (part.to_owned(), rels, links(&self.archive, part), kind)
            }
        };
        let (base, end) = part.rsplit_once('.').unwrap_or((part, "bin"));
        let new = self.fresh(base.trim_end_matches(|c: char| c.is_ascii_digit()), end);
        // Il posto si prende subito: ciò che sta sotto non lo deve usare.
        self.extra.push(Extra { part: new.clone(), data: Data::Like(old), rels: String::new(), links: Vec::new(), kind });
        let at = self.extra.len() - 1;
        let mut rels = rels;
        if depth < 4 {
            (rels, from) = self.twins(rels, from, depth + 1);
        }
        (self.extra[at].rels, self.extra[at].links) = (rels, from);
        new
    }

    pub fn delete(&mut self, i: usize) {
        self.begin(0);
        self.slides.remove(i);
    }

    pub fn shift(&mut self, from: usize, to: usize) {
        if from != to && from < self.slides.len() && to < self.slides.len() {
            self.begin(0);
            let s = self.slides.remove(from);
            self.slides.insert(to, s);
        }
    }

    // ── Salvare ──────────────────────────────────────────────────────────────────────────────────────────────────────

    pub fn save(&self) -> Vec<u8> {
        let folder = self.main.rsplit_once('/').map_or("", |p| p.0);
        let ids = |root: &str| {
            let n = Node::first(root).and_then(|r| r.kid("sldIdLst"));
            n.into_iter().flat_map(|l| l.kids()).filter_map(|s| Some((s.number("id")? as u32, s.tag.attributes().find(|a| a.0.contains(':') && a.0.ends_with("id"))?.1.to_owned()))).collect::<Vec<_>>()
        };
        let old = ids(&self.xml);
        let target = |id: &str| self.links.iter().find(|l| l.id == id).map(|l| l.target.as_str());
        let old_parts: Vec<&str> = old.iter().filter_map(|o| target(&o.1)).collect();
        // Ogni diapositiva ha una parte; quelle nuove la prendono adesso.
        let mut names: Vec<String> = Vec::new();
        let mut n = 0;
        for s in &self.slides {
            names.push(s.part.clone().unwrap_or_else(|| {
                loop {
                    n += 1;
                    let p = parts::path(folder, &format!("slides/slide{n}.xml"));
                    if !self.archive.has(&p) {
                        return p;
                    }
                }
            }));
        }
        let moved = names.iter().map(String::as_str).ne(old_parts.iter().copied());
        let gone: BTreeSet<String> = if old_parts.iter().any(|p| !names.iter().any(|n| n == p)) { self.lost(&names) } else { BTreeSet::new() };

        let mut top = old.iter().map(|o| o.0).max().unwrap_or(255).max(255);
        let mut list = String::new();
        let mut fresh = String::new();
        let mut links_new = String::new();
        for (i, (s, part)) in self.slides.iter().zip(&names).enumerate() {
            let (id, link) = match self.links.iter().find(|l| l.target == *part) {
                Some(l) => (s.id, l.id.clone()),
                None => {
                    top += 1;
                    links_new += &format!("<Relationship Id=\"rIdRusty{i}\" Type=\"{R}/slide\" Target=\"{}\"/>", parts::from(folder, part));
                    fresh += &format!("<Override PartName=\"/{part}\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>");
                    (top, format!("rIdRusty{i}"))
                }
            };
            list += &format!("<p:sldId id=\"{id}\" r:id=\"{link}\"/>");
        }
        // Le parti nuove che servono davvero, e quelle che servono a loro.
        let mut used: Vec<&Extra> = self.extra.iter().filter(|e| self.slides.iter().any(|s| s.links.iter().any(|l| l.target == e.part))).collect();
        let mut at = 0;
        while let Some(e) = used.get(at).copied() {
            for x in self.extra.iter().filter(|x| e.links.iter().any(|l| l.target == x.part)) {
                if !used.iter().any(|u| u.part == x.part) {
                    used.push(x);
                }
            }
            at += 1;
        }
        for e in used.iter().filter(|e| !e.kind.is_empty()) {
            fresh += &format!("<Override PartName=\"/{}\" ContentType=\"{}\"/>", e.part, e.kind);
        }

        let mut out = Packer::new();
        let main_rels = links_of(&self.main);
        for name in self.archive.names() {
            let at = name.trim_start_matches('/');
            let text = || self.archive.text(name, MOST).and_then(Result::ok).unwrap_or_default();
            if gone.contains(at) {
                continue;
            }
            if at == "[Content_Types].xml" {
                let mut t = without(&text(), &|t| t.local() == "Override" && t.get("PartName").is_some_and(|p| gone.contains(p.trim_start_matches('/'))));
                let mut first = String::new();
                for kind in ["jpeg", "png"] {
                    let end = format!(".{kind}");
                    if used.iter().any(|e| e.part.ends_with(&end)) && !t.to_ascii_lowercase().contains(&format!("extension=\"{kind}\"")) {
                        first += &format!("<Default Extension=\"{kind}\" ContentType=\"image/{kind}\"/>");
                    }
                }
                // L'ordine è libero, ma tutti mettono prima le estensioni.
                if let Some(root) = Node::first(&t).filter(|_| !first.is_empty()) {
                    t = swap(&t, root.raw, &rebuild(&root, &[&first, root.inner].concat()));
                }
                out.add(name, append(&t, &fresh).replace("template.main+xml", "presentation.main+xml").as_bytes());
            } else if at.eq_ignore_ascii_case(&self.main) && moved {
                out.add(name, self.listed(&list).as_bytes());
            } else if at.eq_ignore_ascii_case(&main_rels) && moved {
                let t = without(&text(), &|t| t.get("Target").is_some_and(|p| gone.contains(&parts::path(folder, &p))));
                out.add(name, append(&t, &links_new).as_bytes());
            } else if let (true, Some(i)) = (at.ends_with(".rels"), names.iter().position(|n| links_of(n) == at)) {
                out.add(name, self.rels(i, &names, &gone).as_bytes());
            } else if let Some(i) = names.iter().position(|n| n == at).filter(|i| self.slides[*i].changed) {
                out.add(name, self.slides[i].write().as_bytes());
            } else if !gone.is_empty() && at.ends_with("viewProps.xml") {
                // Ricorda quali diapositive erano aperte nella struttura.
                out.add(name, without(&text(), &|t| t.local() == "sldLst").as_bytes());
            } else if !gone.is_empty() && at.ends_with("viewProps.xml.rels") {
                out.add(name, without(&text(), &|t| t.local() == "Relationship").as_bytes());
            } else {
                out.copy(&self.archive, name);
            }
        }
        for (i, part) in names.iter().enumerate() {
            if !self.archive.has(part) {
                out.add(part, self.slides[i].write().as_bytes());
            }
            if !self.archive.has(&links_of(part)) && !self.slides[i].rels.is_empty() {
                out.add(&links_of(part), self.rels(i, &names, &gone).as_bytes());
            }
        }
        for e in used {
            if let Some(b) = self.bytes(&e.part) {
                out.add(&e.part, &b);
            }
            if !e.rels.is_empty() {
                out.add(&links_of(&e.part), e.rels.as_bytes());
            }
        }
        out.finish()
    }

    /// Il testo principale, con un altro elenco di diapositive.
    fn listed(&self, list: &str) -> String {
        let Some(root) = Node::first(&self.xml) else { return self.xml.clone() };
        let new = if list.is_empty() { String::new() } else { format!("<p:sldIdLst>{list}</p:sldIdLst>") };
        // Le sezioni e le presentazioni su misura nominano le diapositive una per una.
        let raw = child(root.raw, &["sldIdLst", "custShowLst"], &new, &["sldMasterIdLst", "notesMasterIdLst", "handoutMasterIdLst"]);
        let raw = without(&raw, &|t| t.local() == "ext" && t.get("uri").is_some_and(|u| u.eq_ignore_ascii_case("{521415D9-36F7-43E2-AB2F-B90AF26B5E84}")));
        let raw = raw.replace("<p:extLst></p:extLst>", "");
        swap(&self.xml, root.raw, &raw)
    }

    /// I collegamenti di una diapositiva. Chi portava a una che non c'è più resta dov'è.
    fn rels(&self, i: usize, names: &[String], gone: &BTreeSet<String>) -> String {
        let (s, folder) = (&self.slides[i], names[i].rsplit_once('/').map_or("", |p| p.0));
        let mut text = s.rels.clone();
        for l in s.links.iter().filter(|l| !l.outside && gone.contains(&l.target)) {
            let old = text.clone();
            let root = Node::first(&old);
            if let Some(n) = root.into_iter().flat_map(|r| r.kids()).find(|n| n.is("Id", &l.id)) {
                text = swap(&old, n.raw, &attribute(n.raw, "Target", Some(&parts::from(folder, &names[i]))));
            }
        }
        text
    }

    /// Le parti che non servono più a nessuno: quelle a cui si arrivava, e adesso no.
    fn lost(&self, names: &[String]) -> BTreeSet<String> {
        let reach = |slides: Option<&[String]>| {
            let mut seen: BTreeSet<String> = BTreeSet::new();
            let mut todo: Vec<String> = vec![String::new()];
            while let Some(part) = todo.pop() {
                let own = slides.and_then(|n| n.iter().position(|n| *n == part));
                let next = match own {
                    Some(i) => self.slides[i].links.clone(),
                    None => links(&self.archive, &part),
                };
                for l in next.into_iter().filter(|l| !l.outside) {
                    // A una diapositiva tolta non porta più nessuno.
                    if slides.is_some_and(|n| l.kind == "slide" && !n.contains(&l.target)) {
                        continue;
                    }
                    if seen.insert(l.target.clone()) {
                        todo.push(l.target);
                    }
                }
            }
            seen.extend(names.iter().filter(|_| slides.is_some()).cloned());
            seen
        };
        let (before, after) = (reach(None), reach(Some(names)));
        let mut gone: BTreeSet<String> = before.difference(&after).cloned().collect();
        let rels: Vec<String> = gone.iter().map(|p| links_of(p)).collect();
        gone.extend(rels);
        gone
    }
}

/// I collegamenti, anche se non ce n'era nessuno.
fn whole(rels: &str) -> String {
    if rels.is_empty() { "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>".to_owned() } else { rels.to_owned() }
}

/// Un oggetto con altri numeri, suoi.
fn renumbered(raw: &str, mut id: u32) -> String {
    fn all<'a>(n: Node<'a>, to: &mut Vec<Node<'a>>) {
        for k in n.kids() {
            if k.name() == "cNvPr" {
                to.push(k);
            } else if k.name().starts_with("nv") || matches!(k.name(), "sp" | "pic" | "grpSp" | "graphicFrame" | "cxnSp") {
                all(k, to);
            }
        }
    }
    let mut found = Vec::new();
    nodes(raw).for_each(|n| all(n, &mut found));
    let (mut out, mut at) = (String::with_capacity(raw.len() + 16), 0);
    for n in found {
        let r = place(raw, n.raw);
        out.push_str(&raw[at..r.start]);
        out.push_str(&attribute(n.raw, "id", Some(&format!("{id}"))));
        (at, id) = (r.end, id + 1);
    }
    out.push_str(&raw[at..]);
    out
}

//! Dall'XML ai segni: si seguono i posti da cui un oggetto prende ciò che non dice (la disposizione, il modello, il tema), si
//! mettono insieme gruppi e rotazioni, e si impagina il testo.

use crate::{
    body::Body,
    color::{Map, Palette, Rgba, Theme},
    flow::{Flow, Looks, Room, flow},
    geom::{self, Form, Outline},
    look::{Align, CharLook, EMU, Kin, ParaLook, face},
    node::{Node, place},
    scene::{Ink, Mark, Print, Ramp, Spot, Stroke, Thing, Tone, Way, What},
};
use alloc::{borrow::ToOwned, string::String, vec, vec::Vec};
use core::cell::RefCell;
use rusty_pen::{Cap, El, Join, Move, P};
use rusty_type::faces::Faces;
use rusty_zip::{Archive, parts::Link};

/// Un posto riservato della disposizione o del modello: un titolo, un testo.
#[derive(Clone, Debug)]
pub struct Holder {
    pub kind: String,
    pub index: Option<i32>,
    pub raw: String,
}

/// Le immagini nominate finora. Il numero di una è il suo posto qui.
#[derive(Default)]
pub struct Shelf(RefCell<Vec<String>>);

impl Shelf {
    pub fn number(&self, part: &str) -> u32 {
        let mut all = self.0.borrow_mut();
        let i = all.iter().position(|p| p == part).unwrap_or_else(|| {
            all.push(part.to_owned());
            all.len() - 1
        });
        i as u32
    }

    pub fn part(&self, n: u32) -> Option<String> {
        self.0.borrow().get(n as usize).cloned()
    }
}

/// Da dove viene ciò che un oggetto non dice.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub faces: &'a Faces,
    pub archive: &'a Archive,
    pub shelf: &'a Shelf,
    pub theme: &'a Theme,
    pub map: Map,
    pub links: &'a [Link],
    /// I fondi pronti possono avere un'immagine, che è del tema.
    pub theme_links: &'a [Link],
    /// I posti della disposizione, e quelli del modello.
    pub layout: &'a [Holder],
    pub master: &'a [Holder],
    /// Gli aspetti del testo del modello: titoli, testi, il resto.
    pub styles: [&'a str; 3],
    /// L'aspetto di ogni testo della presentazione.
    pub defaults: &'a str,
    pub tables: &'a str,
    /// Il numero della diapositiva.
    pub page: &'a str,
    /// Si lavora: si vedono anche i posti vuoti.
    pub edit: bool,
}

/// Dove si disegna: dalle misure in cui sono scritti gli oggetti alla diapositiva. Dentro a un gruppo cambia.
#[derive(Clone, Copy, Debug)]
pub struct Space {
    pub(crate) to: Move,
    scale: [f32; 2],
    turn: f32,
    flipped: bool,
}

impl Space {
    pub const SLIDE: Self = Self { to: Move::STILL, scale: [1.0; 2], turn: 0.0, flipped: false };

    /// La stessa, con l'angolo in un altro punto.
    pub(crate) fn moved(&self, x: f32, y: f32) -> Self {
        Self { to: shift(x, y).then(self.to), ..*self }
    }
}

/// Un riquadro girato.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub off: [f32; 2],
    pub size: [f32; 2],
    pub turn: f32,
    pub flip: [bool; 2],
}

impl Frame {
    /// Da un `<a:xfrm>`.
    pub fn read(n: &Node) -> Option<Self> {
        let pair = |name: &str, x: &str, y: &str| {
            let k = n.kid(name)?;
            Some([k.number(x)? as f32 / EMU, k.number(y)? as f32 / EMU])
        };
        Some(Self { off: pair("off", "x", "y")?, size: pair("ext", "cx", "cy")?, turn: n.number("rot").unwrap_or(0) as f32 / 60_000.0, flip: [n.flag("flipH").unwrap_or(false), n.flag("flipV").unwrap_or(false)] })
    }
}

pub(crate) fn shift(x: f32, y: f32) -> Move {
    Move::from_parts([1.0, 0.0, 0.0, 1.0, x, y])
}

fn turned(deg: f32) -> Move {
    if deg == 0.0 {
        return Move::STILL;
    }
    let (s, c) = (rusty_math::sinf(deg.to_radians()), rusty_math::cosf(deg.to_radians()));
    Move::from_parts([c, s, -s, c, 0.0, 0.0])
}

/// Dove va a finire un riquadro: la forma, il testo (che non si specchia), e quanto è grande davvero.
struct Put {
    shape: Move,
    text: Move,
    size: [f32; 2],
}

fn put(f: &Frame, s: &Space) -> Put {
    let size = [f.size[0] * s.scale[0], f.size[1] * s.scale[1]];
    let c = s.to.at([f.off[0] + f.size[0] / 2.0, f.off[1] + f.size[1] / 2.0]);
    let turn = s.turn + if s.flipped { -f.turn } else { f.turn };
    let middle = shift(-size[0] / 2.0, -size[1] / 2.0);
    let there = turned(turn).then(shift(c[0], c[1]));
    let mirror = Move::from_parts([if f.flip[0] { -1.0 } else { 1.0 }, 0.0, 0.0, if f.flip[1] { -1.0 } else { 1.0 }, 0.0, 0.0]);
    let over = if f.flip[1] { turned(180.0) } else { Move::STILL };
    Put { shape: middle.then(mirror).then(there), text: middle.then(over).then(there), size }
}

/// I tratti di una linea, in larghezze.
fn dashes(name: &str) -> &'static [f32] {
    match name {
        "dot" => &[1.0, 3.0],
        "sysDot" => &[1.0, 1.0],
        "sysDash" => &[3.0, 1.0],
        "dash" => &[4.0, 3.0],
        "lgDash" => &[8.0, 3.0],
        "dashDot" => &[4.0, 3.0, 1.0, 3.0],
        "sysDashDot" => &[3.0, 1.0, 1.0, 1.0],
        "sysDashDotDot" => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        "lgDashDot" => &[8.0, 3.0, 1.0, 3.0],
        "lgDashDotDot" => &[8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
        _ => &[],
    }
}

/// Chi mette insieme i segni.
pub struct Stage<'a> {
    pub src: Source<'a>,
    pub marks: Vec<Mark>,
    pub spots: Vec<Spot>,
    /// L'oggetto che si sta facendo, e tutto il suo XML.
    pub node: usize,
    pub whole: &'a str,
    /// Il testo è cambiato: si rimpicciolisce quanto serve.
    pub refit: bool,
    /// Lo stile del grafico che si sta facendo.
    pub(crate) manner: i32,
}

impl<'a> Stage<'a> {
    pub fn new(src: Source<'a>) -> Self {
        Self { src, marks: Vec::new(), spots: Vec::new(), node: 0, whole: "", refit: false, manner: 2 }
    }

    pub fn palette(&self) -> Palette<'a> {
        Palette { theme: self.src.theme, map: self.src.map, own: None }
    }

    /// Un oggetto qualunque. Dice dov'è.
    pub fn object(&mut self, n: &Node<'a>, space: &Space, group: Option<&Ink>) -> Option<Thing> {
        match n.name() {
            "sp" | "cxnSp" => self.shape(n, space, group),
            "pic" => self.picture(n, space),
            "graphicFrame" => self.frame(n, space),
            "grpSp" => self.group(n, space, group),
            "AlternateContent" => {
                // Ciò che è nuovo si può non conoscere: c'è sempre la versione per chi non lo conosce.
                let known = n.kids().find(|k| k.name() == "Choice" && matches!(k.tag.get("Requires").as_deref(), Some("p14" | "a14"))).filter(|c| c.kids().any(|k| k.name() != "graphicFrame"));
                let inner = known.or_else(|| n.kid("Fallback")).or_else(|| n.kid("Choice"))?;
                let mut first = None;
                for k in inner.kids() {
                    let t = self.object(&k, space, group);
                    first = first.or(t);
                }
                first
            }
            _ => None,
        }
    }

    fn group(&mut self, n: &Node<'a>, space: &Space, group: Option<&Ink>) -> Option<Thing> {
        let props = n.kid("grpSpPr")?;
        let x = props.kid("xfrm");
        let f = x.as_ref().and_then(Frame::read);
        let (inner, thing) = match f {
            Some(f) => {
                let p = put(&f, space);
                let x = x?;
                let pair = |name: &str, a: &str, b: &str| x.kid(name).and_then(|k| Some([k.number(a)? as f32 / EMU, k.number(b)? as f32 / EMU]));
                let (off, ext) = (pair("chOff", "x", "y").unwrap_or(f.off), pair("chExt", "cx", "cy").unwrap_or(f.size));
                let k = |a: f32, b: f32| if b > 0.0 { a / b } else { 1.0 };
                let k = [k(p.size[0], ext[0]), k(p.size[1], ext[1])];
                let to = Move::from_parts([k[0], 0.0, 0.0, k[1], -off[0] * k[0], -off[1] * k[1]]).then(p.shape);
                let flipped = space.flipped ^ f.flip[0] ^ f.flip[1];
                let turn = space.turn + if space.flipped { -f.turn } else { f.turn };
                (Space { to, scale: k, turn, flipped }, Thing { to: p.text, size: p.size, placed: true })
            }
            None => (*space, Thing { to: space.to, size: [0.0; 2], placed: false }),
        };
        let own = self.fill_of(&props, thing.size, None, group);
        let fill = match own {
            Filled::Some(i) => Some(i),
            _ => group.cloned(),
        };
        for k in n.kids() {
            self.object(&k, &inner, fill.as_ref());
        }
        Some(thing)
    }

    /// I posti da cui prende un oggetto, dal più lontano al più vicino: il modello, la disposizione.
    fn holders(&self, ph: &Node) -> (String, Option<&'a Holder>, Option<&'a Holder>) {
        let kind = ph.tag.get("type").map_or("obj".to_owned(), |t| t.into_owned());
        let index = ph.number("idx");
        let base = |k: &str| match k {
            "ctrTitle" => "title",
            "subTitle" | "obj" | "tbl" | "chart" | "pic" | "dgm" | "media" | "clipArt" => "body",
            "title" => "title",
            "dt" => "dt",
            "ftr" => "ftr",
            "sldNum" => "sldNum",
            _ => "body",
        };
        let layout = self.src.layout.iter().find(|h| index.is_some() && h.index == index && (h.kind == kind || base(&h.kind) == base(&kind)));
        let layout = layout.or_else(|| self.src.layout.iter().find(|h| h.kind == kind)).or_else(|| self.src.layout.iter().find(|h| base(&h.kind) == base(&kind) && index.is_none()));
        let from = layout.map_or(kind.as_str(), |l| l.kind.as_str());
        let master = self.src.master.iter().find(|h| h.kind == base(from));
        let style = layout.map_or(kind.clone(), |l| if kind == "obj" { l.kind.clone() } else { kind.clone() });
        (style, master, layout)
    }

    /// Il riquadro che un oggetto prende dalla disposizione.
    pub fn inherited(&self, n: &Node<'a>) -> Option<Frame> {
        let (_, master, layout) = self.holders(&n.kids().next()?.deep(&["nvPr", "ph"])?);
        [layout, master].into_iter().flatten().find_map(|h| Frame::read(&Node::first(&h.raw)?.deep(&["spPr", "xfrm"])?))
    }

    fn shape(&mut self, n: &Node<'a>, space: &Space, group: Option<&Ink>) -> Option<Thing> {
        let props = n.kid("spPr")?;
        let ph = n.kids().next().and_then(|nv| nv.deep(&["nvPr", "ph"]));
        let (kind, master, layout) = match &ph {
            Some(ph) => self.holders(ph),
            None => (String::new(), None, None),
        };
        let chain: Vec<Node<'a>> = [master, layout].into_iter().flatten().filter_map(|h| Node::first(&h.raw)).chain([*n]).collect();
        let props_of = |name: &str| chain.iter().rev().find_map(|c| c.deep(&["spPr", name]));
        let f = props_of("xfrm").as_ref().and_then(Frame::read)?;
        let p = put(&f, space);
        let [w, h] = p.size;
        let form = chain.iter().rev().find_map(|c| self.form(&c.kid("spPr")?, w, h)).unwrap_or_else(|| geom::preset("rect", w, h, &[]));
        let style = chain.iter().rev().find_map(|c| c.kid("style"));
        let fill = chain.iter().rev().map(|c| c.kid("spPr").map_or(Filled::Unsaid, |s| self.fill_of(&s, p.size, None, group))).find(|f| !matches!(f, Filled::Unsaid));
        let fill = match fill {
            Some(Filled::Some(i)) => Some(i),
            Some(_) => None,
            None => style.and_then(|s| self.styled(&s, "fillRef", p.size)),
        };
        let ln: Vec<Node<'a>> = chain.iter().filter_map(|c| c.deep(&["spPr", "ln"])).collect();
        let edge = self.line(&ln, style.as_ref(), p.size);
        if fill.is_some() {
            self.shadow(&props, &form, p.shape, p.size);
        }
        self.outlines(&form, p.shape, fill.as_ref(), edge.as_ref());
        let mut rect = form.text;
        if f.flip[0] && !f.flip[1] {
            rect = [w - rect[2], rect[1], w - rect[0], rect[3]];
        } else if f.flip[1] && !f.flip[0] {
            rect = [w - rect[2], h - rect[3], w - rect[0], h - rect[1]];
        }
        // SmartArt dice dove sta il testo.
        let text_to = match n.kid("txXfrm").as_ref().and_then(Frame::read) {
            Some(mut t) => {
                // È girato rispetto alla forma.
                t.turn += f.turn;
                let q = put(&t, space);
                rect = [0.0, 0.0, q.size[0], q.size[1]];
                q.text
            }
            None => p.text,
        };
        let ink = style.and_then(|s| s.kid("fontRef")).map(|r| Base { color: self.palette().within(&r), major: r.is("idx", "major"), ..Base::default() });
        let empty = match n.kid("txBody") {
            Some(t) => self.write(&t, &chain, &kind, ph.is_some(), rect, text_to, ink),
            None => true,
        };
        if empty && ph.is_some() && self.src.edit && !matches!(kind.as_str(), "dt" | "ftr" | "sldNum") {
            self.vacant(&chain, &kind, rect, p.text, p.size);
        }
        Some(Thing { to: p.text, size: p.size, placed: true })
    }

    /// Un posto ancora vuoto: un riquadro tratteggiato, e che cosa ci va.
    fn vacant(&mut self, chain: &[Node<'a>], kind: &str, rect: [f32; 4], to: Move, size: [f32; 2]) {
        let frame = geom::preset("rect", size[0], size[1], &[]).outlines.remove(0).els;
        let stroke = Stroke { width: 1.0, dash: &[4.0, 4.0], cap: Cap::Butt, join: Join::Miter };
        self.marks.push(Mark { hint: true, ..Mark::new(to, What::Line(frame, stroke, Ink::Flat([128, 128, 128, 160]))) });
        // La scritta è quella della disposizione.
        let Some(t) = chain.iter().rev().skip(1).find_map(|c| c.kid("txBody")) else { return };
        let Some(mut body) = Body::read(t.raw) else { return };
        body.paras.truncate(1);
        let looks = self.looks(&body, chain, kind, true, None);
        let (flow, at, _) = self.lay(&body, looks, &t, chain, rect);
        let mut flow = flow;
        flow.inks.iter_mut().for_each(|c| c[3] = 110);
        self.marks.push(Mark { hint: true, ..Mark::new(shift(at[0], at[1]).then(to), What::Text(flow)) });
    }

    fn outlines(&mut self, form: &Form, to: Move, fill: Option<&Ink>, edge: Option<&Edge>) {
        for o in &form.outlines {
            if let (Some(shade), Some(ink)) = (o.fill, fill) {
                self.marks.push(Mark::new(to, What::Fill(o.els.clone(), shaded(ink, shade))));
            }
        }
        for o in form.outlines.iter().filter(|o| o.edge) {
            let Some(e) = edge else { break };
            let mut els = o.els.clone();
            let open = !els.contains(&El::Close) && els.len() > 1;
            if open {
                for (kind, head) in [(e.ends[0], true), (e.ends[1], false)] {
                    if let Some(k) = kind {
                        if let Some(tip) = arrow(&mut els, e.stroke.width, k, head) {
                            self.marks.push(Mark::new(to, What::Fill(tip, e.ink.clone())));
                        }
                    }
                }
            }
            self.marks.push(Mark::new(to, What::Line(els, e.stroke.clone(), e.ink.clone())));
        }
    }

    /// Un'ombra morbida: la stessa forma più volte, sempre più larga e poco piena.
    fn shadow(&mut self, props: &Node, form: &Form, to: Move, size: [f32; 2]) {
        let Some(s) = props.deep(&["effectLst", "outerShdw"]) else { return };
        let Some(c) = self.palette().within(&s) else { return };
        let (far, way) = (s.number("dist").unwrap_or(0) as f32 / EMU, s.number("dir").unwrap_or(0) as f32 / 60_000.0);
        let blur = (s.number("blurRad").unwrap_or(0) as f32 / EMU).min(40.0);
        // Può essere più piccola della forma, o schiacciata, attaccata a un suo lato.
        let [w, h] = size;
        let k = |name| s.number(name).unwrap_or(100_000) as f32 / 100_000.0;
        let (sx, sy) = (k("sx"), k("sy"));
        let side = s.tag.get("algn").unwrap_or("b".into());
        let x = if side.ends_with('l') { 0.0 } else if side.ends_with('r') && side != "ctr" { w } else { w / 2.0 };
        let y = if side.starts_with('t') { 0.0 } else if side.starts_with('b') { h } else { h / 2.0 };
        let to = Move::from_parts([sx, 0.0, 0.0, sy, x - x * sx, y - y * sy]).then(to);
        let to = to.then(shift(far * rusty_math::cosf(way.to_radians()), far * rusty_math::sinf(way.to_radians())));
        let Some(o) = form.outlines.iter().find(|o| o.fill.is_some()) else { return };
        // Tante copie leggere, da più piccola a più grande: insieme sono piene in mezzo e svaniscono ai bordi.
        let n = if blur < 1.0 { 1 } else { ((blur * 0.8) as usize).clamp(3, 9) };
        let each = 1.0 - libm::powf(1.0 - f32::from(c[3]) / 255.0, 1.0 / n as f32);
        let ink = Ink::Flat([c[0], c[1], c[2], (each * 255.0 + 0.5) as u8]);
        for i in 0..n {
            // I bordi si spostano di mezza sfumatura in dentro e in fuori, sulla diapositiva.
            let grow = blur * ((i as f32 + 0.5) / n as f32 - 0.5);
            let k = |side: f32, s: f32| 1.0 + (grow * 2.0 / (side * s).abs().max(0.1)).max(-1.0);
            let (kx, ky) = (k(w, sx), k(h, sy));
            let wider = Move::from_parts([kx, 0.0, 0.0, ky, w / 2.0 * (1.0 - kx), h / 2.0 * (1.0 - ky)]);
            self.marks.push(Mark::new(wider.then(to), What::Fill(o.els.clone(), ink.clone())));
        }
    }

    fn form(&self, props: &Node, w: f32, h: f32) -> Option<Form> {
        for k in props.kids() {
            match k.name() {
                "prstGeom" => return Some(geom::preset(&k.tag.get("prst")?, w, h, &geom::adjustments(&k))),
                "custGeom" => return Some(geom::custom(&k, w, h)),
                _ => {}
            }
        }
        None
    }

    fn picture(&mut self, n: &Node<'a>, space: &Space) -> Option<Thing> {
        let props = n.kid("spPr")?;
        let own = props.kid("xfrm").as_ref().and_then(Frame::read);
        let f = own.or_else(|| self.inherited(n))?;
        let p = put(&f, space);
        let form = self.form(&props, p.size[0], p.size[1]).unwrap_or_else(|| geom::preset("rect", p.size[0], p.size[1], &[]));
        // Dietro a un'immagine trasparente c'è il suo fondo.
        let under = match self.fill_of(&props, p.size, None, None) {
            Filled::Some(i) => Some(i),
            _ => None,
        };
        self.shadow(&props, &form, p.shape, p.size);
        if let Some(u) = under {
            self.outlines(&form, p.shape, Some(&u), None);
        }
        let ink = n.kid("blipFill").and_then(|b| self.blip(&b, p.size));
        let style = n.kid("style");
        let ln: Vec<Node<'a>> = props.kid("ln").into_iter().collect();
        let edge = self.line(&ln, style.as_ref(), p.size);
        self.outlines(&form, p.shape, ink.as_ref(), edge.as_ref());
        Some(Thing { to: p.text, size: p.size, placed: true })
    }

    /// Una tabella, un grafico, uno schema.
    fn frame(&mut self, n: &Node<'a>, space: &Space) -> Option<Thing> {
        let f = Frame::read(&n.kid("xfrm")?)?;
        let p = put(&f, space);
        let data = n.deep(&["graphic", "graphicData"])?;
        for k in data.kids() {
            match k.name() {
                "tbl" => self.table(&k, p.text, p.size),
                "chart" => {
                    let part = k.tag.get("id").and_then(|id| self.linked(&id));
                    self.chart(part.as_deref(), p.text, p.size);
                }
                "relIds" => self.diagram(k.tag.get("dm").as_deref().unwrap_or(""), space, &f),
                "oleObj" | "AlternateContent" => {
                    // Un oggetto di un altro programma: se ne vede l'immagine.
                    let pic = crate::node::nodes(k.inner).find_map(|c| if c.name() == "pic" { Some(c) } else { c.kid("oleObj").and_then(|o| o.kid("pic")).or_else(|| c.kid("pic")) });
                    if let Some(pic) = pic {
                        self.picture(&pic, space);
                    }
                }
                _ => {}
            }
        }
        Some(Thing { to: p.text, size: p.size, placed: true })
    }

    pub fn linked(&self, id: &str) -> Option<String> {
        self.src.links.iter().find(|l| l.id == id && !l.outside).map(|l| l.target.clone())
    }

    /// Ciò che riempie, se l'elemento lo dice. `own` è il colore per gli aspetti pronti.
    pub fn fill_of(&self, props: &Node, size: [f32; 2], own: Option<Rgba>, group: Option<&Ink>) -> Filled {
        let pal = Palette { own, ..self.palette() };
        for k in props.kids() {
            let ink = match k.name() {
                "noFill" => return Filled::Nothing,
                "solidFill" => pal.within(&k).map(Ink::Flat),
                "gradFill" => ramp(&k, &pal, size),
                "blipFill" => self.blip(&k, size),
                "pattFill" => {
                    // Da lontano una trama è un colore a metà.
                    let c = |name: &str, or: Rgba| k.kid(name).and_then(|n| pal.within(&n)).unwrap_or(or);
                    let (a, b) = (c("fgClr", [0, 0, 0, 255]), c("bgClr", [255; 4]));
                    let part = k.tag.get("prst").and_then(|p| p.strip_prefix("pct").and_then(|n| n.parse::<f32>().ok())).unwrap_or(40.0) / 100.0;
                    Some(Ink::Flat(core::array::from_fn(|i| (f32::from(a[i]) * part + f32::from(b[i]) * (1.0 - part)) as u8)))
                }
                "grpFill" => return group.cloned().map_or(Filled::Nothing, Filled::Some),
                _ => continue,
            };
            return ink.map_or(Filled::Nothing, Filled::Some);
        }
        Filled::Unsaid
    }

    /// Un aspetto pronto del tema, scelto per numero.
    pub fn styled(&self, style: &Node, which: &str, size: [f32; 2]) -> Option<Ink> {
        let r = style.kid(which)?;
        self.numbered(&r, size)
    }

    pub fn numbered(&self, r: &Node, size: [f32; 2]) -> Option<Ink> {
        let i = r.number("idx").filter(|i| *i > 0)? as usize;
        let own = self.palette().within(r);
        let raw = if i > 1000 { self.src.theme.backs.get(i - 1001) } else { self.src.theme.fills.get(i - 1) }?;
        // L'elemento è lui stesso un riempimento: gli si mette intorno un involucro.
        let wrapped = alloc::format!("<x>{raw}</x>");
        let theme = Stage::new(Source { links: self.src.theme_links, ..self.src });
        match theme.fill_of(&Node::first(&wrapped)?, size, own, None) {
            Filled::Some(i) => Some(i),
            _ => None,
        }
    }

    fn blip(&self, n: &Node, size: [f32; 2]) -> Option<Ink> {
        let blip = n.kid("blip")?;
        let part = self.linked(&blip.tag.get("embed")?)?;
        let photo = self.src.shelf.number(&part);
        let part_of = |n: Option<Node>| ["l", "t", "r", "b"].map(|s| n.and_then(|n| n.number(s)).unwrap_or(0) as f32 / 100_000.0);
        let crop = part_of(n.kid("srcRect"));
        let mut alpha = 255;
        let mut tone = Tone::Same;
        for k in blip.kids() {
            match k.name() {
                "alphaModFix" => alpha = (k.number("amt").unwrap_or(100_000) as f32 / 100_000.0 * 255.0).clamp(0.0, 255.0) as u8,
                "grayscl" => tone = Tone::GRAY,
                "duotone" => {
                    let mut c = k.kids().filter_map(|c| self.palette().color(&c));
                    if let (Some([r, g, b, _]), Some([x, y, z, _])) = (c.next(), c.next()) {
                        tone = Tone::Two([r, g, b], [x, y, z]);
                    }
                }
                "lum" => {
                    let part = |name| k.number(name).unwrap_or(0) as f32 / 100_000.0;
                    let c = part("contrast").clamp(-1.0, 0.95);
                    tone = Tone::Light(part("bright"), if c > 0.0 { 1.0 / (1.0 - c) } else { 1.0 + c });
                }
                _ => {}
            }
        }
        if let Some(t) = n.kid("tile") {
            let (w, h) = self.src.archive.read(&part, 8 << 20).and_then(Result::ok).and_then(|b| picture_size(&b)).unwrap_or((64, 64));
            let k = |name| t.number(name).unwrap_or(100_000) as f32 / 100_000.0 * 0.75;
            let off = |name| t.number(name).unwrap_or(0) as f32 / EMU;
            let to = Move::from_parts([w as f32 * k("sx"), 0.0, 0.0, h as f32 * k("sy"), off("tx"), off("ty")]);
            return Some(Ink::Photo(Print { photo, to, alpha, tile: true, tone }));
        }
        let fit = part_of(n.deep(&["stretch", "fillRect"]));
        let (x, y) = (fit[0] * size[0], fit[1] * size[1]);
        let (w, h) = (size[0] - x - fit[2] * size[0], size[1] - y - fit[3] * size[1]);
        let part = |a: f32, b: f32| (1.0 - a - b).max(0.001);
        let (sx, sy) = (w / part(crop[0], crop[2]), h / part(crop[1], crop[3]));
        Some(Ink::Photo(Print { photo, to: Move::from_parts([sx, 0.0, 0.0, sy, x - crop[0] * sx, y - crop[1] * sy]), alpha, tile: false, tone }))
    }

    /// Una linea: `ln` va dal posto più lontano al più vicino.
    pub fn line(&self, ln: &[Node], style: Option<&Node>, size: [f32; 2]) -> Option<Edge> {
        let reference = style.and_then(|s| s.kid("lnRef")).filter(|r| r.number("idx").unwrap_or(0) > 0);
        let own = reference.as_ref().and_then(|r| self.palette().within(r));
        let theme = reference.as_ref().and_then(|r| self.src.theme.lines.get(r.number("idx")? as usize - 1)).and_then(|raw| Node::first(raw));
        let mut e = Edge { stroke: Stroke { width: 0.75, dash: &[], cap: Cap::Butt, join: Join::Round }, ink: Ink::Flat([0, 0, 0, 255]), ends: [None; 2] };
        let mut ink = None;
        for n in theme.iter().chain(ln) {
            if let Some(w) = n.number("w") {
                e.stroke.width = w as f32 / EMU;
            }
            match n.tag.get("cap").as_deref() {
                Some("rnd") => e.stroke.cap = Cap::Round,
                Some("sq") => e.stroke.cap = Cap::Square,
                Some("flat") => e.stroke.cap = Cap::Butt,
                _ => {}
            }
            match self.fill_of(n, size, own, None) {
                Filled::Some(i) => ink = Some(i),
                Filled::Nothing => ink = None,
                Filled::Unsaid => {}
            }
            for k in n.kids() {
                match k.name() {
                    "prstDash" => e.stroke.dash = dashes(&k.tag.get("val").unwrap_or_default()),
                    "round" => e.stroke.join = Join::Round,
                    "bevel" => e.stroke.join = Join::Bevel,
                    "miter" => e.stroke.join = Join::Miter,
                    "headEnd" => e.ends[0] = End::read(&k),
                    "tailEnd" => e.ends[1] = End::read(&k),
                    _ => {}
                }
            }
        }
        e.ink = ink?;
        Some(e)
    }

    /// L'aspetto di ogni paragrafo. `chain` sono i posti da cui lo prende, `kind` che cos'è.
    pub fn looks(&self, body: &Body, chain: &[Node], kind: &str, held: bool, ink: Option<Base>) -> Vec<Looks> {
        let pal = self.palette();
        let style = match kind {
            _ if !held => None,
            "title" | "ctrTitle" => Some(self.src.styles[0]),
            "dt" | "ftr" | "sldNum" => Some(self.src.styles[2]),
            _ => Some(self.src.styles[1]),
        };
        let layers: Vec<Node> = chain.iter().filter_map(|c| c.deep(&["txBody", "lstStyle"])).collect();
        let first: Vec<Node> = [Some(self.src.defaults), style].into_iter().flatten().filter_map(Node::first).collect();
        let dark = pal.color(&Node::first("<a:schemeClr val=\"tx1\"/>").expect("lo scriviamo noi")).unwrap_or([0, 0, 0, 255]);
        let mut known: [Option<ParaLook>; 9] = [None; 9];
        let mut level = |n: usize| {
            *known[n].get_or_insert_with(|| {
                let mut p = ParaLook::plain(dark, face("+mn-lt", &pal));
                let name = alloc::format!("lvl{}pPr", n + 1);
                let add = |p: &mut ParaLook, l: &Node| {
                    for k in l.kids().filter(|k| k.name() == "defPPr" || k.name() == name) {
                        p.apply(&k, &pal);
                    }
                };
                first.iter().for_each(|l| add(&mut p, l));
                if let Some(b) = ink {
                    p.chars.color = b.color.unwrap_or(p.chars.color);
                    p.chars.kin = Kin::of(face(if b.major { "+mj-lt" } else { "+mn-lt" }, &pal));
                    (p.chars.bold, p.chars.italic) = (p.chars.bold | b.bold, p.chars.italic | b.italic);
                }
                layers.iter().for_each(|l| add(&mut p, l));
                p
            })
        };
        body.paras
            .iter()
            .map(|p| {
                let props = Node::first(&p.props);
                let n = props.and_then(|n| n.number("lvl")).unwrap_or(0).clamp(0, 8);
                let mut para = level(n as usize);
                if let Some(n) = &props {
                    para.apply(n, &pal);
                }
                let look = |raw: &str| {
                    let mut c = para.chars;
                    if let Some(n) = Node::first(raw) {
                        c.apply(&n, &pal);
                    }
                    c
                };
                let runs: Vec<CharLook> = p.runs.iter().map(|r| look(&r.props)).collect();
                let end = if p.end.is_empty() { runs.last().copied().unwrap_or(para.chars) } else { look(&p.end) };
                Looks { para, runs, end, level: n as u8 }
            })
            .collect()
    }

    /// Impagina in un riquadro, e dice dove va l'angolo del testo.
    fn lay(&self, body: &Body, looks: Vec<Looks>, own: &Node, chain: &[Node], rect: [f32; 4]) -> (Flow, P, Vec<Looks>) {
        let props: Vec<Node> = chain.iter().rev().skip(1).rev().filter_map(|c| c.deep(&["txBody", "bodyPr"])).chain(own.kid("bodyPr")).collect();
        let number = |name: &str| props.iter().rev().find_map(|p| p.number(name));
        let word = |name: &str| props.iter().rev().find_map(|p| p.tag.get(name));
        let side = |name: &str, usual: f32| number(name).map_or(usual, |v| v as f32 / EMU);
        let (l, t, r, b) = (rect[0] + side("lIns", 7.2), rect[1] + side("tIns", 3.6), rect[2] - side("rIns", 7.2), rect[3] - side("bIns", 3.6));
        let (w, h) = ((r - l).max(1.0), (b - t).max(0.0));
        let fit = props.iter().rev().find_map(|p| p.kids().find(|k| k.name().to_ascii_lowercase().ends_with("autofit")));
        let part = |name: &str, usual: f32| fit.and_then(|f| f.number(name)).map_or(usual, |v| v as f32 / 100_000.0);
        let wraps = word("wrap").is_none_or(|w| w != "none");
        let mut room = Room { width: if wraps { w } else { f32::INFINITY }, scale: part("fontScale", 1.0).clamp(0.1, 1.0), tight: part("lnSpcReduction", 0.0) };
        if self.refit && fit.is_some_and(|f| f.name() == "normAutofit") {
            (room.scale, room.tight) = (1.0, 0.0);
        }
        let go = |room: Room| flow(self.src.faces, body, &looks, room, self.src.page);
        let mut f = go(room);
        let align = looks.first().map_or(Align::Left, |l| l.para.align);
        let mut x = l;
        if !wraps {
            // Le righe si allineano fra loro, e il testo intero attorno al riquadro.
            room.width = f.width;
            f = go(room);
            x = match align {
                Align::Center => (l + r - f.width) / 2.0,
                Align::Right => r - f.width,
                _ => l,
            };
        }
        if fit.is_some_and(|f| f.name() == "normAutofit") {
            // Le nostre lettere non sono le loro: se non ci sta si stringe un altro po'.
            // Chi ha salvato ha già provato con le sue: di poco.
            let least = if self.refit { 0.25 } else { room.scale * 0.85 };
            while f.height > h + 0.5 && room.scale * 0.96 > least && h > 1.0 {
                room.scale *= 0.96;
                f = go(room);
            }
        }
        if props.iter().rev().find_map(|p| p.flag("anchorCtr")).unwrap_or(false) && wraps && align == Align::Left {
            x += ((w - f.width) / 2.0).max(0.0);
        }
        let y = match word("anchor").as_deref() {
            Some("ctr") => t + (h - f.height) / 2.0,
            Some("b") => b - f.height,
            _ => t,
        };
        (f, [x, y], looks)
    }

    /// Il testo di una forma. Dice se è vuoto.
    #[allow(clippy::too_many_arguments)]
    fn write(&mut self, t: &Node<'a>, chain: &[Node<'a>], kind: &str, held: bool, rect: [f32; 4], to: Move, ink: Option<Base>) -> bool {
        let Some(body) = Body::read(t.raw) else { return true };
        let looks = self.looks(&body, chain, kind, held, ink);
        // Il testo in piedi si impagina steso, e poi si gira.
        let vert = chain.iter().rev().find_map(|c| c.deep(&["txBody", "bodyPr"])?.tag.get("vert"));
        let (rect, to) = match vert.as_deref() {
            Some(v) if v != "horz" => {
                let (w, h) = (rect[2] - rect[0], rect[3] - rect[1]);
                let c = [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0];
                let turn = turned(if v == "vert270" { -90.0 } else { 90.0 });
                ([0.0, 0.0, h, w], shift(-h / 2.0, -w / 2.0).then(turn).then(shift(c[0], c[1])).then(to))
            }
            _ => (rect, to),
        };
        let (flow, at, looks) = self.lay(&body, looks, t, chain, rect);
        self.text(t, flow, at, rect, to, looks);
        body.is_empty()
    }

    /// Mette un testo già impaginato, e se si può scrivere lo dice.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, t: &Node<'a>, flow: Flow, at: P, rect: [f32; 4], to: Move, looks: Vec<Looks>) {
        if self.src.edit && !self.whole.is_empty() {
            let rect = [rect[0] - at[0], rect[1] - at[1], rect[2] - at[0], rect[3] - at[1]];
            self.spots.push(Spot { node: self.node, at: place(self.whole, t.raw).start, mark: self.marks.len(), rect, looks });
        } else if flow.letters.is_empty() {
            return;
        }
        self.marks.push(Mark::new(shift(at[0], at[1]).then(to), What::Text(flow)));
    }
}

/// Com'è il testo, secondo lo stile di una forma o di una cella.
#[derive(Clone, Copy, Default, Debug)]
pub struct Base {
    pub color: Option<Rgba>,
    /// Col carattere dei titoli.
    pub major: bool,
    pub bold: bool,
    pub italic: bool,
}

/// Che cosa dice un elemento del suo riempimento.
pub enum Filled {
    Some(Ink),
    Nothing,
    Unsaid,
}

/// Una linea con i suoi colori e le sue punte.
#[derive(Clone, Debug)]
pub struct Edge {
    pub stroke: Stroke,
    pub ink: Ink,
    pub ends: [Option<End>; 2],
}

/// La punta di una linea.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct End {
    kind: Tip,
    /// Larga e lunga, in larghezze di linea.
    wide: f32,
    long: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tip {
    Triangle,
    Stealth,
    Diamond,
    Oval,
    Arrow,
}

impl End {
    fn read(n: &Node) -> Option<Self> {
        let kind = match n.tag.get("type").as_deref() {
            Some("triangle") => Tip::Triangle,
            Some("stealth") => Tip::Stealth,
            Some("diamond") => Tip::Diamond,
            Some("oval") => Tip::Oval,
            Some("arrow") => Tip::Arrow,
            _ => return None,
        };
        let size = |name: &str| match n.tag.get(name).as_deref() {
            Some("sm") => 2.0,
            Some("lg") => 5.0,
            _ => 3.0,
        };
        Some(Self { kind, wide: size("w"), long: size("len") })
    }
}

/// La punta in fondo (o in cima) a una linea aperta, che si accorcia perché non spunti.
fn arrow(els: &mut [El], width: f32, end: End, head: bool) -> Option<Vec<El>> {
    let last = |e: &El| match *e {
        El::Move(p) | El::Line(p) | El::Quad(_, p) | El::Cubic(_, _, p) => Some(p),
        El::Close => None,
    };
    let (tip, near) = if head {
        let near = match *els.get(1)? {
            El::Line(p) | El::Quad(p, _) | El::Cubic(p, _, _) => p,
            _ => return None,
        };
        (last(els.first()?)?, near)
    } else {
        let before = last(els.get(els.len().checked_sub(2)?)?)?;
        let near = match *els.last()? {
            El::Quad(p, _) | El::Cubic(_, p, _) => p,
            _ => before,
        };
        (last(els.last()?)?, near)
    };
    let way = [tip[0] - near[0], tip[1] - near[1]];
    let far = rusty_math::sqrtf(way[0] * way[0] + way[1] * way[1]);
    if far < 0.01 {
        return None;
    }
    let width = width.max(2.0);
    let (u, long, half) = ([way[0] / far, way[1] / far], end.long * width, end.wide * width / 2.0);
    let at = |back: f32, side: f32| [tip[0] - u[0] * back - u[1] * side, tip[1] - u[1] * back + u[0] * side];
    let shape: Vec<P> = match end.kind {
        Tip::Triangle => vec![tip, at(long, half), at(long, -half)],
        Tip::Stealth | Tip::Arrow => vec![tip, at(long, half), at(long * 0.65, 0.0), at(long, -half)],
        Tip::Diamond => vec![at(-long / 2.0, 0.0), at(0.0, half), at(long / 2.0, 0.0), at(0.0, -half)],
        Tip::Oval => (0..16).map(|i| i as f32 * core::f32::consts::TAU / 16.0).map(|a| at(long / 2.0 * rusty_math::cosf(a), half * rusty_math::sinf(a))).collect(),
    };
    if matches!(end.kind, Tip::Triangle | Tip::Stealth | Tip::Arrow) {
        let p = at((long * 0.6).min(far), 0.0);
        let e = if head { els.first_mut()? } else { els.last_mut()? };
        *e = match *e {
            El::Move(_) => El::Move(p),
            El::Line(_) => El::Line(p),
            El::Quad(a, _) => El::Quad(a, p),
            El::Cubic(a, b, _) => El::Cubic(a, b, p),
            El::Close => El::Close,
        };
    }
    Some(polygon(&shape))
}

pub fn polygon(points: &[P]) -> Vec<El> {
    let mut els: Vec<El> = points.iter().enumerate().map(|(i, p)| if i == 0 { El::Move(*p) } else { El::Line(*p) }).collect();
    els.push(El::Close);
    els
}

pub fn rectangle([l, t, r, b]: [f32; 4]) -> Vec<El> {
    polygon(&[[l, t], [r, t], [r, b], [l, b]])
}

/// Un pezzo più chiaro o più scuro della forma.
fn shaded(ink: &Ink, shade: i8) -> Ink {
    if shade == 0 {
        return ink.clone();
    }
    let k = f32::from(shade.unsigned_abs()) * 0.2;
    let to = if shade > 0 { 255.0 } else { 0.0 };
    let one = |c: Rgba| [0, 1, 2, 3].map(|i| if i == 3 { c[3] } else { (f32::from(c[i]) * (1.0 - k) + to * k) as u8 });
    match ink {
        Ink::Flat(c) => Ink::Flat(one(*c)),
        Ink::Ramp(r) => Ink::Ramp(Ramp { stops: r.stops.iter().map(|s| (s.0, one(s.1))).collect(), way: r.way }),
        Ink::Photo(p) => Ink::Photo(*p),
    }
}

/// Da un `<a:gradFill>`.
fn ramp(n: &Node, pal: &Palette, [w, h]: [f32; 2]) -> Option<Ink> {
    let mut stops: Vec<(f32, Rgba)> = n.kid("gsLst")?.kids().filter_map(|g| Some((g.number("pos").unwrap_or(0) as f32 / 100_000.0, pal.within(&g)?))).collect();
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    if stops.len() < 2 {
        return stops.first().map(|s| Ink::Flat(s.1));
    }
    let (w, h) = (w.max(0.01), h.max(0.01));
    let way = match n.kid("path") {
        Some(p) => {
            let part = |s: &str| p.kid("fillToRect").map_or(50_000, |r| r.number(s).unwrap_or(0)) as f32 / 100_000.0;
            let c = [(part("l") + 1.0 - part("r")) / 2.0, (part("t") + 1.0 - part("b")) / 2.0];
            let reach = [c[0].max(1.0 - c[0]) * w, c[1].max(1.0 - c[1]) * h];
            let round = p.is("path", "circle");
            let k = if round { core::f32::consts::SQRT_2 } else { 1.0 };
            Way::Center([c[0] * w, c[1] * h], [reach[0] * k, reach[1] * k], round)
        }
        None => {
            let lin = n.kid("lin");
            let mut a = (lin.and_then(|l| l.number("ang")).unwrap_or(0) as f32 / 60_000.0).to_radians();
            if lin.and_then(|l| l.flag("scaled")).unwrap_or(false) {
                // L'angolo si stira con la forma.
                a = libm::atan2f(rusty_math::sinf(a) * h, rusty_math::cosf(a) * w);
            }
            let (s, c) = (rusty_math::sinf(a), rusty_math::cosf(a));
            let long = (w * c).abs() + (h * s).abs();
            Way::Line([c / long, s / long, 0.5 - (w * c + h * s) / (2.0 * long)])
        }
    };
    Some(Ink::Ramp(Ramp { stops, way }))
}

/// Quanto è grande un'immagine, dalla sua testata.
pub fn picture_size(b: &[u8]) -> Option<(u32, u32)> {
    let be = |at: usize, n: usize| b.get(at..at + n).map(|v| v.iter().fold(0u32, |a, b| a << 8 | u32::from(*b)));
    match b {
        [0x89, b'P', b'N', b'G', ..] => Some((be(16, 4)?, be(20, 4)?)),
        [0xFF, 0xD8, ..] => {
            let mut at = 2;
            loop {
                let (mark, long) = (be(at, 2)?, be(at + 2, 2)? as usize);
                if matches!(mark, 0xFFC0..=0xFFC3 | 0xFFC5..=0xFFC7 | 0xFFC9..=0xFFCB | 0xFFCD..=0xFFCF) {
                    return Some((be(at + 7, 2)?, be(at + 5, 2)?));
                }
                if mark >> 8 != 0xFF {
                    return None;
                }
                at += 2 + long;
            }
        }
        _ => None,
    }
}

/// Una forma qualunque, riempita.
pub fn filled(to: Move, els: Vec<El>, ink: Ink) -> Mark {
    Mark::new(to, What::Fill(els, ink))
}

/// Un pezzo di contorno riempito, con nient'altro.
pub fn plain(els: Vec<El>) -> Form {
    Form { outlines: vec![Outline { els, fill: Some(0), edge: true }], text: [0.0; 4] }
}

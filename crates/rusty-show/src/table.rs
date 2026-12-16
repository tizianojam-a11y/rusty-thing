//! Le tabelle. Una cella prende i colori dallo stile della tabella, secondo dove sta: prima riga, righe alterne, ultima
//! colonna; e poi dai suoi.

use crate::{
    body::Body,
    flow::{Flow, Looks, Room, flow},
    look::EMU,
    node::Node,
    scene::{Ink, Mark, What},
    stage::{Base, Edge, Filled, Stage, filled, rectangle},
};
use alloc::{format, string::String, vec, vec::Vec};
use rusty_pen::{El, Move};

/// Lo stile delle tabelle nuove. Chi lo usa non è obbligato a scriverlo nel file.
pub const USUAL: &str = "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}";

fn usual() -> String {
    let line = |side: &str| format!("<a:{side}><a:ln w=\"12700\"><a:solidFill><a:schemeClr val=\"lt1\"/></a:solidFill></a:ln></a:{side}>");
    let all: String = ["left", "right", "top", "bottom", "insideH", "insideV"].map(line).concat();
    let fill = |c: &str| format!("<a:fill><a:solidFill><a:schemeClr val=\"accent1\">{c}</a:schemeClr></a:solidFill></a:fill>");
    let text = |b: &str, c: &str| format!("<a:tcTxStyle{b}><a:schemeClr val=\"{c}\"/></a:tcTxStyle>");
    let (whole, band, full, bold) = (fill("<a:tint val=\"20000\"/>"), fill("<a:tint val=\"40000\"/>"), fill(""), text(" b=\"on\"", "lt1"));
    format!(
        "<a:tblStyle><a:wholeTbl>{}<a:tcStyle><a:tcBdr>{all}</a:tcBdr>{whole}</a:tcStyle></a:wholeTbl><a:band1H><a:tcStyle>{band}</a:tcStyle></a:band1H>\
         <a:band1V><a:tcStyle>{band}</a:tcStyle></a:band1V><a:lastCol>{bold}<a:tcStyle>{full}</a:tcStyle></a:lastCol><a:firstCol>{bold}<a:tcStyle>{full}</a:tcStyle></a:firstCol>\
         <a:lastRow>{bold}<a:tcStyle>{full}</a:tcStyle></a:lastRow><a:firstRow>{bold}<a:tcStyle>{full}</a:tcStyle></a:firstRow></a:tblStyle>",
        text("", "dk1")
    )
}

/// Una cella, e quanto ne copre.
struct Cell<'a> {
    node: Node<'a>,
    row: usize,
    col: usize,
    rows: usize,
    cols: usize,
    flow: Option<(Flow, Vec<Looks>)>,
    /// I margini: sinistra, alto, destra, basso.
    inset: [f32; 4],
    look: Looked,
}

/// Come appare una cella.
#[derive(Default)]
struct Looked {
    fill: Option<Ink>,
    base: Base,
    /// Sinistra, alto, destra, basso.
    edges: [Option<Edge>; 4],
}

const SIDES: [[&str; 3]; 4] = [["left", "insideV", "lnL"], ["top", "insideH", "lnT"], ["right", "insideV", "lnR"], ["bottom", "insideH", "lnB"]];

impl<'a> Stage<'a> {
    pub(crate) fn table(&mut self, t: &Node<'a>, to: Move, size: [f32; 2]) {
        let Some(grid) = t.kid("tblGrid") else { return };
        let props = t.kid("tblPr");
        let id = props.and_then(|p| p.kid("tableStyleId")).map_or("", |n| n.inner).trim();
        let known = Node::first(self.src.tables).and_then(|l| l.kids().find(|s| s.is("styleId", id)));
        let own = if known.is_none() && id == USUAL { usual() } else { String::new() };
        let style = known.or_else(|| Node::first(&own));
        let asked = |name: &str| props.and_then(|p| p.flag(name)).unwrap_or(false);

        let mut x = vec![0.0f32];
        for c in grid.kids().filter(|k| k.name() == "gridCol") {
            x.push(x[x.len() - 1] + c.number("w").unwrap_or(0) as f32 / EMU);
        }
        let cols = x.len() - 1;
        let rows: Vec<Node<'a>> = t.kids().filter(|k| k.name() == "tr").collect();
        if cols == 0 || rows.is_empty() {
            return;
        }
        if let Some(Filled::Some(ink)) = props.map(|p| self.fill_of(&p, size, None, None)) {
            self.marks.push(filled(to, rectangle([0.0, 0.0, x[cols], size[1]]), ink));
        } else if let Some(b) = style.and_then(|s| s.kid("tblBg")) {
            if let Some(ink) = self.cell_fill(&b, size) {
                self.marks.push(filled(to, rectangle([0.0, 0.0, x[cols], size[1]]), ink));
            }
        }

        let mut cells: Vec<Cell<'a>> = Vec::new();
        let mut high: Vec<f32> = rows.iter().map(|r| r.number("h").unwrap_or(0) as f32 / EMU).collect();
        for (row, r) in rows.iter().enumerate() {
            for (col, node) in r.kids().filter(|k| k.name() == "tc").enumerate().take(cols) {
                if node.flag("hMerge").unwrap_or(false) || node.flag("vMerge").unwrap_or(false) {
                    continue;
                }
                let span = |name: &str, most: usize| (node.number(name).unwrap_or(1).max(1) as usize).min(most);
                let (wide, tall) = (span("gridSpan", cols - col), span("rowSpan", rows.len() - row));
                // Quali parti dello stile la riguardano, dalla più debole.
                let (head, side) = (usize::from(asked("firstRow")), usize::from(asked("firstCol")));
                let (last_row, last_col) = (row + tall == rows.len(), col + wide == cols);
                let parts = [
                    ("wholeTbl", true),
                    (if row.wrapping_sub(head) % 2 == 0 { "band1H" } else { "band2H" }, asked("bandRow") && row >= head),
                    (if col.wrapping_sub(side) % 2 == 0 { "band1V" } else { "band2V" }, asked("bandCol") && col >= side),
                    ("lastCol", asked("lastCol") && last_col),
                    ("firstCol", side == 1 && col == 0),
                    ("lastRow", asked("lastRow") && last_row),
                    ("firstRow", head == 1 && row == 0),
                ];
                let mut look = Looked::default();
                let area = [x[col + wide] - x[col], high[row]];
                for (name, _) in parts.iter().filter(|p| p.1) {
                    if let Some(s) = style.and_then(|s| s.kid(name)) {
                        let whole_row = !matches!(*name, "lastCol" | "firstCol" | "band1V" | "band2V");
                        let whole_col = !matches!(*name, "lastRow" | "firstRow" | "band1H" | "band2H");
                        let inside = [whole_row && col > 0, whole_col && row > 0, whole_row && !last_col, whole_col && !last_row];
                        self.dress(&mut look, &s, inside, area);
                    }
                }
                let own = node.kid("tcPr");
                if let Some(p) = &own {
                    match self.fill_of(p, area, None, None) {
                        Filled::Some(i) => look.fill = Some(i),
                        Filled::Nothing => look.fill = None,
                        Filled::Unsaid => {}
                    }
                    for (e, side) in look.edges.iter_mut().zip(SIDES) {
                        if let Some(ln) = p.kid(side[2]) {
                            *e = self.line(&[ln], None, area);
                        }
                    }
                }
                let margin = |name: &str, usual: f32| own.and_then(|p| p.number(name)).map_or(usual, |v| v as f32 / EMU);
                let inset = [margin("marL", 7.2), margin("marT", 3.6), margin("marR", 7.2), margin("marB", 3.6)];
                let text = node.kid("txBody").and_then(|t| Body::read(t.raw)).map(|body| {
                    let looks = self.looks(&body, &[], "", false, Some(look.base));
                    let f = flow(self.src.faces, &body, &looks, Room { width: (area[0] - inset[0] - inset[2]).max(1.0), scale: 1.0, tight: 0.0 }, self.src.page);
                    (f, looks)
                });
                if let Some(f) = text.as_ref().filter(|_| tall == 1) {
                    high[row] = high[row].max(f.0.height + inset[1] + inset[3]);
                }
                cells.push(Cell { node, row, col, rows: tall, cols: wide, flow: text, inset, look });
            }
        }
        let mut y = vec![0.0f32];
        high.iter().for_each(|h| y.push(y[y.len() - 1] + h));
        let place = |c: &Cell| [x[c.col], y[c.row], x[c.col + c.cols], y[c.row + c.rows]];
        for c in &mut cells {
            if let Some(ink) = c.look.fill.take() {
                let [l, t, r, b] = place(c);
                self.marks.push(filled(Move::from_parts([1.0, 0.0, 0.0, 1.0, l, t]).then(to), rectangle([0.0, 0.0, r - l, b - t]), ink));
            }
        }
        // Le linee dopo tutti i fondi, se no metà sparisce sotto a quello accanto.
        for c in &cells {
            let [l, t, r, b] = place(c);
            let ways = [[[l, t], [l, b]], [[l, t], [r, t]], [[r, t], [r, b]], [[l, b], [r, b]]];
            for (e, way) in c.look.edges.iter().zip(ways) {
                if let Some(e) = e {
                    self.marks.push(Mark::new(to, What::Line(vec![El::Move(way[0]), El::Line(way[1])], e.stroke.clone(), e.ink.clone())));
                }
            }
        }
        for c in &mut cells {
            let [l, t, r, b] = place(c);
            let (Some((f, looks)), Some(body)) = (c.flow.take(), c.node.kid("txBody")) else { continue };
            let rect = [l + c.inset[0], t + c.inset[1], r - c.inset[2], b - c.inset[3]];
            let free = rect[3] - rect[1] - f.height;
            let down = match c.node.kid("tcPr").and_then(|p| p.tag.get("anchor")).as_deref() {
                Some("ctr") => free / 2.0,
                Some("b") => free,
                _ => 0.0,
            };
            self.text(&body, f, [rect[0], rect[1] + down], [l, t, r, b], to, looks);
        }
    }

    /// Il fondo scritto in uno stile: un riempimento, o uno di quelli del tema.
    fn cell_fill(&self, n: &Node, size: [f32; 2]) -> Option<Ink> {
        if let Some(f) = n.kid("fill") {
            return match self.fill_of(&f, size, None, None) {
                Filled::Some(i) => Some(i),
                _ => None,
            };
        }
        self.numbered(&n.kid("fillRef")?, size)
    }

    /// Corregge l'aspetto di una cella con una parte dello stile.
    fn dress(&self, look: &mut Looked, s: &Node, inside: [bool; 4], size: [f32; 2]) {
        if let Some(t) = s.kid("tcTxStyle") {
            look.base.color = self.palette().within(&t).or(look.base.color);
            look.base.bold = t.flag("b").unwrap_or(look.base.bold);
            look.base.italic = t.flag("i").unwrap_or(look.base.italic);
            if let Some(f) = t.kid("fontRef") {
                look.base.major = f.is("idx", "major");
            }
        }
        let Some(c) = s.kid("tcStyle") else { return };
        if c.kid("fill").is_some() || c.kid("fillRef").is_some() {
            look.fill = self.cell_fill(&c, size);
        }
        let Some(b) = c.kid("tcBdr") else { return };
        for ((e, side), within) in look.edges.iter_mut().zip(SIDES).zip(inside) {
            if let Some(n) = b.kid(side[usize::from(within)]) {
                let ln: Vec<Node> = n.kid("ln").into_iter().collect();
                *e = self.line(&ln, Some(&n), size);
            }
        }
    }
}

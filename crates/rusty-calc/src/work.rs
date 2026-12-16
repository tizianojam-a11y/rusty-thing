//! Cambiare un libro, e tornare indietro.

use crate::{
    book::{Band, Book, Cell, Cols, Formula, Name, Sheet, Table},
    chain::Changed,
    formula::{Node, Wrong, followed, moved, parse, shifted, write},
    place::{Area, At, COLS, ROWS, Ref, Shift},
    style::Look,
    value::{Tongue, Value, plain, read},
};
use alloc::{collections::VecDeque, format, rc::Rc, string::String, vec, vec::Vec};

/// Un cambiamento. Farlo dà quello che lo disfa.
#[derive(Debug, Clone)]
pub enum Op {
    Put(u16, At, Option<Cell>),
    /// Righe o colonne messe o tolte.
    Lines(u16, Shift),
    /// Il contrario di una [`Op::Lines`]: anche il registro per il resto del file torna indietro.
    Unlines(u16, Shift),
    Band(u16, u32, Band),
    Cols(u16, Vec<Cols>),
    Merged(u16, Vec<Area>),
    Names(Vec<Name>),
    Tables(Vec<Table>),
    Tabs(Vec<u16>),
    Rename(u16, Rc<str>),
    Frozen(u16, (u32, u16)),
}

#[derive(Debug, Default)]
pub struct Past {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    weight: usize,
    /// Quante modifiche ha visto il libro, avanti e indietro.
    edits: u32,
}

#[derive(Debug)]
struct Step {
    ops: Vec<Op>,
    /// Dove riportare lo sguardo.
    at: (u16, Area),
}

impl Step {
    fn weight(&self) -> usize {
        self.ops.len() * core::mem::size_of::<Op>() + 64
    }
}

/// Quanto può pesare il passato.
const PAST: usize = 3 << 20;
/// Quante celle si possono toccare in un colpo.
pub const MOST: usize = 200_000;

/// Perché qualcosa non si può fare.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum No {
    /// La formula si ferma a questo byte.
    Formula(Wrong),
    /// Cadrebbe fuori dal foglio.
    Edge,
    /// In mezzo c'è una tabella, o celle unite.
    Table,
    Merged,
    /// Troppe celle in un colpo.
    Big,
    /// Un pezzo solo di una matrice non si tocca.
    Array,
    /// Il nome di un foglio è già preso o non va bene.
    Name,
}

/// Celle copiate, o tagliate.
#[derive(Debug, Clone)]
pub struct Clip {
    pub sheet: u16,
    pub area: Area,
    pub cut: bool,
    cells: Vec<(At, Cell)>,
}

impl Book {
    pub fn edits(&self) -> u32 {
        self.past.edits
    }
    pub fn can_undo(&self) -> bool {
        !self.past.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.past.redo.is_empty()
    }

    fn apply(&mut self, op: Op, ch: &mut Changed) -> Vec<Op> {
        match op {
            Op::Put(s, at, cell) => {
                let sheet = &mut self.sheets[s as usize];
                sheet.touched = true;
                let new = cell.as_ref().is_some_and(|c| c.formula.is_some());
                let old = sheet.put(at, cell);
                if new || old.as_ref().is_some_and(|c| c.formula.is_some()) {
                    self.chain.stale();
                }
                // Chi guarda colonne intere deve vedere anche le righe nuove.
                self.deep = At::new(self.deep.row.max(at.row), self.deep.col.max(at.col));
                ch.add(s, at);
                vec![Op::Put(s, at, old)]
            }
            Op::Lines(s, shift) | Op::Unlines(s, shift) => {
                ch.all = true;
                let forth = matches!(op, Op::Lines(..));
                let mut back = self.lines(s, shift);
                let sheet = &mut self.sheets[s as usize];
                if forth {
                    sheet.shifts.push(shift);
                } else {
                    sheet.shifts.pop();
                }
                let inverse = Shift { count: -shift.count, ..shift };
                back.insert(0, if forth { Op::Unlines(s, inverse) } else { Op::Lines(s, inverse) });
                back
            }
            Op::Band(s, row, look) => {
                let sheet = &mut self.sheets[s as usize];
                sheet.touched = true;
                let r = sheet.row_mut(row);
                let old = core::mem::replace(&mut r.look, look);
                if r.cells.is_empty() && look == Band::default() {
                    sheet.rows.retain(|r| r.at != row);
                }
                // I subtotali saltano le righe nascoste.
                if old.hidden != look.hidden {
                    ch.area(s, Area { from: At::new(row, 0), to: At::new(row, self.deep.col) });
                }
                vec![Op::Band(s, row, old)]
            }
            Op::Cols(s, cols) => {
                self.sheets[s as usize].touched = true;
                vec![Op::Cols(s, core::mem::replace(&mut self.sheets[s as usize].cols, cols))]
            }
            Op::Merged(s, m) => {
                self.sheets[s as usize].touched = true;
                vec![Op::Merged(s, core::mem::replace(&mut self.sheets[s as usize].merged, m))]
            }
            Op::Names(n) => {
                ch.all = true;
                self.chain.stale();
                vec![Op::Names(core::mem::replace(&mut self.names, n))]
            }
            Op::Tables(t) => {
                ch.all = true;
                self.chain.stale();
                vec![Op::Tables(core::mem::replace(&mut self.tables, t))]
            }
            Op::Tabs(t) => {
                ch.all = true;
                self.chain.stale();
                vec![Op::Tabs(core::mem::replace(&mut self.tabs, t))]
            }
            Op::Rename(s, n) => {
                // Le formule degli altri fogli nel file ne portano il nome.
                self.sheets.iter_mut().for_each(|s| s.touched = true);
                vec![Op::Rename(s, core::mem::replace(&mut self.sheets[s as usize].name, n))]
            }
            Op::Frozen(s, f) => {
                self.sheets[s as usize].touched = true;
                vec![Op::Frozen(s, core::mem::replace(&mut self.sheets[s as usize].frozen, f))]
            }
        }
    }

    /// Sposta righe o colonne, e dà ciò che serve a rimettere quel che si è perso.
    fn lines(&mut self, s: u16, shift: Shift) -> Vec<Op> {
        let mut back = Vec::new();
        let gone = |n: u32| shift.line(n).is_none();
        let sheet = &mut self.sheets[s as usize];
        sheet.touched = true;
        if shift.rows {
            for r in sheet.rows.iter().filter(|r| gone(r.at)) {
                back.extend(r.cells.iter().map(|c| Op::Put(s, At::new(r.at, c.col), Some(c.clone()))));
                if r.look != Band::default() {
                    back.push(Op::Band(s, r.at, r.look));
                }
            }
            sheet.rows.retain(|r| !gone(r.at));
            sheet.rows.iter_mut().for_each(|r| r.at = shift.line(r.at).unwrap_or(r.at));
        } else {
            for r in &mut sheet.rows {
                back.extend(r.cells.iter().filter(|c| gone(c.col as u32)).map(|c| Op::Put(s, At::new(r.at, c.col), Some(c.clone()))));
                r.cells.retain(|c| !gone(c.col as u32));
                r.cells.iter_mut().for_each(|c| c.col = shift.line(c.col as u32).unwrap_or(0) as u16);
            }
            sheet.rows.retain(|r| !r.cells.is_empty() || r.look != Band::default());
            back.push(Op::Cols(s, sheet.cols.clone()));
            let moved = |c: &Cols| shift.area(Area { from: At::new(0, c.from), to: At::new(0, c.to) }).map(|a| Cols { from: a.from.col, to: a.to.col, look: c.look });
            sheet.cols = sheet.cols.iter().filter_map(moved).collect();
        }
        back.push(Op::Merged(s, sheet.merged.clone()));
        sheet.merged = sheet.merged.iter().filter_map(|m| shift.area(*m)).filter(|m| !m.single()).collect();
        let old = self.names.clone();
        for n in &mut self.names {
            if let Some(new) = n.nodes.as_ref().and_then(|nodes| shifted(nodes, n.sheet.unwrap_or(u16::MAX - 1), s, shift)) {
                n.nodes = Some(new.into());
            }
        }
        if old != self.names {
            back.push(Op::Names(old));
        }
        if self.tables.iter().any(|t| t.sheet == s) {
            back.push(Op::Tables(self.tables.clone()));
            self.tables.iter_mut().filter(|t| t.sheet == s).for_each(|t| t.area = shift.area(t.area).unwrap_or(t.area));
        }
        // Le formule, in tutti i fogli. Togliere righe può cancellare dei riferimenti: quelle si ricordano com'erano.
        let mut new: Vec<(u16, At, Rc<Formula>)> = Vec::new();
        for &home in &self.tabs {
            for r in &self.sheets[home as usize].rows {
                for c in &r.cells {
                    let Some(f) = &c.formula else { continue };
                    let at = At::new(r.at, c.col);
                    let nodes = shifted(&f.nodes, home, s, shift);
                    let loose = f.nodes.iter().any(|n| matches!(n, Node::Table(_) | Node::Name(_)));
                    if nodes.is_none() && !loose {
                        continue;
                    }
                    if shift.count < 0 && nodes.is_some() {
                        // Dov'era prima che le righe sparissero.
                        let gone = shift.count.unsigned_abs();
                        let line = |n: u32| if n >= shift.at { n + gone } else { n };
                        let was = match (home == s, shift.rows) {
                            (false, _) => at,
                            (_, true) => At::new(line(at.row), at.col),
                            (_, false) => At::new(at.row, line(at.col as u32) as u16),
                        };
                        back.push(Op::Put(home, was, Some(c.clone())));
                    }
                    let nodes = nodes.unwrap_or_else(|| f.nodes.clone());
                    let made = self.formula(nodes, home, at, false);
                    new.push((home, at, Rc::new(Formula { grid: f.grid, frozen: f.frozen, raw: None, ..made })));
                }
            }
        }
        for (home, at, f) in new {
            if let Some(c) = self.sheets[home as usize].cell_mut(at) {
                c.formula = Some(f);
                self.sheets[home as usize].touched = true;
            }
        }
        self.chain.stale();
        back
    }

    /// Fa dei cambiamenti, li ricorda e rifà i conti.
    fn edit(&mut self, ops: Vec<Op>, at: (u16, Area)) {
        if ops.is_empty() {
            return;
        }
        self.past.redo.clear();
        let step = self.run(ops, at);
        self.past.weight += step.weight();
        self.past.undo.push_back(step);
        while self.past.weight > PAST && self.past.undo.len() > 1 {
            self.past.weight -= self.past.undo.pop_front().map_or(0, |s| s.weight());
        }
    }

    fn run(&mut self, ops: Vec<Op>, at: (u16, Area)) -> Step {
        self.past.edits = self.past.edits.wrapping_add(1);
        let mut ch = Changed::default();
        let mut back: Vec<Vec<Op>> = Vec::with_capacity(ops.len());
        for op in ops {
            back.push(self.apply(op, &mut ch));
        }
        self.recalc(ch);
        Step { ops: back.into_iter().rev().flatten().collect(), at }
    }

    /// Le modifiche fatte da quando [`Book::edits`] era `since` si disfano tutte in una volta.
    pub fn join(&mut self, since: u32) {
        let past = &mut self.past;
        for _ in 1..past.edits.wrapping_sub(since) {
            if past.undo.len() < 2 {
                break;
            }
            let (Some(mut last), Some(before)) = (past.undo.pop_back(), past.undo.pop_back()) else { break };
            past.weight -= last.weight() + before.weight();
            last.ops.extend(before.ops);
            let at = if before.at.0 == last.at.0 { (before.at.0, before.at.1.with(&last.at.1)) } else { before.at };
            let step = Step { ops: last.ops, at };
            past.weight += step.weight();
            past.undo.push_back(step);
        }
    }

    /// Torna indietro di un passo. Dice dove è successo.
    pub fn undo(&mut self) -> Option<(u16, Area)> {
        let s = self.past.undo.pop_back()?;
        self.past.weight -= s.weight();
        let at = s.at;
        let back = self.run(s.ops, at);
        self.past.redo.push(back);
        Some(at)
    }

    pub fn redo(&mut self) -> Option<(u16, Area)> {
        let s = self.past.redo.pop()?;
        let at = s.at;
        let back = self.run(s.ops, at);
        self.past.weight += back.weight();
        self.past.undo.push_back(back);
        Some(at)
    }

    /// Ciò che si scrive in una cella, per correggerlo.
    pub fn text(&self, sheet: u16, at: At) -> String {
        let Some(c) = self.sheets[sheet as usize].cell(at) else { return String::new() };
        if let Some(f) = &c.formula {
            return match &f.raw {
                Some(raw) if f.frozen => format!("={}", raw_text(raw)),
                _ => format!("={}", write(&f.nodes, self.tongue, self)),
            };
        }
        match &c.value {
            Value::Empty => String::new(),
            Value::Bool(b) => self.tongue.truth(*b).into(),
            Value::Error(f) => f.name(self.tongue).into(),
            // Un testo che sembrerebbe altro si tiene il suo apice.
            Value::Text(s) if s.starts_with(['=', '\'']) || read(s, self.tongue, self.now).value != c.value => format!("'{s}"),
            Value::Text(s) => (**s).into(),
            Value::Number(n) => {
                let code = &self.styles.get(c.style).code;
                if crate::format::is_date(code) {
                    let it = self.tongue != Tongue::En;
                    let code = match (libm::floor(*n) != 0.0, libm::fmod(*n, 1.0) != 0.0) {
                        (true, false) => if it { "dd/mm/yyyy" } else { "m/d/yyyy" },
                        (true, true) => if it { "dd/mm/yyyy h:mm:ss" } else { "m/d/yyyy h:mm:ss" },
                        _ => "h:mm:ss",
                    };
                    return crate::format::show(&c.value, code, self.tongue).0;
                }
                if code.contains('%') {
                    return format!("{}%", plain(n * 100.0, self.tongue, 15));
                }
                plain(*n, self.tongue, 15)
            }
        }
    }

    /// Ciò che diventerebbe una cella scrivendoci dentro.
    fn typed(&mut self, sheet: u16, at: At, text: &str) -> Result<Option<Cell>, No> {
        let style = self.sheets[sheet as usize].style(at);
        if let Some(f) = text.trim_start().strip_prefix('=').filter(|f| !f.trim().is_empty()) {
            let skipped = text.len() - f.len();
            let nodes = parse(f, self.tongue, self).map_err(|w| No::Formula(Wrong(w.0 + skipped)))?;
            let f = self.formula(nodes, sheet, at, false);
            // Una data, una somma di euro: il risultato si veste come ciò che guarda.
            let style = if &*self.styles.get(style).code == "General" { self.dress(&f).map_or(style, |code| self.styles.with(style, &|l| l.code = code.clone())) } else { style };
            return Ok(Some(Cell { col: at.col, style, formula: Some(Rc::new(f)), value: Value::Empty }));
        }
        let code = self.styles.get(style).code.clone();
        if &*code == "@" {
            return Ok(Some(Cell { col: at.col, style, formula: None, value: if text.is_empty() { Value::Empty } else { text.into() } }));
        }
        let mut e = read(text, self.tongue, self.now);
        // In una cella di percentuali, 15 è il 15%.
        if let (Value::Number(n), None, true) = (&e.value, e.code, code.contains('%')) {
            e.value = (n / 100.0).into();
        }
        let style = match e.code {
            Some(new) if &*code == "General" => self.styles.with(style, &|l| l.code = new.into()),
            _ => style,
        };
        let cell = Cell { col: at.col, style, formula: None, value: e.value };
        Ok(if cell.value == Value::Empty && style == self.sheets[sheet as usize].plain(at) { None } else { Some(cell) })
    }

    /// Il formato che un risultato prende dalle celle che guarda.
    fn dress(&self, f: &Formula) -> Option<Rc<str>> {
        use crate::{format::is_date, func::Func::*};
        match f.nodes.first()? {
            Node::Call(Today | Date | EDate | EoMonth | WorkDay | DateValue, _) => return Some(crate::value::short_date(self.tongue).into()),
            Node::Call(Now, _) => return Some(if self.tongue == Tongue::En { "m/d/yyyy h:mm" } else { "dd/mm/yyyy hh:mm" }.into()),
            Node::Call(Time | TimeValue, _) => return Some("h:mm".into()),
            Node::Call(Pmt | Ipmt | Ppmt | Fv | Pv | Npv, _) => return Some("#,##0.00".into()),
            Node::Call(Irr | Rate, _) => return Some("0.00%".into()),
            Node::Call(Sum | Average | Min | Max | SumIf | SumIfs | AverageIf | Subtotal | Round | Abs | If | IfError, _) | Node::Ref(_) | Node::Two(crate::formula::Op::Add | crate::formula::Op::Sub | crate::formula::Op::Mul | crate::formula::Op::Div) | Node::Minus | Node::Paren => {}
            _ => return None,
        }
        let code = |(s, a): &(u16, Area)| {
            let sheet = &self.sheets[*s as usize];
            sheet.each(self.clip(*a)).find(|(_, c)| matches!(c.value, Value::Number(_))).map(|(_, c)| self.styles.get(c.style).code.clone())
        };
        let codes: Vec<Rc<str>> = f.needs.iter().take(4).filter_map(code).collect();
        // Fra due date ci sono dei giorni; una data meno dei giorni è una data.
        if f.nodes[0] == Node::Two(crate::formula::Op::Sub) {
            let date = match &f.nodes[crate::formula::end(&f.nodes, 1)..] {
                [Node::Call(Today | Now | Date | EDate | EoMonth, _), ..] => true,
                [Node::Ref(_)] => f.needs.last().and_then(code).is_some_and(|c| is_date(&c)),
                _ => false,
            };
            if date {
                return None;
            }
        }
        codes.into_iter().find(|c| &**c != "General" && &**c != "@")
    }

    /// Le matrici che coprono più celle.
    fn arrays(&self, sheet: u16) -> Vec<Area> {
        if !self.arrays {
            return Vec::new();
        }
        let rows = self.sheets[sheet as usize].rows.iter();
        rows.flat_map(|r| r.cells.iter().filter_map(|c| c.formula.as_ref().filter(|f| f.size != (1, 1)).map(|f| Area { from: At::new(r.at, c.col), to: At::new(r.at + f.size.0 - 1, c.col + f.size.1 - 1) }))).collect()
    }

    /// Nel riquadro le matrici ci sono intere, o non ci sono.
    fn free(&self, sheet: u16, a: Area) -> Result<(), No> {
        if self.arrays(sheet).iter().any(|m| m.meets(&a) && !(a.has(m.from) && a.has(m.to))) { Err(No::Array) } else { Ok(()) }
    }

    /// Scrive in una cella come lo farebbe una persona.
    pub fn enter(&mut self, sheet: u16, at: At, text: &str) -> Result<(), No> {
        let at = self.sheets[sheet as usize].whole(at).from;
        if text == self.text(sheet, at) {
            return Ok(());
        }
        self.free(sheet, Area::one(at))?;
        let cell = self.typed(sheet, at, text)?;
        self.edit(vec![Op::Put(sheet, at, cell)], (sheet, Area::one(at)));
        Ok(())
    }

    /// Le celle di un riquadro che ci sono, senza superare ciò che si può toccare in un colpo.
    fn there(&self, sheet: u16, a: Area) -> Vec<(At, Cell)> {
        self.sheets[sheet as usize].each(a).map(|(at, c)| (at, c.clone())).collect()
    }

    /// Svuota le celle, ma non il loro aspetto.
    pub fn clear(&mut self, sheet: u16, a: Area) -> Result<(), No> {
        self.free(sheet, a)?;
        let ops = self.there(sheet, a).into_iter().filter(|(_, c)| c.value != Value::Empty || c.formula.is_some()).map(|(at, c)| Op::Put(sheet, at, Some(Cell { value: Value::Empty, formula: None, ..c }))).collect();
        self.edit(ops, (sheet, a));
        Ok(())
    }

    /// Cambia l'aspetto di un riquadro. Righe e colonne intere lo ricordano per le celle che verranno.
    pub fn restyle(&mut self, sheet: u16, a: Area, change: &dyn Fn(&mut Look)) -> Result<(), No> {
        let (rows, cols) = (a.to.row + 1 == ROWS, a.to.col + 1 == COLS);
        let mut ops = Vec::new();
        // Di solito gli aspetti diversi sono pochi: ognuno si cambia una volta.
        let mut seen: Vec<(u16, u16)> = Vec::new();
        let mut new = |book: &mut Self, old: u16| match seen.iter().find(|s| s.0 == old) {
            Some(s) => s.1,
            None => {
                let n = book.styles.with(old, change);
                seen.push((old, n));
                n
            }
        };
        if rows {
            let sheet_cols = self.sheets[sheet as usize].cols.clone();
            let cols = with_cols(&sheet_cols, a.from.col, a.to.col, &mut |l: Band| Band { style: Some(new(self, l.style.unwrap_or(0))), ..l });
            ops.push(Op::Cols(sheet, cols));
        } else if cols {
            if a.rows() > 10_000 {
                return Err(No::Big);
            }
            for row in a.from.row..=a.to.row {
                let look = self.sheets[sheet as usize].row(row).map_or(Band::default(), |r| r.look);
                let style = new(self, look.style.unwrap_or(0));
                ops.push(Op::Band(sheet, row, Band { style: Some(style), ..look }));
            }
        } else if a.rows() * a.cols() > MOST {
            return Err(No::Big);
        } else {
            for row in a.from.row..=a.to.row {
                for col in a.from.col..=a.to.col {
                    let at = At::new(row, col);
                    if self.sheets[sheet as usize].cell(at).is_none() {
                        let old = self.sheets[sheet as usize].plain(at);
                        let style = new(self, old);
                        if style != old {
                            ops.push(Op::Put(sheet, at, Some(Cell { col, style, ..Cell::default() })));
                        }
                    }
                }
            }
        }
        for (at, c) in self.there(sheet, a) {
            let style = new(self, c.style);
            if style != c.style {
                ops.push(Op::Put(sheet, at, Some(Cell { style, ..c })));
            }
        }
        self.edit(ops, (sheet, a));
        Ok(())
    }

    /// Mette (o con un numero negativo toglie) righe o colonne.
    pub fn lines_at(&mut self, sheet: u16, rows: bool, at: u32, count: i32) -> Result<(), No> {
        let most = if rows { ROWS } else { COLS as u32 };
        let shift = Shift { rows, at, count };
        let s = &self.sheets[sheet as usize];
        if count > 0 {
            let last = if rows { s.rows.last().map_or(0, |r| r.at) } else { s.rows.iter().filter_map(|r| r.cells.last()).map(|c| c.col as u32).max().unwrap_or(0) };
            if last + count as u32 >= most {
                return Err(No::Edge);
            }
        }
        let (n, end) = (count.unsigned_abs(), at + count.unsigned_abs());
        for t in self.tables.iter().filter(|t| t.sheet == sheet) {
            let (from, to) = if rows { (t.area.from.row, t.area.to.row) } else { (t.area.from.col as u32, t.area.to.col as u32) };
            let head = from + if rows { t.header as u32 } else { 0 };
            let tail = to + 1 - if rows { t.totals as u32 } else { 0 };
            // Le colonne di una tabella hanno un nome, e la sua testa e i suoi totali non si toccano.
            let inside = if count > 0 { at > from && at <= to } else { at <= to && end > from };
            let fine = rows && if count > 0 { at >= head && at <= tail } else { at >= head && end <= tail && n < tail - head };
            if inside && !fine {
                return Err(No::Table);
            }
        }
        for m in self.arrays(sheet) {
            let (from, to) = if rows { (m.from.row, m.to.row) } else { (m.from.col as u32, m.to.col as u32) };
            if if count > 0 { at > from && at <= to } else { at <= to && end > from && !(at <= from && end > to) } {
                return Err(No::Array);
            }
        }
        let area = if rows { Area { from: At::new(at, 0), to: At::new((end - 1).min(ROWS - 1), COLS - 1) } } else { Area { from: At::new(0, at as u16), to: At::new(ROWS - 1, (end - 1).min(COLS as u32 - 1) as u16) } };
        let mut ops = vec![Op::Lines(sheet, shift)];
        // Le righe nuove si vestono come quella sopra.
        if count > 0 && at > 0 {
            let s = &self.sheets[sheet as usize];
            if rows {
                if let Some(r) = s.row(at - 1) {
                    for k in 0..n {
                        ops.extend(r.cells.iter().filter(|c| c.style != 0).map(|c| Op::Put(sheet, At::new(at + k, c.col), Some(Cell { col: c.col, style: c.style, ..Cell::default() }))));
                    }
                }
            } else {
                for r in &s.rows {
                    if let Ok(i) = r.cells.binary_search_by_key(&(at as u16 - 1), |c| c.col) {
                        let style = r.cells[i].style;
                        ops.extend((0..n as u16).filter(|_| style != 0).map(|k| Op::Put(sheet, At::new(r.at, at as u16 + k), Some(Cell { style, ..Cell::default() }))));
                    }
                }
            }
        }
        self.edit(ops, (sheet, area));
        Ok(())
    }

    pub fn copy(&self, sheet: u16, area: Area, cut: bool) -> Result<Clip, No> {
        let cells = self.there(sheet, area);
        if cells.len() > MOST { Err(No::Big) } else { Ok(Clip { sheet, area, cut, cells }) }
    }

    /// Incolla. Dice quale riquadro ha riempito. Di un taglio, le formule che lo guardavano lo seguono.
    pub fn paste(&mut self, clip: &Clip, sheet: u16, to: Area) -> Result<Area, No> {
        // Un riquadro più grande, se è un multiplo, si riempie di copie.
        let (h, w) = (clip.area.rows(), clip.area.cols());
        let times = |n: usize, size: usize| if !clip.cut && n % size == 0 { n / size } else { 1 };
        let (down, right) = (times(to.rows(), h), times(to.cols(), w));
        let last = (to.from.row as usize + h * down, to.from.col as usize + w * right);
        if last.0 > ROWS as usize || last.1 > COLS as usize {
            return Err(No::Edge);
        }
        if h * down * w * right > MOST && clip.cells.len() * down * right > MOST {
            return Err(No::Big);
        }
        let area = Area { from: to.from, to: At::new(last.0 as u32 - 1, last.1 as u16 - 1) };
        if self.sheets[sheet as usize].merged.iter().any(|m| m.meets(&area) && !(area.has(m.from) && area.has(m.to))) {
            return Err(No::Merged);
        }
        self.free(sheet, area)?;
        if clip.cut {
            self.free(clip.sheet, clip.area)?;
        }
        let mut ops = Vec::new();
        if clip.cut {
            ops.extend(clip.cells.iter().map(|(at, _)| Op::Put(clip.sheet, *at, None)));
            for &home in &self.tabs {
                for r in &self.sheets[home as usize].rows {
                    for c in &r.cells {
                        let at = At::new(r.at, c.col);
                        if home == clip.sheet && clip.area.has(at) || home == sheet && area.has(at) {
                            continue;
                        }
                        let Some(f) = &c.formula else { continue };
                        if sheet == clip.sheet {
                            if let Some(nodes) = followed(&f.nodes, home, sheet, clip.area, area.from) {
                                let f = self.formula(nodes, home, at, f.grid);
                                ops.push(Op::Put(home, at, Some(Cell { formula: Some(Rc::new(f)), ..c.clone() })));
                            }
                        }
                    }
                }
            }
        }
        // Prima si fa posto, poi si mette.
        ops.extend(self.there(sheet, area).into_iter().map(|(at, _)| Op::Put(sheet, at, None)));
        for (dr, dc) in (0..down).flat_map(|r| (0..right).map(move |c| (r, c))) {
            for (at, c) in &clip.cells {
                let new = At::new(area.from.row + (dr * h) as u32 + at.row - clip.area.from.row, area.from.col + (dc * w) as u16 + at.col - clip.area.from.col);
                ops.push(Op::Put(sheet, new, Some(self.carried(c, clip.sheet, *at, sheet, new, if clip.cut { Some((clip.area, area.from)) } else { None }))));
            }
        }
        let inside: Vec<Area> = self.sheets[clip.sheet as usize].merged.iter().filter(|m| clip.area.has(m.from) && clip.area.has(m.to)).copied().collect();
        let mut merged: Vec<Area> = self.sheets[sheet as usize].merged.iter().filter(|m| !m.meets(&area)).copied().collect();
        if clip.cut && sheet == clip.sheet {
            merged.retain(|m| !inside.contains(m));
        }
        for (dr, dc) in (0..down).flat_map(|r| (0..right).map(move |c| (r, c))) {
            let go = |a: At| At::new(area.from.row + (dr * h) as u32 + a.row - clip.area.from.row, area.from.col + (dc * w) as u16 + a.col - clip.area.from.col);
            merged.extend(inside.iter().map(|m| Area { from: go(m.from), to: go(m.to) }));
        }
        if merged != self.sheets[sheet as usize].merged {
            ops.push(Op::Merged(sheet, merged));
        }
        self.edit(ops, (sheet, area));
        Ok(area)
    }

    /// Una cella portata altrove, con la sua formula aggiustata.
    fn carried(&self, c: &Cell, from: u16, at: At, sheet: u16, new: At, cut: Option<(Area, At)>) -> Cell {
        let Some(f) = &c.formula else { return Cell { col: new.col, ..c.clone() } };
        if f.frozen {
            // Una formula che non sappiamo leggere si sposta, ma non si copia: di lei resta il valore.
            return Cell { col: new.col, formula: if cut.is_some() { c.formula.clone() } else { None }, ..c.clone() };
        }
        let mut nodes = match cut {
            // Tagliata, guarda le stesse celle di prima, salvo quelle venute via con lei.
            Some((area, to)) if from == sheet => followed(&f.nodes, from, from, area, to).unwrap_or_else(|| f.nodes.clone()),
            Some(_) => f.nodes.clone(),
            None => moved(&f.nodes, new.row as i32 - at.row as i32, new.col as i32 - at.col as i32),
        };
        if let (Some((area, _)), true) = (cut, from != sheet) {
            // In un altro foglio, ciò che è rimasto indietro va chiamato per nome.
            for n in &mut nodes {
                if let Node::Ref(r) = n {
                    if r.sheet == Ref::HERE && !(area.has(r.from) && area.has(r.to)) {
                        r.sheet = from;
                    }
                }
            }
        }
        let f = self.formula(nodes, sheet, new, f.grid);
        Cell { col: new.col, style: c.style, formula: Some(Rc::new(f)), value: Value::Empty }
    }

    /// Continua un riquadro fino a `to`, che lo contiene: copia le formule, e prosegue le serie di numeri e di date.
    pub fn fill(&mut self, sheet: u16, from: Area, to: Area) -> Result<(), No> {
        if to.rows().saturating_mul(to.cols()) > MOST {
            return Err(No::Big);
        }
        self.free(sheet, to)?;
        let down = to.rows() > from.rows();
        let mut ops = Vec::new();
        let lanes: Vec<u32> = if down { (from.from.col as u32..=from.to.col as u32).collect() } else { (from.from.row..=from.to.row).collect() };
        let (first, last) = if down { (from.from.row, from.to.row) } else { (from.from.col as u32, from.to.col as u32) };
        let n = (last - first + 1) as i64;
        let goal: Vec<u32> = if down { (to.from.row..=to.to.row).collect() } else { (to.from.col as u32..=to.to.col as u32).collect() };
        for lane in lanes {
            let at = |i: u32| if down { At::new(i, lane as u16) } else { At::new(lane, i as u16) };
            let source: Vec<Option<Cell>> = (first..=last).map(|i| self.sheets[sheet as usize].cell(at(i)).cloned()).collect();
            // Una serie: tutti numeri, a passi uguali; uno solo vale se è una data.
            let nums: Vec<f64> = source.iter().filter_map(|c| c.as_ref().filter(|c| c.formula.is_none()).and_then(|c| if let Value::Number(n) = c.value { Some(n) } else { None })).collect();
            let date = source[0].as_ref().is_some_and(|c| crate::format::is_date(&self.styles.get(c.style).code));
            let step = match &nums[..] {
                v if v.len() != source.len() => None,
                [_] => date.then_some(1.0),
                v => Some(v[1] - v[0]).filter(|s| v.windows(2).all(|w| crate::eval::alike(w[1], w[0] + s) || libm::fabs(w[1] - w[0] - s) < 1e-9 * libm::fabs(*s))),
            };
            for &i in goal.iter().filter(|i| **i < first || **i > last) {
                let k = i as i64 - first as i64;
                let from = k.rem_euclid(n);
                let cell = source[from as usize].as_ref().map(|c| match step {
                    Some(s) => Cell { col: at(i).col, value: (nums[0] + s * k as f64).into(), ..c.clone() },
                    None if c.formula.is_none() => Cell { col: at(i).col, value: next_text(&c.value, k.div_euclid(n)).unwrap_or(c.value.clone()), ..c.clone() },
                    None => self.carried(c, sheet, at(first + from as u32), sheet, at(i), None),
                });
                ops.push(Op::Put(sheet, at(i), cell));
            }
        }
        self.edit(ops, (sheet, to));
        Ok(())
    }

    /// Mette in ordine le righe di un riquadro secondo una colonna. Le celle vuote restano in fondo.
    pub fn sort(&mut self, sheet: u16, a: Area, col: u16, down: bool) -> Result<(), No> {
        let s = &self.sheets[sheet as usize];
        if s.merged.iter().any(|m| m.meets(&a)) {
            return Err(No::Merged);
        }
        let last = s.rows.last().map_or(a.from.row, |r| r.at.min(a.to.row)).max(a.from.row);
        let a = Area { from: a.from, to: At::new(last, a.to.col) };
        if self.arrays(sheet).iter().any(|m| m.meets(&a)) {
            return Err(No::Array);
        }
        if a.rows() > MOST {
            return Err(No::Big);
        }
        let mut lines: Vec<(u32, Value)> = (a.from.row..=a.to.row).map(|r| (r, s.value(At::new(r, col)).clone())).collect();
        let void = |v: &Value| matches!(v, Value::Empty);
        lines.sort_by(|x, y| {
            let o = crate::eval::order(&x.1, &y.1);
            void(&x.1).cmp(&void(&y.1)).then(if down && !void(&x.1) && !void(&y.1) { o.reverse() } else { o })
        });
        let mut ops = Vec::new();
        for (i, (old, _)) in lines.iter().enumerate() {
            let new = a.from.row + i as u32;
            if *old == new {
                continue;
            }
            for col in a.from.col..=a.to.col {
                let (from, to) = (At::new(*old, col), At::new(new, col));
                let cell = s.cell(from).map(|c| self.carried(c, sheet, from, sheet, to, None));
                if cell.is_some() || s.cell(to).is_some() {
                    ops.push(Op::Put(sheet, to, cell));
                }
            }
        }
        self.edit(ops, (sheet, a));
        Ok(())
    }

    pub fn merge(&mut self, sheet: u16, a: Area) -> Result<(), No> {
        if self.arrays(sheet).iter().any(|m| m.meets(&a)) {
            return Err(No::Array);
        }
        let s = &self.sheets[sheet as usize];
        let mut m: Vec<Area> = s.merged.iter().filter(|m| !m.meets(&a)).copied().collect();
        let mut ops = Vec::new();
        // Se c'era già, si divide. Altrimenti si unisce, e resta solo il primo contenuto.
        if !s.merged.iter().any(|m| m.meets(&a)) && !a.single() {
            m.push(a);
            let full: Vec<(At, Cell)> = self.there(sheet, a).into_iter().filter(|(_, c)| c.value != Value::Empty).collect();
            for (i, (at, c)) in full.into_iter().enumerate() {
                if at != a.from {
                    ops.push(Op::Put(sheet, at, Some(Cell { value: Value::Empty, formula: None, ..c.clone() })));
                    if i == 0 {
                        ops.push(Op::Put(sheet, a.from, Some(Cell { col: a.from.col, ..c })));
                    }
                }
            }
        }
        ops.push(Op::Merged(sheet, m));
        self.edit(ops, (sheet, a));
        Ok(())
    }

    /// Cambia le misure di righe o colonne vicine.
    pub fn resize(&mut self, sheet: u16, rows: bool, from: u32, to: u32, change: &dyn Fn(&mut Band)) -> Result<(), No> {
        let mut changed = |mut b: Band| {
            change(&mut b);
            b
        };
        let s = &self.sheets[sheet as usize];
        let (ops, area) = if rows {
            if to - from > 10_000 {
                return Err(No::Big);
            }
            ((from..=to).map(|r| Op::Band(sheet, r, changed(s.row(r).map_or(Band::default(), |r| r.look)))).collect(), Area { from: At::new(from, 0), to: At::new(to, COLS - 1) })
        } else {
            (vec![Op::Cols(sheet, with_cols(&s.cols, from as u16, to as u16, &mut changed))], Area { from: At::new(0, from as u16), to: At::new(ROWS - 1, to as u16) })
        };
        self.edit(ops, (sheet, area));
        Ok(())
    }

    pub fn freeze(&mut self, sheet: u16, rows: u32, cols: u16) {
        self.edit(vec![Op::Frozen(sheet, (rows, cols))], (sheet, Area::default()));
    }

    /// Un nome che un foglio può avere.
    fn named(&self, name: &str, but: Option<u16>) -> Result<Rc<str>, No> {
        use crate::formula::Sheets;
        let name = name.trim();
        let bad = name.is_empty() || name.chars().count() > 31 || name.contains(['\\', '/', '?', '*', '[', ']', ':']) || name.starts_with('\'') || name.ends_with('\'');
        if bad || self.find(name).is_some_and(|s| Some(s) != but) { Err(No::Name) } else { Ok(name.into()) }
    }

    /// Un foglio nuovo, in fondo. Dice quale.
    pub fn add_sheet(&mut self) -> u16 {
        let stem = if self.tongue == Tongue::It { "Foglio" } else { "Sheet" };
        let name = (1..).map(|n| format!("{stem}{n}")).find_map(|n| self.named(&n, None).ok()).unwrap_or_else(|| stem.into());
        let n = self.sheets.len() as u16;
        self.sheets.push(Sheet { name, touched: true, ..Sheet::default() });
        let mut tabs = self.tabs.clone();
        tabs.push(n);
        self.edit(vec![Op::Tabs(tabs)], (n, Area::default()));
        n
    }

    /// Toglie un foglio, se non è l'ultimo.
    pub fn drop_sheet(&mut self, sheet: u16) -> bool {
        let tabs: Vec<u16> = self.tabs.iter().copied().filter(|t| *t != sheet).collect();
        let last = !tabs.iter().any(|t| !self.sheets[*t as usize].hidden);
        if !last {
            self.edit(vec![Op::Tabs(tabs)], (sheet, Area::default()));
        }
        !last
    }

    /// Sposta un foglio fra gli altri.
    pub fn move_sheet(&mut self, sheet: u16, to: usize) {
        let mut tabs: Vec<u16> = self.tabs.iter().copied().filter(|t| *t != sheet).collect();
        tabs.insert(to.min(tabs.len()), sheet);
        if tabs != self.tabs {
            self.edit(vec![Op::Tabs(tabs)], (sheet, Area::default()));
        }
    }

    pub fn rename_sheet(&mut self, sheet: u16, name: &str) -> Result<(), No> {
        let name = self.named(name, Some(sheet))?;
        if name != self.sheets[sheet as usize].name {
            self.edit(vec![Op::Rename(sheet, name)], (sheet, Area::default()));
        }
        Ok(())
    }
}

/// Le colonne con un pezzo cambiato.
fn with_cols(cols: &[Cols], from: u16, to: u16, change: &mut dyn FnMut(Band) -> Band) -> Vec<Cols> {
    let mut out: Vec<Cols> = Vec::new();
    let mut push = |c: Cols| {
        match out.last_mut() {
            Some(l) if l.look == c.look && l.to + 1 == c.from => l.to = c.to,
            _ if c.look == Band::default() => {}
            _ => out.push(c),
        }
    };
    let mut at = from;
    // Prima ciò che sta davanti, poi il pezzo, poi il resto.
    for c in cols.iter().filter(|c| c.from < from) {
        push(Cols { to: c.to.min(from - 1), ..*c });
    }
    while at <= to {
        let here = cols.iter().find(|c| (c.from..=c.to).contains(&at)).copied();
        let end = here.map_or_else(|| cols.iter().map(|c| c.from).filter(|f| *f > at).min().map_or(to, |n| (n - 1).min(to)), |c| c.to.min(to));
        push(Cols { from: at, to: end, look: change(here.map_or(Band::default(), |c| c.look)) });
        at = end + 1;
    }
    for c in cols.iter().filter(|c| c.to > to) {
        push(Cols { from: c.from.max(to + 1), ..*c });
    }
    out
}

/// Il testo dentro un `<f>` del file.
fn raw_text(raw: &str) -> String {
    let body = raw.split_once('>').map_or("", |r| r.1).split("</").next().unwrap_or("");
    rusty_zip::xml::plain(body).into_owned()
}

/// Un testo che finisce con un numero va avanti: `Rata 1`, `Rata 2`.
fn next_text(v: &Value, k: i64) -> Option<Value> {
    let Value::Text(s) = v else { return None };
    let stem = s.trim_end_matches(|c: char| c.is_ascii_digit());
    let n: i64 = s[stem.len()..].parse().ok().filter(|n| *n < 1 << 40)?;
    let wide = if s[stem.len()..].starts_with('0') { s.len() - stem.len() } else { 0 };
    Some(format!("{stem}{:0wide$}", (n + k).max(0)).into())
}

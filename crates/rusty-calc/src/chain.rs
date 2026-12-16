//! Chi va ricalcolato, e in che ordine.

use crate::{
    book::{Book, Formula},
    eval::{Eval, cross, single},
    formula::{Node, Op, end},
    func::{Func, Kind},
    place::{Area, At, COLS, ROWS, Ref},
    value::{Fault, Value},
};
use alloc::{collections::BTreeMap, rc::Rc, vec, vec::Vec};

#[derive(Debug, Clone)]
struct Link {
    sheet: u16,
    at: At,
    formula: Rc<Formula>,
    /// Ha bisogno di sé stessa.
    cycle: bool,
}

/// Le formule, ognuna dopo quelle che le servono.
#[derive(Debug, Default)]
pub struct Chain {
    links: Vec<Link>,
    ready: bool,
}

impl Chain {
    /// Le formule sono cambiate: l'ordine va rifatto.
    pub fn stale(&mut self) {
        self.ready = false;
    }
    pub fn len(&self) -> usize {
        self.links.len()
    }
}

/// Dove sono cambiati dei valori: per ogni colonna, dalla riga alla riga. Dentro ce ne può stare qualcuno che non è cambiato.
#[derive(Debug, Default)]
pub struct Changed {
    spans: BTreeMap<(u16, u16), (u32, u32)>,
    pub all: bool,
}

impl Changed {
    pub fn add(&mut self, sheet: u16, at: At) {
        self.area(sheet, Area::one(at));
    }
    pub fn area(&mut self, sheet: u16, a: Area) {
        for col in a.from.col..=a.to.col {
            let s = self.spans.entry((sheet, col)).or_insert((a.from.row, a.to.row));
            *s = (s.0.min(a.from.row), s.1.max(a.to.row));
        }
    }
    fn meets(&self, sheet: u16, a: &Area) -> bool {
        self.spans.range((sheet, a.from.col)..=(sheet, a.to.col)).any(|(_, s)| s.0 <= a.to.row && a.from.row <= s.1)
    }
}

/// Il suo riquadro si scopre solo facendo il conto.
fn roaming(f: &Formula) -> bool {
    f.restless && f.nodes.iter().any(|n| matches!(n, Node::Call(Func::Offset | Func::Indirect, _)))
}

/// Da dove si guarda un pezzo di formula.
#[derive(Clone, Copy)]
struct View {
    sheet: u16,
    at: At,
    /// Ci vuole un valore solo.
    one: bool,
    grid: bool,
    /// Quanti nomi uno dentro l'altro.
    deep: u8,
}

impl Book {
    /// Prepara una formula che sta in una cella.
    pub(crate) fn formula(&self, nodes: Vec<Node>, sheet: u16, at: At, grid: bool) -> Formula {
        let (mut needs, mut restless) = (Vec::new(), false);
        self.needs(&nodes, 0, View { sheet, at, one: true, grid, deep: 0 }, &mut needs, &mut restless);
        if nodes.contains(&Node::Two(Op::Span)) {
            // Fra i due capi c'è tutto quello che sta in mezzo.
            for i in 0..needs.len() {
                let (s, a) = needs[i];
                needs[0] = if needs[0].0 == s { (s, needs[0].1.with(&a)) } else { needs[0] };
            }
        }
        Formula { nodes, needs, raw: None, restless, grid, frozen: false, size: (1, 1) }
    }

    /// Le celle che servono al pezzo che comincia in `at`. Dice dove finisce.
    fn needs(&self, nodes: &[Node], at: usize, v: View, out: &mut Vec<(u16, Area)>, restless: &mut bool) -> usize {
        let Some(node) = nodes.get(at) else { return at };
        let mut add = |sheet: u16, a: Area| {
            // Di una colonna intera, dove ci vuole un valore solo, conta la cella sulla stessa riga: le altre non c'entrano.
            let a = if v.one && !v.grid { cross(&a, v.at).map(Area::one) } else { Some(a) };
            if let Some(one) = a.map(|a| (sheet, a)).filter(|o| !out.contains(o)) {
                out.push(one);
            }
        };
        match node {
            Node::Ref(r) => add(if r.sheet == Ref::HERE { v.sheet } else { r.sheet }, r.area()),
            Node::Table(p) => {
                if let Some((s, a)) = self.part(p, v.sheet, v.at) {
                    add(s, a);
                }
            }
            Node::Name(n) => {
                if let Some(nodes) = self.defined(n, v.sheet).and_then(|n| n.nodes.as_ref()).filter(|_| v.deep < 8) {
                    self.needs(nodes, 0, View { deep: v.deep + 1, ..v }, out, restless);
                }
            }
            Node::Plus | Node::Paren => return self.needs(nodes, at + 1, v, out, restless),
            Node::Minus | Node::Percent => return self.needs(nodes, at + 1, View { one: true, ..v }, out, restless),
            Node::Two(op) => {
                let v = View { one: *op != Op::Span, ..v };
                let next = self.needs(nodes, at + 1, v, out, restless);
                return self.needs(nodes, next, v, out, restless);
            }
            Node::Array(r, c) => return (0..*r as usize * *c as usize).fold(at + 1, |at, _| self.needs(nodes, at, View { one: true, ..v }, out, restless)),
            Node::Call(f, n) => {
                *restless |= f.restless();
                let mut next = at + 1;
                for i in 0..*n as usize {
                    let first = next;
                    let v = match f.kind() {
                        // Di questi conta il posto, non cosa c'è dentro.
                        _ if matches!(f, Func::Row | Func::Column | Func::Rows | Func::Columns) => {
                            next = end(nodes, next);
                            continue;
                        }
                        Kind::Each => View { one: true, ..v },
                        Kind::Grid => View { one: false, grid: true, ..v },
                        Kind::Whole => View { one: single(*f, i), ..v },
                        Kind::Lazy => View { one: v.one || i == 0, ..v },
                    };
                    next = self.needs(nodes, next, v, out, restless);
                    if let (Func::SumIf | Func::AverageIf, 2, Some(Node::Ref(sum)), Some(Node::Ref(test))) = (f, i, nodes.get(first), nodes.get(at + 1)) {
                        // Quello da sommare è grande quanto quello da guardare, anche se ne dice solo l'inizio.
                        let (a, t) = (sum.area().from, test.area());
                        let to = At::new((a.row + t.to.row - t.from.row).min(ROWS - 1), (a.col + t.to.col - t.from.col).min(COLS - 1));
                        let one = (if sum.sheet == Ref::HERE { v.sheet } else { sum.sheet }, Area { from: a, to });
                        if !out.contains(&one) {
                            out.push(one);
                        }
                    }
                }
                return next;
            }
            Node::Stranger(..) => return (at + 1..end(nodes, at)).fold(at + 1, |next, _| if next < end(nodes, at) { self.needs(nodes, next, View { one: false, ..v }, out, restless) } else { next }),
            Node::Num(_) | Node::Text(_) | Node::Bool(_) | Node::Err(_) | Node::Nothing => {}
        }
        at + 1
    }

    /// Rifà l'ordine: ogni formula dopo quelle che guarda.
    fn arrange(&mut self) {
        self.measure();
        let mut links: Vec<Link> = Vec::new();
        for &s in &self.tabs {
            for r in &self.sheets[s as usize].rows {
                links.extend(r.cells.iter().filter_map(|c| c.formula.as_ref().filter(|f| !f.frozen).map(|f| Link { sheet: s, at: At::new(r.at, c.col), formula: f.clone(), cycle: false })));
            }
        }
        // Per colonne: i riquadri sono quasi sempre alti e stretti.
        let key = |l: &Link| (l.sheet, l.at.col, l.at.row);
        links.sort_unstable_by_key(key);
        let n = links.len();
        // Il prossimo che non è ancora a posto: chi lo è si salta a colpo sicuro.
        let mut next: Vec<u32> = (0..=n as u32).collect();
        fn skip(next: &mut [u32], mut i: usize) -> usize {
            while next[i] as usize != i {
                next[i] = next[next[i] as usize];
                i = next[i] as usize;
            }
            i
        }
        struct Frame {
            link: usize,
            need: usize,
            col: u32,
            pos: usize,
        }
        let mut open = vec![false; n];
        let mut out: Vec<u32> = Vec::with_capacity(n);
        let mut stack: Vec<Frame> = Vec::new();
        const FRESH: u32 = u32::MAX;
        for first in 0..n {
            if next[first] as usize != first {
                continue;
            }
            stack.push(Frame { link: first, need: 0, col: FRESH, pos: 0 });
            open[first] = true;
            while let Some(f) = stack.last_mut() {
                let formula = &links[f.link].formula;
                let mut child = None;
                while let Some((sheet, area)) = formula.needs.get(f.need) {
                    let area = self.clip(*area);
                    if f.col == FRESH {
                        f.col = area.from.col as u32;
                        f.pos = links.partition_point(|l| key(l) < (*sheet, area.from.col, area.from.row));
                    }
                    if f.col > area.to.col as u32 {
                        (f.need, f.col) = (f.need + 1, FRESH);
                        continue;
                    }
                    let i = skip(&mut next, f.pos);
                    match links.get(i) {
                        Some(l) if l.sheet == *sheet && l.at.col as u32 == f.col && l.at.row <= area.to.row => {
                            f.pos = i + 1;
                            child = Some(i);
                            break;
                        }
                        // La colonna è finita: alla prossima che ha formule.
                        Some(l) if l.sheet == *sheet && l.at.col <= area.to.col => {
                            f.col = (l.at.col as u32).max(f.col + 1);
                            f.pos = links.partition_point(|l| key(l) < (*sheet, f.col as u16, area.from.row));
                        }
                        _ => f.col = area.to.col as u32 + 1,
                    }
                }
                let here = f.link;
                match child {
                    Some(c) if open[c] => {
                        // Un giro: tutti quelli da lì in poi ci sono dentro.
                        for f in stack.iter().rev() {
                            links[f.link].cycle = true;
                            if f.link == c {
                                break;
                            }
                        }
                    }
                    Some(c) => {
                        open[c] = true;
                        stack.push(Frame { link: c, need: 0, col: FRESH, pos: 0 });
                    }
                    None => {
                        open[here] = false;
                        next[here] = here as u32 + 1;
                        out.push(here as u32);
                        stack.pop();
                    }
                }
            }
        }
        let mut links: Vec<Option<Link>> = links.into_iter().map(Some).collect();
        self.chain.links = out.into_iter().filter_map(|i| links[i as usize].take()).collect();
        self.chain.ready = true;
    }

    /// Rifà i conti che dipendono da ciò che è cambiato. Dice quante formule ha calcolato.
    pub fn recalc(&mut self, mut changed: Changed) -> usize {
        if !self.chain.ready {
            self.arrange();
        }
        let links = core::mem::take(&mut self.chain.links);
        let mut count = 0;
        // Chi guarda riquadri che si scoprono strada facendo può aver bisogno di un altro giro. Se non si ferma, si morde la coda.
        const LAST: usize = 12;
        for pass in 0..=LAST {
            let (mut again, mut any) = (false, false);
            let all = changed.all && pass == 0;
            for l in &links {
                let f = &l.formula;
                let roams = roaming(f);
                any |= roams;
                if !all && !(f.restless && (pass == 0 || roams)) && !changed.meets(l.sheet, &Area::one(l.at)) && !f.needs.iter().any(|(s, a)| changed.meets(*s, a)) {
                    continue;
                }
                count += 1;
                let new = if l.cycle || pass == LAST && roams { Value::Error(Fault::Cycle) } else { Eval::new(self, l.sheet, l.at, f.grid).result(&f.nodes) };
                if let Some(c) = self.sheets[l.sheet as usize].cell_mut(l.at) {
                    if c.value != new {
                        c.value = new;
                        changed.add(l.sheet, l.at);
                        self.sheets[l.sheet as usize].touched |= !f.restless;
                        again = true;
                    }
                }
            }
            if !again || !any {
                break;
            }
        }
        self.chain.links = links;
        count
    }

    /// Rifà tutti i conti.
    pub fn recalc_all(&mut self) -> usize {
        self.recalc(Changed { all: true, ..Changed::default() })
    }
}

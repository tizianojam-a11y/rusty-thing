//! Le formule: da testo a nodi e ritorno, nella lingua di chi scrive o in quella dei file.

use crate::{
    func::Func,
    place::{Area, At, COLS, Ref, Shift},
    value::{Fault, Tongue, plain},
};
use alloc::{rc::Rc, string::String, vec::Vec};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Join,
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    /// I due punti fra due riferimenti da calcolare: `A1:INDICE(...)`.
    Span,
}

impl Op {
    const ALL: [(Self, &'static str, u8); 12] = [
        // Prima quelli di due lettere: `<=` non è `<`.
        (Self::Ne, "<>", 1),
        (Self::Le, "<=", 1),
        (Self::Ge, ">=", 1),
        (Self::Eq, "=", 1),
        (Self::Lt, "<", 1),
        (Self::Gt, ">", 1),
        (Self::Join, "&", 2),
        (Self::Add, "+", 3),
        (Self::Sub, "-", 3),
        (Self::Mul, "*", 4),
        (Self::Div, "/", 4),
        (Self::Pow, "^", 5),
    ];

    fn sign(self) -> &'static str {
        Self::ALL.iter().find(|o| o.0 == self).map_or(":", |o| o.1)
    }
}

/// Un pezzo di formula. Stanno in fila, ognuno seguito dai suoi: `1+2` è `Two(Add) Num(1) Num(2)`.
#[derive(Clone, PartialEq, Debug)]
pub enum Node {
    Num(f64),
    Text(Rc<str>),
    Bool(bool),
    Err(Fault),
    /// Un argomento lasciato vuoto.
    Nothing,
    Ref(Ref),
    Name(Rc<str>),
    Table(Rc<Part>),
    Minus,
    Plus,
    Percent,
    /// Le parentesi di chi ha scritto: si tengono.
    Paren,
    Two(Op),
    Call(Func, u8),
    /// Una funzione che non conosciamo.
    Stranger(Rc<str>, u8),
    /// Una matrice di costanti: righe e colonne.
    Array(u16, u16),
}

impl Node {
    /// Quanti pezzi gli stanno sotto.
    pub fn children(&self) -> usize {
        match self {
            Self::Minus | Self::Plus | Self::Percent | Self::Paren => 1,
            Self::Two(_) => 2,
            Self::Call(_, n) | Self::Stranger(_, n) => *n as usize,
            Self::Array(r, c) => *r as usize * *c as usize,
            _ => 0,
        }
    }
}

/// Dove finisce il pezzo che comincia a `at`.
pub fn end(nodes: &[Node], mut at: usize) -> usize {
    let mut open = 1;
    while open > 0 && at < nodes.len() {
        open += nodes[at].children();
        open -= 1;
        at += 1;
    }
    at
}

/// Un pezzo di tabella: `Spese[Totale]`, `[@Prezzo]`, `Spese[[#Totals],[Saldo]]`.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Part {
    /// Senza nome, è la tabella in cui sta la formula.
    pub table: Option<Rc<str>>,
    pub rows: u8,
    /// Dalla colonna alla colonna.
    pub cols: Option<(Rc<str>, Rc<str>)>,
}

impl Part {
    pub const HEADERS: u8 = 1;
    pub const DATA: u8 = 2;
    pub const TOTALS: u8 = 4;
    pub const ROW: u8 = 8;
    const WORDS: [(&'static str, u8); 5] = [("#Headers", 1), ("#Data", 2), ("#Totals", 4), ("#This Row", 8), ("#All", 7)];

    /// Il pezzo fra parentesi quadre in testa a `text`, e quanto è lungo.
    fn parse(table: Option<Rc<str>>, text: &str) -> Option<(Self, usize)> {
        // Fino alla parentesi che chiude la prima; un apice protegge la lettera dopo.
        let (mut deep, mut skip, mut len) = (0, false, 0);
        for (i, c) in text.char_indices() {
            match c {
                _ if skip => skip = false,
                '\'' => skip = true,
                '[' => deep += 1,
                ']' => deep -= 1,
                _ => {}
            }
            if deep == 0 {
                len = i + 1;
                break;
            }
        }
        let inside = text.get(1..len.checked_sub(1)?)?.trim();
        let mut part = Self { table, rows: 0, cols: None };
        let plain = |s: &str| -> Rc<str> {
            let (mut out, mut skip) = (String::new(), false);
            for c in s.chars() {
                if c == '\'' && !skip {
                    skip = true;
                } else {
                    out.push(c);
                    skip = false;
                }
            }
            out.into()
        };
        let item = |part: &mut Self, s: &str, joined: bool| -> Option<()> {
            if let Some(w) = Self::WORDS.iter().find(|w| w.0.eq_ignore_ascii_case(s.trim())) {
                part.rows |= w.1;
            } else if joined {
                part.cols.as_mut()?.1 = plain(s);
            } else if part.cols.is_none() {
                part.cols = Some((plain(s), plain(s)));
            } else {
                return None;
            }
            Some(())
        };
        let inside = match inside.strip_prefix('@') {
            Some(rest) => {
                part.rows = Self::ROW;
                rest
            }
            None => inside,
        };
        if inside.starts_with('[') {
            let (mut rest, mut joined) = (inside, false);
            while let Some(s) = rest.strip_prefix('[') {
                let mut skip = false;
                let close = s.char_indices().find(|(_, c)| {
                    let hit = *c == ']' && !skip;
                    skip = *c == '\'' && !skip;
                    hit
                })?;
                item(&mut part, &s[..close.0], joined)?;
                rest = s[close.0 + 1..].trim_start();
                joined = rest.starts_with(':');
                rest = rest.trim_start_matches([':', ',', ';', ' ']);
            }
            if !rest.is_empty() {
                return None;
            }
        } else if !inside.is_empty() {
            item(&mut part, inside, false)?;
        }
        if part.rows == 0 {
            part.rows = Self::DATA;
        }
        Some((part, len))
    }

    fn write(&self, out: &mut String) {
        if let Some(t) = &self.table {
            out.push_str(t);
        }
        let name = |out: &mut String, s: &str| {
            out.push('[');
            for c in s.chars() {
                if matches!(c, '[' | ']' | '#' | '\'') {
                    out.push('\'');
                }
                out.push(c);
            }
            out.push(']');
        };
        let range = |out: &mut String, (a, b): &(Rc<str>, Rc<str>)| {
            name(out, a);
            if a != b {
                out.push(':');
                name(out, b);
            }
        };
        match (&self.cols, self.rows) {
            (Some(c), Self::DATA) if c.0 == c.1 => return name(out, &c.0),
            (None, Self::DATA) => return out.push_str("[]"),
            _ => {}
        }
        out.push('[');
        let mut words: Vec<&str> = Vec::new();
        if self.rows == 7 {
            words.push("#All");
        } else if self.rows != Self::DATA {
            words.extend(Self::WORDS[..4].iter().filter(|w| self.rows & w.1 != 0).map(|w| w.0));
        }
        let single = words.len() == 1 && self.cols.is_none();
        for (i, w) in words.iter().enumerate() {
            if single {
                out.push_str(w);
            } else {
                out.push_str(if i > 0 { ",[" } else { "[" });
                out.push_str(w);
                out.push(']');
            }
        }
        if let Some(c) = &self.cols {
            if !words.is_empty() {
                out.push(',');
            }
            range(out, c);
        }
        out.push(']');
    }
}

/// I fogli, per nome e per numero.
pub trait Sheets {
    fn find(&self, name: &str) -> Option<u16>;
    fn name(&self, sheet: u16) -> &str;
}

/// Un libro di un foglio solo, per le prove.
pub struct Alone;
impl Sheets for Alone {
    fn find(&self, _: &str) -> Option<u16> {
        None
    }
    fn name(&self, _: u16) -> &str {
        ""
    }
}

/// Dove una formula smette di avere senso, in byte.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Wrong(pub usize);

/// Legge una formula, senza l'uguale davanti.
pub fn parse(text: &str, t: Tongue, sheets: &dyn Sheets) -> Result<Vec<Node>, Wrong> {
    let mut p = Parser { text, at: 0, out: Vec::new(), t, sheets, deep: 0 };
    p.expr(1)?;
    p.blank();
    if p.at < text.len() || p.out.len() > 8192 { Err(Wrong(p.at)) } else { Ok(p.out) }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    out: Vec<Node>,
    t: Tongue,
    sheets: &'a dyn Sheets,
    deep: usize,
}

/// Quante parentesi e funzioni una dentro l'altra.
const DEEP: usize = 64;

fn letter(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '$' | '\\' | '?')
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }
    fn blank(&mut self) {
        let r = self.rest();
        self.at += r.len() - r.trim_start().len();
    }
    fn eat(&mut self, what: &str) -> bool {
        self.blank();
        let is = self.rest().starts_with(what);
        self.at += if is { what.len() } else { 0 };
        is
    }
    fn wrong<T>(&self) -> Result<T, Wrong> {
        Err(Wrong(self.at))
    }

    fn expr(&mut self, least: u8) -> Result<(), Wrong> {
        self.deep += 1;
        if self.deep > DEEP {
            return self.wrong();
        }
        let start = self.out.len();
        self.unary()?;
        loop {
            self.blank();
            let Some((op, sign, power)) = Op::ALL.into_iter().find(|o| self.rest().starts_with(o.1)).filter(|o| o.2 >= least) else { break };
            self.at += sign.len();
            self.out.insert(start, Node::Two(op));
            self.expr(power + 1)?;
        }
        self.deep -= 1;
        Ok(())
    }

    fn unary(&mut self) -> Result<(), Wrong> {
        let mut signs = 0;
        while self.eat("-") || self.eat("+") {
            signs += 1;
            if signs > DEEP {
                return self.wrong();
            }
            self.out.push(if self.text[..self.at].ends_with('-') { Node::Minus } else { Node::Plus });
        }
        let start = self.out.len();
        self.primary()?;
        while self.rest().starts_with(':') && matches!(self.out[start], Node::Ref(_) | Node::Name(_) | Node::Paren | Node::Call(..) | Node::Two(Op::Span)) {
            self.at += 1;
            self.out.insert(start, Node::Two(Op::Span));
            self.primary()?;
        }
        while self.eat("%") {
            self.out.insert(start, Node::Percent);
        }
        Ok(())
    }

    fn primary(&mut self) -> Result<(), Wrong> {
        self.blank();
        let rest = self.rest();
        let Some(c) = rest.chars().next() else { return self.wrong() };
        match c {
            '(' => {
                self.at += 1;
                self.out.push(Node::Paren);
                self.expr(1)?;
                if self.eat(")") { Ok(()) } else { self.wrong() }
            }
            '"' => {
                let s = self.quoted('"')?;
                self.out.push(Node::Text(s.into()));
                Ok(())
            }
            '#' => {
                let Some((f, len)) = Fault::ALL.iter().find_map(|f| [f.name(self.t), f.name(Tongue::File)].into_iter().find(|n| rest.get(..n.len()).is_some_and(|r| r.eq_ignore_ascii_case(n))).map(|n| (*f, n.len()))) else {
                    return self.wrong();
                };
                self.at += len;
                self.out.push(Node::Err(f));
                Ok(())
            }
            '{' => self.array(),
            '\'' => {
                let name = self.quoted('\'')?;
                if !self.rest().starts_with('!') {
                    return self.wrong();
                }
                self.sheet(&name)
            }
            '[' => self.part(None),
            c if c.is_ascii_digit() || c == self.t.point() => {
                // `2:5` sono righe intere.
                let word = rest.find(|c: char| !c.is_ascii_digit() && c != ':' && c != '$').map_or(rest, |i| &rest[..i]);
                if let Some(r) = Some(word).filter(|w| w.contains(':')).and_then(Ref::parse) {
                    self.at += word.len();
                    self.out.push(Node::Ref(r));
                    return Ok(());
                }
                self.number()
            }
            c if letter(c) => self.word(),
            _ => self.wrong(),
        }
    }

    /// Un testo fra due `q`, dove due di fila ne valgono uno.
    fn quoted(&mut self, q: char) -> Result<String, Wrong> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let rest = self.rest();
            let Some(i) = rest.find(q) else { return self.wrong() };
            out.push_str(&rest[..i]);
            self.at += i + 1;
            if !self.rest().starts_with(q) {
                return Ok(out);
            }
            out.push(q);
            self.at += 1;
        }
    }

    fn number(&mut self) -> Result<(), Wrong> {
        let rest = self.rest();
        let b = rest.as_bytes();
        let mut i = 0;
        let mut clean = String::new();
        let run = |i: &mut usize, clean: &mut String| {
            let from = *i;
            while b.get(*i).is_some_and(u8::is_ascii_digit) {
                clean.push(b[*i] as char);
                *i += 1;
            }
            *i > from
        };
        let whole = run(&mut i, &mut clean);
        let mut part = false;
        if b.get(i) == Some(&(self.t.point() as u8)) {
            i += 1;
            clean.push('.');
            part = run(&mut i, &mut clean);
        }
        if !whole && !part {
            return self.wrong();
        }
        if matches!(b.get(i), Some(b'e' | b'E')) {
            let (back, len) = (i, clean.len());
            clean.push('e');
            i += 1;
            if let Some(s) = b.get(i).filter(|c| matches!(c, b'+' | b'-')) {
                clean.push(*s as char);
                i += 1;
            }
            if !run(&mut i, &mut clean) {
                i = back;
                clean.truncate(len);
            }
        }
        match clean.parse::<f64>() {
            Ok(n) if n.is_finite() => {
                self.at += i;
                self.out.push(Node::Num(n));
                Ok(())
            }
            _ => self.wrong(),
        }
    }

    fn array(&mut self) -> Result<(), Wrong> {
        self.at += 1;
        let start = self.out.len();
        self.out.push(Node::Array(0, 0));
        let across = if self.t == Tongue::It { "\\" } else { "," };
        let (mut rows, mut cols, mut here) = (1u16, 0u16, 0u16);
        loop {
            let minus = self.eat("-");
            self.blank();
            let from = self.out.len();
            self.primary()?;
            match &mut self.out[from..] {
                [Node::Num(n)] => *n = if minus { -*n } else { *n },
                [Node::Text(_) | Node::Bool(_) | Node::Err(_)] if !minus => {}
                _ => return self.wrong(),
            }
            here += 1;
            if here > 1024 || rows > 1024 {
                return self.wrong();
            }
            if self.eat(across) {
                continue;
            }
            if cols != 0 && here != cols {
                return self.wrong();
            }
            cols = here;
            // In italiano le righe si dividono col punto e virgola, o col punto come fa Excel su certi computer.
            if self.eat(";") || self.t == Tongue::It && self.eat(".") {
                (rows, here) = (rows + 1, 0);
                continue;
            }
            if !self.eat("}") {
                return self.wrong();
            }
            self.out[start] = Node::Array(rows, cols);
            return Ok(());
        }
    }

    fn part(&mut self, table: Option<Rc<str>>) -> Result<(), Wrong> {
        let Some((p, len)) = Part::parse(table, self.rest()) else { return self.wrong() };
        self.at += len;
        self.out.push(Node::Table(Rc::new(p)));
        Ok(())
    }

    /// Ciò che segue il nome di un foglio e il punto esclamativo.
    fn sheet(&mut self, name: &str) -> Result<(), Wrong> {
        let Some(n) = self.sheets.find(name) else { return self.wrong() };
        self.at += 1;
        if self.rest().get(..5).is_some_and(|s| s == "#REF!" || s == "#RIF!") {
            self.at += 5;
            self.out.push(Node::Err(Fault::Ref));
            return Ok(());
        }
        let Some((r, len)) = self.reference() else { return self.wrong() };
        self.at += len;
        self.out.push(Node::Ref(Ref { sheet: n, ..r }));
        Ok(())
    }

    /// Il riferimento più lungo che comincia qui.
    fn reference(&self) -> Option<(Ref, usize)> {
        let rest = self.rest();
        let word = |s: &str| s.find(|c: char| !letter(c)).unwrap_or(s.len());
        let a = word(rest);
        if rest[a..].starts_with(':') {
            let b = a + 1 + word(&rest[a + 1..]);
            if let Some(r) = Ref::parse(&rest[..b]) {
                return Some((r, b));
            }
        }
        Ref::parse(&rest[..a]).map(|r| (r, a))
    }

    fn word(&mut self) -> Result<(), Wrong> {
        let rest = self.rest();
        let len = rest.find(|c: char| !letter(c)).unwrap_or(rest.len());
        let (word, next) = rest.split_at(len);
        if next.starts_with('!') {
            self.at += len;
            return self.sheet(word);
        }
        if next.starts_with('(') {
            self.at += len + 1;
            return self.call(word);
        }
        if next.starts_with('[') {
            self.at += len;
            return self.part(Some(word.into()));
        }
        if let Some((r, len)) = self.reference() {
            self.at += len;
            self.out.push(Node::Ref(r));
            return Ok(());
        }
        // Un nome non comincia con una cifra e non ha dollari.
        if word.contains('$') {
            return self.wrong();
        }
        self.at += len;
        let truth = [true, false].into_iter().find(|b| self.t.truth(*b).eq_ignore_ascii_case(word) || Tongue::File.truth(*b).eq_ignore_ascii_case(word));
        self.out.push(match truth {
            Some(b) => Node::Bool(b),
            None => Node::Name(word.into()),
        });
        Ok(())
    }

    fn call(&mut self, name: &str) -> Result<(), Wrong> {
        let begin = self.at;
        let start = self.out.len();
        self.out.push(Node::Nothing);
        let mut args = 0usize;
        // I file separano con la virgola; chi scrive in italiano con il punto e virgola, e il punto e virgola vale sempre.
        let comma = if self.t == Tongue::It { ";" } else { "," };
        self.blank();
        if !self.eat(")") {
            loop {
                args += 1;
                self.blank();
                if self.rest().starts_with([')', ';']) || self.rest().starts_with(comma) {
                    self.out.push(Node::Nothing);
                } else {
                    self.expr(1)?;
                }
                if self.eat(comma) || self.t != Tongue::File && self.eat(";") {
                    continue;
                }
                if self.eat(")") {
                    break;
                }
                return self.wrong();
            }
        }
        if args > 255 {
            return self.wrong();
        }
        self.out[start] = match Func::find(name, self.t) {
            Some(f) if f.takes(args) => Node::Call(f, args as u8),
            Some(_) => return Err(Wrong(begin)),
            None => Node::Stranger(name.strip_prefix("_xlfn.").unwrap_or(name).into(), args as u8),
        };
        Ok(())
    }
}

/// Il nome di un foglio davanti a un riferimento, fra apici se serve.
pub fn sheet_name(name: &str, out: &mut String) {
    let simple = name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.') && !name.starts_with(|c: char| c.is_ascii_digit() || c == '.') && Ref::parse(name).is_none() && !name.eq_ignore_ascii_case("r") && !name.eq_ignore_ascii_case("c");
    if simple && !name.is_empty() {
        out.push_str(name);
    } else {
        out.push('\'');
        out.push_str(&name.replace('\'', "''"));
        out.push('\'');
    }
    out.push('!');
}

/// Il testo di una formula, senza l'uguale davanti.
pub fn write(nodes: &[Node], t: Tongue, sheets: &dyn Sheets) -> String {
    let mut out = String::new();
    put(nodes, 0, t, sheets, &mut out);
    out
}

fn put(nodes: &[Node], at: usize, t: Tongue, sheets: &dyn Sheets, out: &mut String) -> usize {
    let Some(node) = nodes.get(at) else { return at };
    let next = at + 1;
    match node {
        Node::Num(n) => out.push_str(&plain(*n, t, 15)),
        Node::Text(s) => {
            out.push('"');
            out.push_str(&s.replace('"', "\"\""));
            out.push('"');
        }
        Node::Bool(b) => out.push_str(t.truth(*b)),
        Node::Err(f) => out.push_str(f.name(t)),
        Node::Nothing => {}
        Node::Ref(r) => {
            if r.sheet != Ref::HERE {
                sheet_name(sheets.name(r.sheet), out);
            }
            r.write(out);
        }
        Node::Name(s) => out.push_str(s),
        Node::Table(p) => p.write(out),
        Node::Minus | Node::Plus => {
            out.push(if *node == Node::Minus { '-' } else { '+' });
            return put(nodes, next, t, sheets, out);
        }
        Node::Percent => {
            let end = put(nodes, next, t, sheets, out);
            out.push('%');
            return end;
        }
        Node::Paren => {
            out.push('(');
            let end = put(nodes, next, t, sheets, out);
            out.push(')');
            return end;
        }
        Node::Two(op) => {
            let mid = put(nodes, next, t, sheets, out);
            out.push_str(op.sign());
            return put(nodes, mid, t, sheets, out);
        }
        Node::Call(..) | Node::Stranger(..) => {
            match node {
                Node::Call(f, _) => out.push_str(f.name(t)),
                Node::Stranger(s, _) => out.push_str(s),
                _ => {}
            }
            out.push('(');
            let mut i = next;
            for k in 0..node.children() {
                if k > 0 {
                    out.push(t.list());
                }
                i = put(nodes, i, t, sheets, out);
            }
            out.push(')');
            return i;
        }
        Node::Array(_, cols) => {
            out.push('{');
            let mut i = next;
            for k in 0..node.children() {
                if k > 0 {
                    let row = k % *cols as usize == 0;
                    out.push(if row {
                        ';'
                    } else if t == Tongue::It {
                        '\\'
                    } else {
                        ','
                    });
                }
                i = put(nodes, i, t, sheets, out);
            }
            out.push('}');
            return i;
        }
    }
    next
}

/// La formula copiata altrove: i riferimenti senza dollaro si spostano con lei.
pub fn moved(nodes: &[Node], rows: i32, cols: i32) -> Vec<Node> {
    let one = |n: &Node| match n {
        Node::Ref(r) => r.moved(rows, cols).map_or(Node::Err(Fault::Ref), Node::Ref),
        n => n.clone(),
    };
    nodes.iter().map(one).collect()
}

/// La formula dopo che nel foglio `sheet` si sono messe o tolte righe o colonne. `None` se non cambia.
pub fn shifted(nodes: &[Node], home: u16, sheet: u16, s: Shift) -> Option<Vec<Node>> {
    let mut out: Option<Vec<Node>> = None;
    for (i, n) in nodes.iter().enumerate() {
        let Node::Ref(r) = n else { continue };
        if (if r.sheet == Ref::HERE { home } else { r.sheet }) != sheet {
            continue;
        }
        let new = s.area(r.area()).map_or(Node::Err(Fault::Ref), |a: Area| Node::Ref(Ref { from: a.from, to: a.to, ..*r }));
        if new != *n {
            out.get_or_insert_with(|| nodes.to_vec())[i] = new;
        }
    }
    out
}

/// La formula quando un riquadro viene tagliato e incollato altrove: lo seguono tutti quelli che lo guardavano.
pub fn followed(nodes: &[Node], home: u16, sheet: u16, from: Area, to: At) -> Option<Vec<Node>> {
    let (rows, cols) = (to.row as i32 - from.from.row as i32, to.col as i32 - from.from.col as i32);
    let mut out: Option<Vec<Node>> = None;
    for (i, n) in nodes.iter().enumerate() {
        let Node::Ref(r) = n else { continue };
        if (if r.sheet == Ref::HERE { home } else { r.sheet }) != sheet || !from.has(r.from) || !from.has(r.to) {
            continue;
        }
        let new = Ref { fixed: 0, ..*r }.moved(rows, cols).filter(|m| m.to.col < COLS).map_or(Node::Err(Fault::Ref), |m| Node::Ref(Ref { fixed: r.fixed, ..m }));
        out.get_or_insert_with(|| nodes.to_vec())[i] = new;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    struct Two;
    impl Sheets for Two {
        fn find(&self, name: &str) -> Option<u16> {
            ["Spese", "Anno 2026", "L'altro"].iter().position(|n| n.eq_ignore_ascii_case(name)).map(|n| n as u16)
        }
        fn name(&self, sheet: u16) -> &str {
            ["Spese", "Anno 2026", "L'altro"][sheet as usize]
        }
    }

    #[test]
    fn formulas_go_there_and_back() {
        for f in [
            "1+2*3", "(1+2)*3", "-2^2", "50%", "A1:B3", "SUM(A1:A10,$B$2,3)", "IF(A1>=10,\"sì \"\"ok\"\"\",\"\")", "IF(A1,,2)", "A1&\" €\"", "Spese!A1+'Anno 2026'!$B$2:C9+'L''altro'!A:A", "{1,2;-3,4}", "#REF!+1",
            "SUM(Tabella1[[#This Row],[Hotel]:[Varie]])", "SUBTOTAL(109,[Saldo])", "Tabella1[[#Totals],[Saldo]]", "Tabella1[#All]", "Tabella1[a'[b]", "1.5E-09+2", "TODAY()", "XYZ(1,2)", "tasso*2", "SUM(2:5)", "1<>2", "--A1", "_xlfn.STDEV.S(A1:A3)", "TRUE",
        ] {
            let n = parse(f, Tongue::File, &Two).unwrap_or_else(|e| panic!("{f}: {e:?}"));
            assert_eq!(write(&n, Tongue::File, &Two), f);
            assert_eq!(end(&n, 0), n.len());
        }
        let n = parse("sum( a1:b2 , 1.5 ) + if(true,1,2)", Tongue::File, &Two).unwrap();
        assert_eq!(write(&n, Tongue::It, &Two), "SOMMA(A1:B2;1,5)+SE(VERO;1;2)");
        assert_eq!(parse("somma(a1:b2;1,5)+se(vero;1;2)", Tongue::It, &Two).unwrap(), n);
        assert_eq!(parse("SUM(a1:b2;1,5)+IF(vero;1;2)", Tongue::It, &Two).unwrap(), n);
        assert_eq!(write(&parse("{1,2;3,4}", Tongue::File, &Two).unwrap(), Tongue::It, &Two), "{1\\2;3\\4}");
        assert_eq!(parse("[@Hotel]", Tongue::It, &Two).unwrap(), parse("[[#This Row],[Hotel]]", Tongue::File, &Two).unwrap());
        assert_eq!(parse("1-2-3", Tongue::File, &Two).unwrap()[0..2], vec![Node::Two(Op::Sub), Node::Two(Op::Sub)][..]);
    }

    #[test]
    fn nonsense_is_refused_where_it_begins() {
        for (f, at) in [("", 0), ("1+", 2), ("SUM(1", 5), ("1 2", 2), ("\"a", 1), ("Boh!A1", 3), ("A1:", 0), ("{1,A1}", 5), ("(1", 2), ("ABS(1,2)", 4), ("#CHE", 0), ("[1]Foglio1!A1", 3)] {
            let e = parse(f, Tongue::File, &Two).unwrap_err();
            assert!(e.0 >= at && e.0 <= f.len(), "{f}: {e:?}");
        }
        assert!(parse(&"(".repeat(5000), Tongue::File, &Two).is_err());
        assert!(parse(&"-".repeat(5000), Tongue::File, &Two).is_err());
        let mut seed = 7u32;
        let bits = ["A1", "(", ")", ",", ";", "SUM(", "\"", "'", "!", "[", "]", "{", "}", "#", "1", ".", "E", "+", "%", ":", "$", "è", "@", "Spese!", " ", "<", ">"];
        for _ in 0..50_000 {
            let mut f = String::new();
            for _ in 0..8 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                f.push_str(bits[(seed >> 9) as usize % bits.len()]);
            }
            for t in [Tongue::File, Tongue::It] {
                if let Ok(n) = parse(&f, t, &Two) {
                    // Ciò che si capisce, si riscrive e si ricapisce uguale.
                    let again = write(&n, t, &Two);
                    assert_eq!(parse(&again, t, &Two).as_ref(), Ok(&n), "{f} -> {again}");
                }
            }
        }
    }

    #[test]
    fn references_follow_rows_and_copies() {
        let f = |t: &str| parse(t, Tongue::File, &Two).unwrap();
        let w = |n: &[Node]| write(n, Tongue::File, &Two);
        assert_eq!(w(&moved(&f("A1+$A$1+SUM(B$2:C3)"), 2, 1)), "B3+$A$1+SUM(C$2:D5)");
        assert_eq!(w(&moved(&f("A1"), -1, 0)), "#REF!");
        let s = Shift { rows: true, at: 1, count: 1 };
        assert_eq!(w(&shifted(&f("A1+A2+SUM(A1:A3)+'Anno 2026'!A5"), 0, 0, s).unwrap()), "A1+A3+SUM(A1:A4)+'Anno 2026'!A5");
        assert_eq!(shifted(&f("A1+'Anno 2026'!A5"), 0, 0, s), None);
        let cut = Area::parse("A1:B2").unwrap();
        assert_eq!(w(&followed(&f("A1+$B$2+C3+A1:A3"), 0, 0, cut, At::new(9, 3)).unwrap()), "D10+$E$11+C3+A1:A3");
    }
}

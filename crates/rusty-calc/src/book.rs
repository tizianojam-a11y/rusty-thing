//! Un libro: i fogli, le celle, i nomi e le tabelle.

use crate::{
    formula::{Node, Part, Sheets},
    place::{Area, At, COLS, ROWS, Shift},
    style::{Look, Styles},
    value::{Tongue, Value},
};
use alloc::{rc::Rc, string::String, vec::Vec};

/// Maiuscole e minuscole non contano nei nomi.
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || !(a.is_ascii() && b.is_ascii()) && a.to_lowercase() == b.to_lowercase()
}

/// Una formula già capita.
#[derive(Debug, PartialEq)]
pub struct Formula {
    pub nodes: Vec<Node>,
    /// Le celle che guarda, foglio per foglio.
    pub needs: Vec<(u16, Area)>,
    /// Come stava nel file, quando riscriverla da capo ne perderebbe qualcosa.
    pub raw: Option<Rc<str>>,
    /// Cambia da sola: `OGGI()`.
    pub restless: bool,
    /// Si calcola per matrici.
    pub grid: bool,
    /// Non la sappiamo fare: il valore resta quello del file.
    pub frozen: bool,
    /// Righe e colonne che riempie: una matrice del file ne copre più d'una.
    pub size: (u32, u16),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub col: u16,
    pub style: u16,
    pub formula: Option<Rc<Formula>>,
    pub value: Value,
}

impl Cell {
    /// Non c'è niente da ricordare.
    pub fn bare(&self) -> bool {
        self.style == 0 && self.formula.is_none() && self.value == Value::Empty
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub at: u32,
    pub look: Band,
    pub cells: Vec<Cell>,
}

/// Le misure di una riga o di una colonna.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Band {
    /// In punti per le righe, in caratteri per le colonne. Zero: quella di tutte.
    pub size: f32,
    pub hidden: bool,
    pub style: Option<u16>,
    /// A che livello sta nei gruppi che si aprono e si chiudono; 128 se è chiuso.
    pub level: u8,
}

/// Colonne vicine con le stesse misure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cols {
    pub from: u16,
    pub to: u16,
    pub look: Band,
}

#[derive(Clone, Debug)]
pub struct Sheet {
    pub name: Rc<str>,
    pub rows: Vec<Row>,
    pub cols: Vec<Cols>,
    /// Altezza e larghezza di chi non dice niente.
    pub height: f32,
    pub width: f32,
    pub merged: Vec<Area>,
    /// Righe e colonne che restano ferme.
    pub frozen: (u32, u16),
    /// Le righe della griglia si vedono.
    pub lines: bool,
    pub hidden: bool,
    /// Le righe e colonne messe e tolte, per il resto del file che non capiamo.
    pub shifts: Vec<Shift>,
    /// È cambiato da quando è stato letto.
    pub touched: bool,
    /// Da quale parte del file viene.
    pub part: Option<Rc<str>>,
}

impl Default for Sheet {
    fn default() -> Self {
        Self { name: "Foglio1".into(), rows: Vec::new(), cols: Vec::new(), height: 15.0, width: 8.43, merged: Vec::new(), frozen: (0, 0), lines: true, hidden: false, shifts: Vec::new(), touched: false, part: None }
    }
}

impl Sheet {
    fn line(&self, row: u32) -> Result<usize, usize> {
        // I fogli pieni hanno la riga proprio dove uno se l'aspetta.
        match self.rows.get(row as usize) {
            Some(r) if r.at == row => Ok(row as usize),
            _ => self.rows.binary_search_by_key(&row, |r| r.at),
        }
    }

    pub fn row(&self, row: u32) -> Option<&Row> {
        self.line(row).ok().map(|i| &self.rows[i])
    }

    pub fn cell(&self, a: At) -> Option<&Cell> {
        let r = self.row(a.row)?;
        match r.cells.get(a.col as usize) {
            Some(c) if c.col == a.col => Some(c),
            _ => r.cells.binary_search_by_key(&a.col, |c| c.col).ok().map(|i| &r.cells[i]),
        }
    }

    pub(crate) fn row_mut(&mut self, row: u32) -> &mut Row {
        let i = self.line(row).unwrap_or_else(|i| {
            self.rows.insert(i, Row { at: row, ..Row::default() });
            i
        });
        &mut self.rows[i]
    }

    pub(crate) fn cell_mut(&mut self, a: At) -> Option<&mut Cell> {
        let i = self.line(a.row).ok()?;
        let r = &mut self.rows[i];
        r.cells.binary_search_by_key(&a.col, |c| c.col).ok().map(|i| &mut r.cells[i])
    }

    /// Mette una cella e dà indietro quella che c'era.
    pub(crate) fn put(&mut self, a: At, cell: Option<Cell>) -> Option<Cell> {
        match cell.filter(|c| !c.bare() || self.plain(a) != 0) {
            Some(c) => {
                let c = Cell { col: a.col, ..c };
                let r = self.row_mut(a.row);
                match r.cells.binary_search_by_key(&a.col, |c| c.col) {
                    Ok(i) => Some(core::mem::replace(&mut r.cells[i], c)),
                    Err(i) => {
                        r.cells.insert(i, c);
                        None
                    }
                }
            }
            None => {
                let i = self.line(a.row).ok()?;
                let r = &mut self.rows[i];
                let old = r.cells.binary_search_by_key(&a.col, |c| c.col).ok().map(|c| r.cells.remove(c));
                if r.cells.is_empty() && r.look == Band::default() {
                    self.rows.remove(i);
                }
                old
            }
        }
    }

    /// Le righe che hanno qualcosa, da una all'altra.
    pub fn between(&self, from: u32, to: u32) -> &[Row] {
        let i = self.line(from).unwrap_or_else(|i| i);
        let j = self.line(to).map_or_else(|j| j, |j| j + 1);
        &self.rows[i..j.max(i)]
    }

    /// Le celle di un riquadro che ci sono, riga per riga.
    pub fn each<'a>(&'a self, a: Area) -> impl Iterator<Item = (At, &'a Cell)> + 'a {
        self.between(a.from.row, a.to.row).iter().flat_map(move |r| {
            let i = if a.from.col == 0 { 0 } else { r.cells.partition_point(|c| c.col < a.from.col) };
            r.cells[i..].iter().take_while(move |c| c.col <= a.to.col).map(move |c| (At::new(r.at, c.col), c))
        })
    }

    pub fn col(&self, col: u16) -> Band {
        self.cols.iter().find(|c| (c.from..=c.to).contains(&col)).map_or(Band::default(), |c| c.look)
    }

    /// L'aspetto di una cella che non c'è: quello della sua riga o della sua colonna.
    pub fn plain(&self, a: At) -> u16 {
        self.row(a.row).and_then(|r| r.look.style).or_else(|| self.col(a.col).style).unwrap_or(0)
    }

    pub fn style(&self, a: At) -> u16 {
        self.cell(a).map_or_else(|| self.plain(a), |c| c.style)
    }

    pub fn value(&self, a: At) -> &Value {
        self.cell(a).map_or(&Value::Empty, |c| &c.value)
    }

    /// Il riquadro che contiene tutto ciò che è scritto.
    pub fn used(&self) -> Option<Area> {
        let full = |c: &Cell| c.value != Value::Empty || c.formula.is_some();
        let mut out: Option<Area> = None;
        for r in &self.rows {
            if let (Some(a), Some(b)) = (r.cells.iter().find(|c| full(c)), r.cells.iter().rfind(|c| full(c))) {
                let here = Area { from: At::new(r.at, a.col), to: At::new(r.at, b.col) };
                out = Some(out.map_or(here, |o| o.with(&here)));
            }
        }
        out
    }

    /// La cella unita che copre questa, o lei sola.
    pub fn whole(&self, a: At) -> Area {
        self.merged.iter().find(|m| m.has(a)).copied().unwrap_or(Area::one(a))
    }
}

/// Un nome dato a un riquadro o a una formula.
#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    pub name: Rc<str>,
    /// Vale solo in questo foglio.
    pub sheet: Option<u16>,
    /// `None` se non lo si è capito: allora resta com'è nel file.
    pub nodes: Option<Rc<[Node]>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub name: Rc<str>,
    pub sheet: u16,
    /// Con l'intestazione e i totali.
    pub area: Area,
    pub header: bool,
    pub totals: bool,
    pub cols: Vec<Rc<str>>,
    pub part: Rc<str>,
}

#[derive(Debug)]
pub struct Book {
    pub sheets: Vec<Sheet>,
    /// L'ordine in cui si vedono. Uno tolto non è più qui, ma resta al suo posto in `sheets`.
    pub tabs: Vec<u16>,
    pub names: Vec<Name>,
    pub tables: Vec<Table>,
    pub styles: Styles,
    pub tongue: Tongue,
    /// Adesso, in giorni dal 1900.
    pub now: f64,
    pub seed: core::cell::Cell<u32>,
    /// Fin dove arriva il foglio più lungo: oltre, i riquadri senza fine sono vuoti.
    pub(crate) deep: At,
    pub(crate) chain: crate::chain::Chain,
    pub(crate) past: crate::work::Past,
    /// Il file aveva matrici su più celle: quelle si toccano intere o per niente.
    pub(crate) arrays: bool,
    pub(crate) origin: Option<crate::load::Origin>,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            sheets: Vec::from([Sheet::default()]),
            tabs: Vec::from([0]),
            names: Vec::new(),
            tables: Vec::new(),
            styles: Styles::default(),
            tongue: Tongue::It,
            now: 0.0,
            seed: core::cell::Cell::new(0x2545_F491),
            deep: At::default(),
            chain: Default::default(),
            past: Default::default(),
            arrays: false,
            origin: None,
        }
    }
}

impl Sheets for Book {
    fn find(&self, name: &str) -> Option<u16> {
        let same = |a: &str| same_name(a, name);
        self.tabs.iter().copied().find(|i| same(&self.sheets[*i as usize].name))
    }
    fn name(&self, sheet: u16) -> &str {
        self.sheets.get(sheet as usize).map_or("", |s| &s.name)
    }
}

impl Book {
    pub fn new(t: Tongue) -> Self {
        let mut b = Self { tongue: t, ..Self::default() };
        b.sheets[0].name = if t == Tongue::It { "Foglio1".into() } else { "Sheet1".into() };
        b
    }

    pub fn look(&self, sheet: u16, a: At) -> &Look {
        self.styles.get(self.sheets[sheet as usize].style(a))
    }

    /// Un foglio che non c'è più, o che non c'è mai stato.
    pub fn gone(&self, sheet: u16) -> bool {
        !self.tabs.contains(&sheet)
    }

    pub fn value(&self, sheet: u16, a: At) -> &Value {
        self.sheets.get(sheet as usize).map_or(&Value::Empty, |s| s.value(a))
    }

    /// Ciò che una cella mostra, e il colore se lo decide il formato.
    pub fn shown(&self, sheet: u16, a: At) -> (String, Option<u32>) {
        let s = &self.sheets[sheet as usize];
        match s.cell(a) {
            Some(c) => crate::format::show(&c.value, &self.styles.get(c.style).code, self.tongue),
            None => (String::new(), None),
        }
    }

    /// Un riquadro senza le celle oltre la fine di tutti i fogli.
    pub(crate) fn clip(&self, a: Area) -> Area {
        let to = |last: u32, deep: u32, from: u32| if last + 1 == ROWS { deep.max(from) } else { last };
        let across = if a.to.col + 1 == COLS { self.deep.col.max(a.from.col) } else { a.to.col };
        Area { from: a.from, to: At::new(to(a.to.row, self.deep.row, a.from.row), across) }
    }

    /// Mette una cella senza ricordarlo e senza rifare i conti: per chi riempie un libro.
    pub fn place(&mut self, sheet: u16, at: At, cell: Cell) {
        self.chain.stale();
        self.sheets[sheet as usize].put(at, Some(cell));
    }

    pub(crate) fn measure(&mut self) {
        let mut deep = At::default();
        for s in &self.sheets {
            deep.row = deep.row.max(s.rows.last().map_or(0, |r| r.at));
            deep.col = deep.col.max(s.rows.iter().filter_map(|r| r.cells.last()).map(|c| c.col).max().unwrap_or(0));
        }
        self.deep = deep;
    }

    pub fn defined(&self, name: &str, sheet: u16) -> Option<&Name> {
        let same = |n: &&Name| same_name(&n.name, name);
        self.names.iter().filter(|n| n.sheet == Some(sheet)).find(same).or_else(|| self.names.iter().filter(|n| n.sheet.is_none()).find(same))
    }

    /// Le celle di un pezzo di tabella, visto da una cella.
    pub(crate) fn part(&self, p: &Part, sheet: u16, at: At) -> Option<(u16, Area)> {
        let t = match &p.table {
            Some(n) => self.tables.iter().find(|t| t.name.eq_ignore_ascii_case(n))?,
            None => self.tables.iter().find(|t| t.sheet == sheet && t.area.has(at))?,
        };
        let (mut from, mut to) = (t.area.from.row, t.area.to.row);
        let (data, last) = (from + t.header as u32, to - t.totals as u32);
        if p.rows & Part::ROW != 0 {
            (from, to) = (at.row, at.row);
            if t.sheet != sheet || !(data..=last).contains(&at.row) {
                return None;
            }
        } else {
            if p.rows & Part::HEADERS == 0 {
                from = if p.rows & Part::DATA != 0 { data } else { last + 1 };
            } else if !t.header && p.rows == Part::HEADERS {
                return None;
            }
            if p.rows & Part::TOTALS == 0 {
                to = if p.rows & Part::DATA != 0 { last } else { t.area.from.row };
            } else if !t.totals && p.rows == Part::TOTALS {
                return None;
            }
        }
        let (c0, c1) = match &p.cols {
            Some((a, b)) => {
                let col = |n: &str| t.cols.iter().position(|c| same_name(c, n)).map(|i| t.area.from.col + i as u16);
                (col(a)?, col(b)?)
            }
            None => (t.area.from.col, t.area.to.col),
        };
        (from <= to).then(|| (t.sheet, Area::new(At::new(from, c0), At::new(to, c1))))
    }
}

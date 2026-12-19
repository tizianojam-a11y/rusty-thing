//! I grafici, dai numeri che il documento tiene pronti: barre, linee, aree, punti e torte. Quelli tridimensionali si
//! disegnano piatti, che si leggono meglio.

use crate::{
    body::Body,
    color::Rgba,
    flow::{Flow, Room, flow},
    look::{Align, CharLook},
    node::Node,
    scene::{Ink, Mark, Stroke, What},
    stage::{Base, Edge, Filled, Source, Stage, filled, polygon, rectangle},
};
use alloc::{format, string::String, vec, vec::Vec};
use core::f32::consts::TAU;
use rusty_pen::{Cap, El, Join, Move, P};
use rusty_zip::xml::push_text;

/// Una serie di numeri.
struct Series<'a> {
    name: String,
    names: Vec<String>,
    /// Dei punti (per quelli sparsi), e i valori. Dove manca non c'è niente.
    along: Vec<Option<f32>>,
    values: Vec<Option<f32>>,
    format: String,
    node: Node<'a>,
    index: usize,
    /// Quante sono.
    of: usize,
}

/// Ciò che è scritto in un `<c:cat>` o un `<c:val>`.
fn points(n: Option<Node>) -> (Vec<Option<String>>, String) {
    let cache = n.and_then(|n| n.kids().next()).and_then(|r| r.kids().find(|k| k.name().ends_with("Cache")).or(Some(r).filter(|r| r.name().ends_with("Lit"))));
    let Some(c) = cache else { return (Vec::new(), String::new()) };
    // Più di così non si vede.
    let count = c.kid("ptCount").and_then(|p| p.val()).unwrap_or(0).clamp(0, 4096) as usize;
    let mut all = vec![None; count];
    for p in c.kids().filter(|k| k.name() == "pt") {
        let at = p.number("idx").unwrap_or(-1);
        if let (Some(slot), Some(v)) = (usize::try_from(at).ok().and_then(|i| all.get_mut(i)), p.kid("v")) {
            *slot = Some(rusty_zip::xml::plain(v.inner.trim()).into_owned());
        }
    }
    (all, c.kid("formatCode").map_or(String::new(), |f| rusty_zip::xml::plain(f.inner).into_owned()))
}

fn numbers(n: Option<Node>) -> (Vec<Option<f32>>, String) {
    let (p, f) = points(n);
    (p.into_iter().map(|v| v?.parse().ok().filter(|v: &f32| v.is_finite())).collect(), f)
}

impl<'a> Series<'a> {
    fn read(node: Node<'a>, index: usize) -> Self {
        let name = points(node.kid("tx")).0.into_iter().next().flatten();
        let names = points(node.kid("cat").or_else(|| node.kid("xVal"))).0.into_iter().map(Option::unwrap_or_default).collect();
        let (values, format) = numbers(node.kid("val").or_else(|| node.kid("yVal")));
        Self { name: name.unwrap_or_else(|| format!("Serie {}", index + 1)), names, along: numbers(node.kid("xVal")).0, values, format, node, index, of: 1 }
    }
}

/// Un numero come lo vuole il documento: quanti decimali, i migliaia, le percentuali.
fn written(v: f32, format: &str) -> String {
    let first = format.split(';').next().unwrap_or("");
    let percent = first.contains('%');
    let v = if percent { v * 100.0 } else { v };
    let digits = match first.split_once('.') {
        Some((_, d)) => d.bytes().take_while(|b| matches!(b, b'0' | b'#')).count().min(6),
        None if first.is_empty() || first.eq_ignore_ascii_case("general") => {
            // Quanti servono, e non di più.
            let a = v.abs();
            (0..4).find(|d| { let k = a * libm::powf(10.0, *d as f32); (k - rusty_math::roundf(k)).abs() < 0.01 * k.max(0.001) / 10.0 }).unwrap_or(2)
        }
        None => 0,
    };
    let plain = format!("{:.digits$}", v.abs());
    let (whole, part) = plain.split_once('.').unwrap_or((&plain, ""));
    let mut out = String::new();
    if v < 0.0 && plain.bytes().any(|b| matches!(b, b'1'..=b'9')) {
        out.push('-');
    }
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && first.contains(',') && (whole.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    if !part.is_empty() {
        out.push(',');
        out.push_str(part);
    }
    if percent {
        out.push('%');
    }
    out
}

/// Un passo tondo perché ci siano da tre a otto tacche.
fn step(span: f32) -> f32 {
    let raw = (span / 6.0).max(1e-20);
    let ten = libm::powf(10.0, rusty_math::floorf(libm::log10f(raw)));
    let k = raw / ten;
    ten * if k <= 1.0 { 1.0 } else if k <= 2.0 { 2.0 } else if k <= 5.0 { 5.0 } else { 10.0 }
}

/// Dove si attacca una scritta al suo punto.
#[derive(Clone, Copy)]
enum Hold {
    /// In mezzo, a destra del punto, a sinistra.
    Middle,
    After,
    Before,
    /// Sotto, o sopra.
    Below,
    Above,
}

struct Drawing<'s, 'a> {
    stage: &'s mut Stage<'a>,
    to: Move,
    text: CharLook,
}

impl Drawing<'_, '_> {
    fn line(&mut self, points: &[P], edge: &Edge) {
        let els = points.iter().enumerate().map(|(i, p)| if i == 0 { El::Move(*p) } else { El::Line(*p) }).collect();
        self.stage.marks.push(Mark::new(self.to, What::Line(els, edge.stroke.clone(), edge.ink.clone())));
    }

    fn area(&mut self, els: Vec<El>, ink: Ink) {
        self.stage.marks.push(filled(self.to, els, ink));
    }

    fn words(&self, text: &str, look: CharLook, width: f32) -> Flow {
        let mut xml = String::from("<p:txBody><a:bodyPr/><a:p><a:r><a:t>");
        push_text(&mut xml, text);
        xml.push_str("</a:t></a:r></a:p></p:txBody>");
        let body = Body::read(&xml).expect("lo scriviamo noi");
        let mut looks = self.stage.looks(&body, &[], "", false, None);
        for l in &mut looks {
            l.para.align = Align::Center;
            l.runs.iter_mut().for_each(|r| *r = look);
            l.end = look;
        }
        // Stretta quanto la riga più lunga.
        let room = |width| Room { width, scale: 1.0, tight: 0.0 };
        let f = flow(self.stage.src.faces, &body, &looks, room(width), "");
        flow(self.stage.src.faces, &body, &looks, room(f.width + 0.1), "")
    }

    fn write(&mut self, f: Flow, at: P, hold: Hold) {
        let (w, h) = (f.width, f.height);
        let [x, y] = match hold {
            Hold::Middle => [at[0] - w / 2.0, at[1] - h / 2.0],
            Hold::After => [at[0], at[1] - h / 2.0],
            Hold::Before => [at[0] - w, at[1] - h / 2.0],
            Hold::Below => [at[0] - w / 2.0, at[1]],
            Hold::Above => [at[0] - w / 2.0, at[1] - h],
        };
        self.stage.marks.push(Mark::new(Move::from_parts([1.0, 0.0, 0.0, 1.0, x, y]).then(self.to), What::Text(f)));
    }
}

/// I grafici che si vedono.
#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Bars,
    Lines,
    Areas,
    Dots,
    Pie(f32),
}

impl<'a> Stage<'a> {
    pub(crate) fn chart(&mut self, part: Option<&str>, to: Move, [w, h]: [f32; 2]) {
        let Some(Ok(xml)) = part.and_then(|p| self.src.archive.text(p, 2 << 20)) else { return };
        let links = rusty_zip::parts::links(self.src.archive, part.unwrap_or(""));
        let mut inner = Stage::new(Source { links: &links, edit: false, ..self.src });
        if inner.draw(&xml, to, w, h).is_none() {
            inner.marks.clear();
            // Un genere che non conosciamo: il suo posto si vede lo stesso.
            let base = inner.looks(&Body::read("<p:txBody><a:bodyPr/><a:p/></p:txBody>").expect("lo scriviamo noi"), &[], "", false, None)[0].end;
            inner.marks.push(filled(to, rectangle([0.0, 0.0, w, h]), Ink::Flat([128, 128, 128, 40])));
            let mut d = Drawing { stage: &mut inner, to, text: base };
            let f = d.words("Grafico", CharLook { size: 14.0, ..d.text }, w);
            d.write(f, [w / 2.0, h / 2.0], Hold::Middle);
        }
        let mut marks = inner.marks;
        self.marks.append(&mut marks);
    }

    fn draw(&mut self, xml: &str, to: Move, w: f32, h: f32) -> Option<()> {
        let space = Node::first(xml)?;
        let chart = space.kid("chart")?;
        let plot = chart.kid("plotArea")?;
        let groups: Vec<(Sort, Node)> = plot
            .kids()
            .filter_map(|k| {
                let sort = match k.name() {
                    "barChart" | "bar3DChart" => Sort::Bars,
                    "lineChart" | "line3DChart" | "stockChart" => Sort::Lines,
                    "areaChart" | "area3DChart" => Sort::Areas,
                    "scatterChart" | "bubbleChart" => Sort::Dots,
                    "pieChart" | "pie3DChart" | "ofPieChart" => Sort::Pie(0.0),
                    "doughnutChart" => Sort::Pie(k.kid("holeSize").and_then(|h| h.val()).unwrap_or(50) as f32 / 100.0),
                    _ => return None,
                };
                Some((sort, k))
            })
            .collect();
        groups.first()?;
        // Tutto il grafico: il fondo e il bordo.
        if let Some(p) = space.kid("spPr") {
            self.boxed(&p, to, [0.0, 0.0, w, h]);
        }
        let text = self.looks(&Body::read("<p:txBody><a:bodyPr/><a:p/></p:txBody>")?, &[], "", false, Some(Base::default()))[0].end;
        let text = self.read_text(&space, text);
        let mut d = Drawing { stage: self, to, text };
        let mut count = 0;
        let all: Vec<(Sort, Node, Vec<Series>)> = groups
            .into_iter()
            .map(|(s, g)| {
                let series: Vec<Series> = g.kids().filter(|k| k.name() == "ser").map(|n| { count += 1; Series::read(n, n.kid("idx").and_then(|i| i.val()).unwrap_or(count - 1).max(0) as usize) }).collect();
                (s, g, series)
            })
            .collect();
        let mut all = all;
        all.iter_mut().flat_map(|g| &mut g.2).for_each(|s| s.of = count.max(1) as usize);
        d.stage.manner = space.kid("style").and_then(|s| s.val()).unwrap_or(2);
        let mut room = [w * 0.02 + 2.0, h * 0.02 + 2.0, w * 0.98 - 2.0, h * 0.98 - 2.0];

        // Il titolo: quello scritto, o il nome dell'unica serie.
        let off = chart.kid("autoTitleDeleted").is_some_and(|k| k.val() == Some(1));
        let title = chart.kid("title").map(|t| {
            let said: String = t.deep(&["tx", "rich"]).and_then(|r| Body::read(r.raw)).map_or(String::new(), |b| b.text());
            (said, Some(t))
        });
        let alone = all.iter().map(|g| g.2.len()).sum::<usize>() == 1;
        let title = title.or_else(|| (alone && !off).then(|| (String::new(), None)));
        if let Some((said, node)) = title {
            let said = if said.is_empty() { all.iter().flat_map(|g| &g.2).next().map_or(String::new(), |s| s.name.clone()) } else { said };
            let mut look = CharLook { size: d.text.size * 1.2, bold: true, ..d.text };
            if let Some(n) = node {
                look = d.stage.read_text(&n, look);
            }
            let f = d.words(&said, look, w * 0.9);
            let down = f.height;
            d.write(f, [w / 2.0, room[1]], Hold::Below);
            room[1] += down + 4.0;
        }

        // La legenda: chi è di che colore.
        let pie = matches!(all[0].0, Sort::Pie(_));
        if let Some(l) = chart.kid("legend") {
            let names: Vec<(String, Rgba)> = if pie {
                let s = all[0].2.first()?;
                (0..s.values.len()).map(|i| (s.names.get(i).cloned().unwrap_or_default(), d.stage.point_color(s, Some(i)))).collect()
            } else {
                all.iter().flat_map(|g| g.2.iter().map(|s| (s.name.clone(), d.stage.point_color(s, None)))).collect()
            };
            d.legend(&l, &names, &mut room);
        }

        if pie {
            d.pie(&all[0].1, &all[0].2, if let Sort::Pie(k) = all[0].0 { k } else { 0.0 }, room);
        } else {
            d.plot(&plot, &all, room)?;
        }
        Some(())
    }

    /// Il fondo e il bordo di un riquadro.
    fn boxed(&mut self, props: &Node, to: Move, r: [f32; 4]) {
        let size = [r[2] - r[0], r[3] - r[1]];
        if let Filled::Some(i) = self.fill_of(props, size, None, None) {
            self.marks.push(filled(Move::from_parts([1.0, 0.0, 0.0, 1.0, r[0], r[1]]).then(to), rectangle([0.0, 0.0, size[0], size[1]]), i));
        }
        let ln: Vec<Node> = props.kid("ln").into_iter().collect();
        if let Some(e) = self.line(&ln, None, size) {
            self.marks.push(Mark::new(to, What::Line(rectangle(r), e.stroke, e.ink)));
        }
    }

    /// L'aspetto delle scritte di una parte, se lo dice.
    fn read_text(&self, n: &Node, mut look: CharLook) -> CharLook {
        let rich = n.kid("txPr").or_else(|| n.deep(&["tx", "rich"]));
        if let Some(p) = rich.and_then(|t| t.kid("p")) {
            if let Some(d) = p.deep(&["pPr", "defRPr"]) {
                look.apply(&d, &self.palette());
            }
            if let Some(r) = p.deep(&["r", "rPr"]) {
                look.apply(&r, &self.palette());
            }
        }
        look
    }

    /// Il colore di una serie, o di un suo punto.
    fn point_color(&self, s: &Series, point: Option<usize>) -> Rgba {
        let own = point.and_then(|i| s.node.kids().filter(|k| k.name() == "dPt").find(|d| d.kid("idx").and_then(|k| k.val()) == Some(i as i32))).and_then(|d| d.kid("spPr"));
        for p in own.into_iter().chain(s.node.kid("spPr").filter(|_| point.is_none() || own.is_none())) {
            match self.fill_of(&p, [1.0, 1.0], None, None) {
                Filled::Some(Ink::Flat(c)) => return c,
                Filled::Some(Ink::Ramp(r)) => return r.stops[r.stops.len() / 2].1,
                _ => {}
            }
            if let Some(Filled::Some(Ink::Flat(c))) = p.kid("ln").map(|l| self.fill_of(&l, [1.0, 1.0], None, None)) {
                return c;
            }
        }
        let (i, n) = point.map_or((s.index, s.of), |i| (i, s.values.len()));
        // Gli stili a una tinta sola: dal grigio o da un colore del tema, sempre più chiari.
        let tint = match (self.manner - 1).rem_euclid(8) {
            0 => Some([90, 90, 90]),
            1 => None,
            k => Some(self.src.theme.colors[2 + k as usize]),
        };
        if let Some(c) = tint {
            let t = (i % n.max(1)) as f32 / n.max(2) as f32;
            let [r, g, b] = c.map(|v| (f32::from(v) * 0.78 * (1.0 - t) + 225.0 * t) as u8);
            return [r, g, b, 255];
        }
        // I sei colori del tema, e poi gli stessi più scuri.
        let [r, g, b] = self.src.theme.colors[4 + i % 6];
        let k = [1.0, 0.65, 1.0, 0.8][(i / 6) % 4];
        [(f32::from(r) * k) as u8, (f32::from(g) * k) as u8, (f32::from(b) * k) as u8, 255]
    }
}

impl Drawing<'_, '_> {
    fn legend(&mut self, n: &Node, names: &[(String, Rgba)], room: &mut [f32; 4]) {
        let look = self.stage.read_text(n, self.text);
        let key = look.size * 0.6;
        let side = n.kid("legendPos").and_then(|p| p.tag.get("val"));
        let side = side.as_deref().unwrap_or("r");
        let most = (room[2] - room[0]) * 0.35;
        let flows: Vec<(Flow, Rgba)> = names.iter().map(|(s, c)| (self.words(if s.is_empty() { " " } else { s }, look, most), *c)).collect();
        if matches!(side, "t" | "b") {
            // In fila, al centro, e a capo se serve.
            let (gap, full) = (look.size * 1.2, room[2] - room[0]);
            let mut rows: Vec<(Vec<(Flow, Rgba)>, f32)> = vec![(Vec::new(), 0.0)];
            for f in flows {
                let w = f.0.width + key * 1.6 + gap;
                let last = rows.last_mut().expect("ce n'è sempre una");
                if last.1 + w > full && !last.0.is_empty() {
                    rows.push((vec![f], w));
                } else {
                    last.0.push(f);
                    last.1 += w;
                }
            }
            let high = look.size * 1.5;
            let mut y = if side == "t" { room[1] } else { room[3] - high * rows.len() as f32 };
            if side == "t" { room[1] += high * rows.len() as f32 + 4.0 } else { room[3] = y - 4.0 }
            for (row, w) in rows {
                let mut x = room[0] + (full - w + gap) / 2.0;
                for (f, c) in row {
                    let wide = f.width;
                    self.area(rectangle([x, y + (high - key) / 2.0, x + key, y + (high + key) / 2.0]), Ink::Flat(c));
                    self.write(f, [x + key * 1.6, y + high / 2.0], Hold::After);
                    x += wide + key * 1.6 + gap;
                }
                y += high;
            }
            return;
        }
        let wide = flows.iter().map(|f| f.0.width).fold(0.0, f32::max) + key * 1.6;
        let gap = look.size * 0.5;
        let high: f32 = flows.iter().map(|f| f.0.height + gap).sum::<f32>() - gap;
        let x = if side == "l" { room[0] } else { room[2] - wide };
        let mut y = room[1] + (room[3] - room[1] - high) / 2.0;
        for (f, c) in flows {
            let h = f.height;
            self.area(rectangle([x, y + (h - key) / 2.0, x + key, y + (h + key) / 2.0]), Ink::Flat(c));
            self.write(f, [x + key * 1.6, y + h / 2.0], Hold::After);
            y += h + gap;
        }
        if side == "l" { room[0] += wide + 10.0 } else { room[2] -= wide + 10.0 }
    }

    /// Che cosa si scrive su un punto, se qualcosa.
    fn label(&self, group: &Node, s: &Series, i: usize, total: f32) -> Option<(String, CharLook)> {
        let n = s.node.kid("dLbls").or_else(|| group.kid("dLbls"))?;
        let on = |name: &str| n.kid(name).is_some_and(|k| k.val() == Some(1) || k.is("val", "true"));
        let v = s.values.get(i).copied().flatten()?;
        let mut parts = Vec::new();
        if on("showSerName") {
            parts.push(s.name.clone());
        }
        if on("showCatName") {
            parts.push(s.names.get(i).cloned().unwrap_or_default());
        }
        if on("showVal") {
            let format = n.kid("numFmt").filter(|f| f.flag("sourceLinked") != Some(true)).and_then(|f| f.tag.get("formatCode")).map_or_else(|| s.format.clone(), |f| f.into_owned());
            parts.push(written(v, &format));
        }
        if on("showPercent") && total > 0.0 {
            parts.push(written(v / total, "0%"));
        }
        (!parts.is_empty()).then(|| (parts.join("; "), self.stage.read_text(&n, self.text)))
    }

    fn pie(&mut self, group: &Node, series: &[Series], hole: f32, r: [f32; 4]) {
        let Some(s) = series.first() else { return };
        let total: f32 = s.values.iter().flatten().map(|v| v.abs()).sum();
        if total <= 0.0 {
            return;
        }
        let c = [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0];
        let radius = (r[2] - r[0]).min(r[3] - r[1]) / 2.0 * 0.95;
        let mut a = group.kid("firstSliceAng").and_then(|k| k.val()).unwrap_or(0) as f32 / 360.0;
        let at = |a: f32, k: f32| [c[0] + rusty_math::sinf(a * TAU) * radius * k, c[1] - rusty_math::cosf(a * TAU) * radius * k];
        let mut names = Vec::new();
        for (i, v) in s.values.iter().enumerate() {
            let part = v.unwrap_or(0.0).abs() / total;
            if part <= 0.0 {
                continue;
            }
            let n = (part * 90.0) as usize + 2;
            let mut shape: Vec<P> = (0..=n).map(|k| at(a + part * k as f32 / n as f32, 1.0)).collect();
            if hole > 0.0 {
                shape.extend((0..=n).rev().map(|k| at(a + part * k as f32 / n as f32, hole)));
            } else if part < 0.9999 {
                shape.push(c);
            }
            self.area(polygon(&shape), Ink::Flat(self.stage.point_color(s, Some(i))));
            if let Some((t, look)) = self.label(group, s, i, total) {
                names.push((self.words(&t, look, radius), at(a + part / 2.0, if hole > 0.0 { (1.0 + hole) / 2.0 } else { 0.62 })));
            }
            a += part;
        }
        for (f, p) in names {
            self.write(f, p, Hold::Middle);
        }
    }

    /// Barre, linee e aree, con i loro assi.
    fn plot(&mut self, plot: &Node, all: &[(Sort, Node, Vec<Series>)], mut r: [f32; 4]) -> Option<()> {
        let dots = all.iter().all(|g| g.0 == Sort::Dots);
        let lying = all.iter().any(|g| g.0 == Sort::Bars && g.1.kid("barDir").is_some_and(|b| b.is("val", "bar")));
        let axes: Vec<Node> = plot.kids().filter(|k| k.name().ends_with("Ax")).collect();
        let value_axis = if dots { axes.get(1) } else { axes.iter().find(|a| a.name() == "valAx") };
        let name_axis = if dots { axes.first() } else { axes.iter().find(|a| a.name() != "valAx") };
        let count = all.iter().flat_map(|g| &g.2).map(|s| s.values.len().max(s.names.len())).max().filter(|n| *n > 0)?;
        let grouping = |g: &Node| g.kid("grouping").and_then(|k| k.tag.get("val")).map_or(0, |v| match &*v { "stacked" => 1, "percentStacked" => 2, _ => 0 });

        // Da dove a dove vanno i valori.
        let (mut low, mut high) = (0.0f32, f32::MIN);
        let mut whole = false;
        for (sort, g, series) in all {
            match grouping(g) {
                0 => {
                    for v in series.iter().flat_map(|s| s.values.iter().flatten()) {
                        (low, high) = (low.min(*v), high.max(*v));
                    }
                    if matches!(sort, Sort::Lines | Sort::Dots) && all.len() == 1 {
                        // Le linee non devono partire da zero, se sono tutte lontane.
                        let least = series.iter().flat_map(|s| s.values.iter().flatten()).copied().fold(f32::MAX, f32::min);
                        if least > 0.0 && least > high * 0.85 { low = least - (high - least) }
                    }
                }
                1 => {
                    for i in 0..count {
                        let sum = |f: fn(&f32) -> bool| series.iter().filter_map(|s| s.values.get(i).copied().flatten()).filter(f).sum::<f32>();
                        (low, high) = (low.min(sum(|v| *v < 0.0)), high.max(sum(|v| *v > 0.0)));
                    }
                }
                _ => {
                    (low, high) = (low.min(0.0), high.max(1.0));
                    whole = true;
                }
            }
        }
        if high <= low {
            high = low + 1.0;
        }
        let said = |a: Option<&Node>, name: &str| a.and_then(|a| a.deep(&["scaling", name])).and_then(|n| n.tag.get("val")?.parse::<f32>().ok());
        let tick = value_axis.and_then(|a| a.kid("majorUnit")).and_then(|n| n.tag.get("val")?.parse::<f32>().ok()).filter(|t| *t > 0.0);
        let tick = tick.filter(|t| (high - low) / t < 100.0).unwrap_or_else(|| step(high - low));
        let top = rusty_math::ceilf(high / tick) * tick;
        let high = said(value_axis, "max").unwrap_or(if whole { 1.0 } else if top - high < tick * 0.05 { top + tick } else { top });
        let low = said(value_axis, "min").unwrap_or(rusty_math::floorf(low / tick) * tick).min(high - 1e-6);

        let shown = |a: Option<&Node>| a.is_some_and(|a| !a.kid("delete").is_some_and(|d| d.val() == Some(1)) && !a.kid("tickLblPos").is_some_and(|t| t.is("val", "none")));
        let format = value_axis.and_then(|a| a.kid("numFmt")).and_then(|f| f.tag.get("formatCode")).filter(|f| f != "General").map(|f| f.into_owned());
        let format = format.unwrap_or_else(|| if whole { "0%".into() } else { all.iter().flat_map(|g| &g.2).next().map_or(String::new(), |s| s.format.clone()) });
        let marks = ((high - low) / tick + 0.5) as usize;
        let values: Vec<(f32, Flow)> = if shown(value_axis) {
            let look = value_axis.map_or(self.text, |a| self.stage.read_text(a, self.text));
            (0..=marks.min(100)).map(|i| low + tick * i as f32).map(|v| (v, self.words(&written(v, &format), look, f32::INFINITY))).collect()
        } else {
            Vec::new()
        };
        let name_look = name_axis.map_or(self.text, |a| self.stage.read_text(a, self.text));
        let empty = Vec::new();
        let names = if shown(name_axis) && !dots { &all.iter().flat_map(|g| &g.2).next()?.names } else { &empty };
        // Il posto per le scritte si toglie dal disegno.
        let wide = values.iter().map(|v| v.1.width).fold(0.0, f32::max);
        let tall = values.first().map_or(0.0, |v| v.1.height);
        if let Some((t, n)) = title_of(name_axis).filter(|t| !t.0.is_empty() && !lying) {
            let f = self.words(&t, self.stage.read_text(&n, CharLook { bold: true, ..self.text }), r[2] - r[0]);
            let h = f.height;
            self.write(f, [(r[0] + r[2]) / 2.0, r[3]], Hold::Above);
            r[3] -= h + 3.0;
        }
        if let Some((t, n)) = title_of(value_axis).filter(|t| !t.0.is_empty() && !lying) {
            // In piedi, accanto all'asse.
            let f = self.words(&t, self.stage.read_text(&n, CharLook { bold: true, ..self.text }), r[3] - r[1]);
            let (w, h) = (f.width, f.height);
            let up = Move::from_parts([0.0, -1.0, 1.0, 0.0, r[0], (r[1] + r[3] + w) / 2.0]);
            self.stage.marks.push(Mark::new(up.then(self.to), What::Text(f)));
            r[0] += h + 3.0;
        }
        let most = if lying { (r[2] - r[0]) * 0.35 } else { ((r[2] - r[0] - wide) / count as f32).max(name_look.size * 1.5) };
        let names: Vec<Flow> = names.iter().map(|n| self.words(n, name_look, most)).collect();
        let (name_wide, name_tall) = (names.iter().map(|f| f.width).fold(0.0, f32::max), names.iter().map(|f| f.height).fold(0.0, f32::max));
        if lying {
            r = [r[0] + name_wide + 6.0, r[1], r[2] - wide / 2.0, r[3] - tall - 4.0];
        } else {
            r = [r[0] + wide + 6.0, r[1] + tall / 2.0, r[2], r[3] - if dots { tall } else { name_tall } - 5.0];
        }
        if r[2] - r[0] < 8.0 || r[3] - r[1] < 8.0 {
            return Some(());
        }
        if let Some(p) = plot.kid("spPr") {
            self.stage.boxed(&p, self.to, r);
        }

        let gray = Edge { stroke: Stroke { width: 0.75, dash: &[], cap: Cap::Butt, join: Join::Miter }, ink: Ink::Flat([134, 134, 134, 255]), ends: [None; 2] };
        let line_of = |s: &Stage, n: Option<Node>| -> Option<Edge> {
            let Some(ln) = n.and_then(|n| n.deep(&["spPr", "ln"])) else { return Some(gray.clone()) };
            if matches!(s.fill_of(&ln, [1.0; 2], None, None), Filled::Unsaid) { Some(gray.clone()) } else { s.line(&[ln], None, [1.0; 2]) }
        };
        let up = |v: f32| {
            let k = (v.clamp(low.min(high), high.max(low)) - low) / (high - low);
            if lying { r[0] + (r[2] - r[0]) * k } else { r[3] - (r[3] - r[1]) * k }
        };
        let grid = value_axis.and_then(|a| a.kid("majorGridlines")).and_then(|g| line_of(self.stage, Some(g)));
        for i in 0..=marks.min(100) {
            let p = up(low + tick * i as f32);
            if let Some(e) = &grid {
                let way = if lying { [[p, r[1]], [p, r[3]]] } else { [[r[0], p], [r[2], p]] };
                self.line(&way, e);
            }
        }
        for (v, f) in values {
            let p = up(v);
            if lying { self.write(f, [p, r[3] + 4.0], Hold::Below) } else { self.write(f, [r[0] - 5.0, p], Hold::Before) }
        }

        // Lo spazio di ogni nome.
        let cell = if lying { (r[3] - r[1]) / count as f32 } else { (r[2] - r[0]) / count as f32 };
        let along = |i: f32| if lying { r[3] - cell * i } else { r[0] + cell * i };
        let mut labels: Vec<(Flow, P, Hold)> = Vec::new();
        for (sort, g, series) in all {
            let stacked = grouping(g);
            let sums: Vec<f32> = (0..count).map(|i| series.iter().filter_map(|s| s.values.get(i).copied().flatten()).map(f32::abs).sum::<f32>().max(1e-20)).collect();
            let mut bottom = vec![(0.0f32, 0.0f32); count];
            let gap = g.kid("gapWidth").and_then(|k| k.val()).unwrap_or(150) as f32 / 100.0;
            let lap = if stacked > 0 { 1.0 } else { g.kid("overlap").and_then(|k| k.val()).unwrap_or(0) as f32 / 100.0 };
            let n = series.len().max(1) as f32;
            let bar = cell / (n - (n - 1.0) * lap + gap);
            for (k, s) in series.iter().enumerate() {
                let color = self.stage.point_color(s, None);
                let mut way: Vec<Option<P>> = Vec::new();
                let mut under: Vec<P> = Vec::new();
                for i in 0..count {
                    let Some(v) = s.values.get(i).copied().flatten() else {
                        way.push(None);
                        continue;
                    };
                    let v = if stacked == 2 { v / sums[i] } else { v };
                    let b = &mut bottom[i];
                    let (from, to) = match stacked {
                        0 => (0.0, v),
                        _ if v >= 0.0 => (b.0, b.0 + v),
                        _ => (b.1, b.1 + v),
                    };
                    if stacked > 0 {
                        if v >= 0.0 { b.0 = to } else { b.1 = to }
                    }
                    let spot;
                    match sort {
                        Sort::Bars => {
                            let at = along(i as f32) + (gap / 2.0 * bar + k as f32 * bar * (1.0 - lap)) * if lying { -1.0 } else { 1.0 };
                            let (p, q) = (up(from), up(to));
                            let rect = if lying { [p.min(q), at - bar, p.max(q), at] } else { [at, p.min(q), at + bar, p.max(q)] };
                            let many = g.kid("varyColors").is_some_and(|v| v.val() == Some(1)) && series.len() == 1;
                            let c = if many || s.node.kid("dPt").is_some() { self.stage.point_color(s, Some(i).filter(|_| many || dotted(s, i))) } else { color };
                            self.area(rectangle(rect), Ink::Flat(c));
                            let middle = [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0];
                            spot = Some(if stacked > 0 { (middle, Hold::Middle) } else if lying { ([rect[2] + 2.0, middle[1]], Hold::After) } else { ([middle[0], rect[1] - 1.0], Hold::Above) });
                        }
                        Sort::Dots => {
                            let xs: Vec<f32> = all.iter().flat_map(|g| &g.2).flat_map(|s| s.along.iter().flatten().copied()).collect();
                            let (a, b) = (xs.iter().copied().fold(0.0, f32::min), xs.iter().copied().fold(f32::MIN, f32::max));
                            let t = step(b - a);
                            let b = rusty_math::ceilf(b / t) * t;
                            let x = s.along.get(i).copied().flatten().unwrap_or(i as f32 + 1.0);
                            let p = [r[0] + (x - a) / (b - a).max(1e-6) * (r[2] - r[0]), up(to)];
                            way.push(Some(p));
                            spot = Some(([p[0], p[1] - 4.0], Hold::Above));
                        }
                        _ => {
                            let i = i as f32 + if *sort == Sort::Areas { if count > 1 { i as f32 / (count - 1) as f32 } else { 0.5 } } else { 0.5 };
                            let p = [along(i), up(to)];
                            under.push([p[0], up(from)]);
                            way.push(Some(p));
                            spot = Some(([p[0], p[1] - 4.0], Hold::Above));
                        }
                    }
                    if let (Some((t, look)), Some((p, hold))) = (self.label(g, s, i, sums[i]), spot) {
                        labels.push((self.words(&t, look, f32::INFINITY), p, hold));
                    }
                }
                if *sort == Sort::Areas {
                    let mut shape: Vec<P> = way.iter().flatten().copied().collect();
                    shape.extend(under.iter().rev());
                    self.area(polygon(&shape), Ink::Flat(color));
                } else if *sort != Sort::Bars {
                    self.joined(s, &way, color, *sort == Sort::Dots && g.kid("scatterStyle").is_some_and(|k| k.is("val", "lineMarker")) && s.node.deep(&["spPr", "ln", "noFill"]).is_some());
                }
            }
        }
        // Gli assi sopra a tutto, e i nomi.
        let zero = up(0.0f32.max(low));
        if let Some(e) = name_axis.filter(|a| !a.kid("delete").is_some_and(|d| d.val() == Some(1))).and_then(|a| line_of(self.stage, Some(*a))) {
            let way = if lying { [[zero, r[1]], [zero, r[3]]] } else { [[r[0], zero], [r[2], zero]] };
            self.line(&way, &e);
        }
        if let Some(e) = value_axis.filter(|a| !a.kid("delete").is_some_and(|d| d.val() == Some(1))).and_then(|a| line_of(self.stage, Some(*a))) {
            let way = if lying { [[r[0], r[3]], [r[2], r[3]]] } else { [[r[0], r[1]], [r[0], r[3]]] };
            self.line(&way, &e);
        }
        // Se non ci stanno tutti se ne salta qualcuno.
        let each = if lying { (name_tall / cell) as usize + 1 } else { ((name_wide + 2.0) / cell) as usize + 1 };
        for (i, f) in names.into_iter().enumerate().filter(|(i, _)| i % each == 0) {
            let p = along(i as f32 + 0.5);
            if lying { self.write(f, [r[0] - 5.0, p], Hold::Before) } else { self.write(f, [p, r[3] + 4.0], Hold::Below) }
        }
        for (f, p, hold) in labels {
            self.write(f, p, hold);
        }
        Some(())
    }

    /// Una linea da un punto all'altro, con i suoi segni.
    fn joined(&mut self, s: &Series, way: &[Option<P>], color: Rgba, only: bool) {
        let width = s.node.deep(&["spPr", "ln"]).and_then(|l| l.number("w")).map_or(2.25, |w| w as f32 / crate::look::EMU);
        let edge = Edge { stroke: Stroke { width, dash: &[], cap: Cap::Round, join: Join::Round }, ink: Ink::Flat(color), ends: [None; 2] };
        if !only {
            for run in way.split(Option::is_none) {
                let points: Vec<P> = run.iter().flatten().copied().collect();
                if points.len() > 1 {
                    self.line(&points, &edge);
                }
            }
        }
        let marker = s.node.kid("marker");
        if marker.and_then(|m| m.kid("symbol")).is_some_and(|k| k.is("val", "none")) {
            return;
        }
        let half = marker.and_then(|m| m.kid("size")).and_then(|k| k.val()).unwrap_or(5) as f32 / 2.0;
        for [x, y] in way.iter().flatten().copied() {
            let shape: Vec<P> = (0..12).map(|i| i as f32 * TAU / 12.0).map(|a| [x + half * rusty_math::cosf(a), y + half * rusty_math::sinf(a)]).collect();
            self.area(polygon(&shape), Ink::Flat(color));
        }
    }
}

fn title_of<'a>(axis: Option<&Node<'a>>) -> Option<(String, Node<'a>)> {
    let t = axis?.kid("title")?;
    Some((t.deep(&["tx", "rich"]).and_then(|r| Body::read(r.raw)).map_or(String::new(), |b| b.text()), t))
}

/// Un punto ha un colore suo.
fn dotted(s: &Series, i: usize) -> bool {
    s.node.kids().any(|k| k.name() == "dPt" && k.kid("idx").and_then(|n| n.val()) == Some(i as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_as_asked() {
        assert_eq!([written(1234.5, "#,##0.00"), written(0.256, "0%"), written(20.4, "General"), written(-3.0, ""), written(0.0, "General")], ["1.234,50", "26%", "20,4", "-3", "0"]);
    }

    #[test]
    fn steps_are_round() {
        assert_eq!([step(90.0), step(1.0), step(7.0)], [20.0, 0.2, 2.0]);
    }
}

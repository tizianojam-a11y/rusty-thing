//! Gli schemi (SmartArt). PowerPoint tiene da parte il disegno già fatto, e si usa quello. Quelli vecchi non ce l'hanno: si
//! mettono in colonna le voci, ognuna con le sue sotto, che almeno si leggono.

use crate::{
    body::Body,
    flow::{Room, flow},
    geom,
    look::Align,
    node::Node,
    scene::{Ink, Mark, What},
    stage::{Base, Frame, Source, Space, Stage, filled, shift},
};
use alloc::{string::String, vec::Vec};
use rusty_pen::Move;

const MOST: usize = 4 << 20;

impl Stage<'_> {
    pub(crate) fn diagram(&mut self, data: &str, space: &Space, f: &Frame) {
        let read = |part: &str| self.src.archive.text(part, MOST).and_then(Result::ok);
        let links = self.src.links;
        let model = links.iter().find(|l| l.id == data).and_then(|l| read(&l.target));
        let named = model.as_ref().and_then(|x| {
            let id = x.split("relId=\"").nth(1)?.split('"').next()?;
            links.iter().find(|l| l.id == id).map(|l| l.target.clone())
        });
        let drawn = named.and_then(|part| Some((read(&part)?, part)));
        let Some((xml, part)) = drawn else {
            if let Some(m) = model {
                self.listed(&m, space, f);
            }
            return;
        };
        let links = rusty_zip::parts::links(self.src.archive, &part);
        // Il disegno ha le sue misure, con l'angolo in quello del riquadro. Il testo, qui, non si cambia.
        let mut inner = Stage::new(Source { links: &links, edit: false, ..self.src });
        let space = space.moved(f.off[0], f.off[1]);
        if let Some(tree) = Node::first(&xml).and_then(|d| d.kid("spTree")) {
            for k in tree.kids() {
                inner.object(&k, &space, None);
            }
        }
        self.marks.append(&mut inner.marks);
    }

    /// Le voci in colonna.
    fn listed(&mut self, model: &str, space: &Space, f: &Frame) {
        let Some(root) = Node::first(model) else { return };
        let points: Vec<(String, Option<Node>, bool)> = root
            .kid("ptLst")
            .into_iter()
            .flat_map(|l| l.kids())
            .filter(|p| matches!(p.tag.get("type").as_deref(), None | Some("node" | "asst" | "doc")))
            .filter_map(|p| Some((p.tag.get("modelId")?.into_owned(), p.kid("t"), p.is("type", "doc"))))
            .collect();
        let mut ties: Vec<(String, String, i32)> = root
            .kid("cxnLst")
            .into_iter()
            .flat_map(|l| l.kids())
            .filter(|c| c.tag.get("type").is_none_or(|t| t == "parOf"))
            .filter_map(|c| Some((c.tag.get("srcId")?.into_owned(), c.tag.get("destId")?.into_owned(), c.number("srcOrd").unwrap_or(0))))
            .collect();
        ties.sort_by_key(|t| t.2);
        let below = |id: &str| ties.iter().filter(|t| t.0 == id).filter_map(|t| points.iter().find(|p| p.0 == t.1)).collect::<Vec<_>>();
        let Some(doc) = points.iter().find(|p| p.2) else { return };
        let mut tops = below(&doc.0);
        // Una voce sola in cima a tutto è un titolo: contano quelle sotto.
        let head = if tops.len() == 1 && !below(&tops[0].0).is_empty() { Some(tops.remove(0)) } else { None };
        if let Some(h) = head {
            tops = below(&h.0);
        }
        if tops.is_empty() {
            return;
        }
        let space = space.moved(f.off[0], f.off[1]);
        let gap = 6.0;
        let rows = 1 + tops.iter().map(|t| below(&t.0).len()).max().unwrap_or(0).min(6) + usize::from(head.is_some());
        let (wide, high) = ((f.size[0] + gap) / tops.len() as f32 - gap, (f.size[1] + gap) / rows as f32 - gap);
        let mut y = 0.0;
        if let Some(h) = head {
            self.item(h.1, &space, [0.0, 0.0, f.size[0], high], 0);
            y = high + gap;
        }
        for (i, t) in tops.iter().enumerate() {
            let x = (wide + gap) * i as f32;
            self.item(t.1, &space, [x, y, wide, high], 1);
            for (k, b) in below(&t.0).iter().take(6).enumerate() {
                self.item(b.1, &space, [x, y + (high + gap) * (k + 1) as f32, wide, high], 2);
            }
        }
    }

    fn item(&mut self, text: Option<Node>, space: &Space, [x, y, w, h]: [f32; 4], level: usize) {
        if w < 2.0 || h < 2.0 {
            return;
        }
        let to = shift(x, y).then(space.to);
        let [r, g, b] = self.src.theme.colors[4 + level];
        self.marks.push(filled(to, geom::preset("roundRect", w, h, &[]).outlines.remove(0).els, Ink::Flat([r, g, b, 255])));
        let Some(body) = text.and_then(|t| Body::read(t.raw)) else { return };
        let mut looks = self.looks(&body, &[], "", false, Some(Base { color: Some([255; 4]), ..Base::default() }));
        looks.iter_mut().for_each(|l| l.para.align = Align::Center);
        let mut room = Room { width: (w - 8.0).max(1.0), scale: 1.0, tight: 0.0 };
        let mut f = flow(self.src.faces, &body, &looks, room, "");
        while f.height > h - 4.0 && room.scale > 0.2 {
            room.scale *= 0.9;
            f = flow(self.src.faces, &body, &looks, room, "");
        }
        let at = [4.0, (h - f.height) / 2.0];
        self.marks.push(Mark::new(Move::from_parts([1.0, 0.0, 0.0, 1.0, at[0], at[1]]).then(to), What::Text(f)));
    }
}

//! Il cavalletto: le diapositive si dipingono su una tela in memoria, a strisce, e sullo schermo si copia.
//!
//! Le strisce le fanno insieme i due fili, ognuno la sua; quando si cambia qualcosa si rifanno solo quelle dov'era e dov'è.
//! Il secondo filo, se nessuno lo chiama, scioglie le immagini e dipinge le miniature e la prossima diapositiva.

use alloc::{sync::Arc, vec, vec::Vec};
use core::{
    hint::spin_loop,
    sync::atomic::{AtomicU32, Ordering},
};
use rusty_image::Want;
use rusty_pen::Area;
use rusty_sdk::{
    aside::{self, Shared},
    jpeg,
};
use rusty_show::scene::{Choice, Photo, Photos, Scene, Tools, View};
use rusty_type::faces::Faces;
use rusty_ui::{Painter, Rect};

/// Righe di una striscia.
const ROWS: i32 = 16;

/// Le immagini che servono a una scena.
#[derive(Default, Clone)]
pub struct Prints(Vec<(u32, Arc<Photo>)>);

impl Photos for Prints {
    fn photo(&self, n: u32) -> Option<&Photo> {
        self.0.iter().find(|p| p.0 == n).map(|p| &*p.1)
    }
}

/// Delle strisce da dipingere. Chi arriva ne prende una alla volta.
pub struct Work {
    scene: Arc<Scene>,
    faces: Arc<Faces>,
    prints: Arc<Prints>,
    view: View,
    width: i32,
    choice: Choice,
    todo: Shared<Vec<(usize, Vec<u16>)>>,
    done: Shared<Vec<(usize, Vec<u16>)>>,
    /// Quanti fili ci stanno lavorando.
    busy: AtomicU32,
}

impl Work {
    fn run(&self) {
        let mut tools = Tools::default();
        loop {
            // Prima si dice di esserci, e poi si prende: chi non trova più strisce sa se ne mancano.
            self.busy.fetch_add(1, Ordering::AcqRel);
            let Some((n, mut rows)) = self.todo.with(Vec::pop) else {
                self.busy.fetch_sub(1, Ordering::AcqRel);
                return;
            };
            let y = n as i32 * ROWS;
            let area = Area::new(0, y, self.width, y + rows.len() as i32 / self.width);
            self.scene.paint(self.view, area, &mut rows, &mut tools, &self.faces, &*self.prints, self.choice);
            self.done.with(|d| d.push((n, rows)));
            self.busy.fetch_sub(1, Ordering::AcqRel);
        }
    }

    fn is_over(&self) -> bool {
        self.todo.with(|t| t.is_empty()) && self.busy.load(Ordering::Acquire) == 0
    }

    /// Aiuta finché non è finito.
    fn finish(&self) {
        self.run();
        while self.busy.load(Ordering::Acquire) > 0 {
            spin_loop();
        }
    }
}

/// Un'immagine da sciogliere: il suo numero, e quanto grande.
type Size = (u32, u32);

struct Talk {
    /// Da fare subito, in due.
    help: Option<Arc<Work>>,
    photo: Option<(u32, Size, Vec<u8>)>,
    /// Da fare con calma, da solo.
    back: Option<Arc<Work>>,
    got: Option<(u32, Size, Option<Photo>)>,
}

static TALK: Shared<Talk> = Shared::new(Talk { help: None, photo: None, back: None, got: None });

enum Job {
    Help(Arc<Work>),
    Photo(u32, Size, Vec<u8>),
    Back(Arc<Work>),
}

/// Da chiamare una volta, quando l'app parte.
pub fn start() {
    aside::start(|side| {
        loop {
            let job = TALK.with(|t| {
                let help = t.help.take().map(Job::Help);
                help.or_else(|| t.photo.take().map(|p| Job::Photo(p.0, p.1, p.2))).or_else(|| t.back.take().map(Job::Back))
            });
            match job {
                Some(Job::Help(w)) => side.work(|| w.run()),
                Some(Job::Photo(n, size, data)) => {
                    let got = side.work(|| decode(&data, size));
                    drop(data);
                    TALK.with(|t| t.got = Some((n, size, got)));
                    side.ring();
                }
                Some(Job::Back(w)) => {
                    side.work(|| w.run());
                    side.ring();
                }
                None => side.rest(),
            }
        }
    });
}

/// Se un'immagine può lasciar vedere ciò che c'è dietro.
fn clear(data: &[u8]) -> bool {
    match data {
        [0x89, b'P', b'N', b'G', ..] => matches!(data.get(25), Some(4 | 6)) || data[..data.len().min(4096)].windows(4).any(|w| w == b"tRNS"),
        [b'G', b'I', b'F', ..] => true,
        _ => false,
    }
}

fn decode(data: &[u8], (width, height): Size) -> Option<Photo> {
    let get = |under| jpeg::decode(data, Want { width, height, under, as_is: true });
    let black = get([0; 3])?;
    Some(if clear(data) {
        let white = get([255; 3])?;
        Photo::new(black.width, black.height, black.pixels, &white.pixels)
    } else {
        Photo { width: black.width, height: black.height, pixels: black.pixels, veil: Vec::new() }
    })
}

/// Byte di immagini sciolte che si tengono.
const MOST: usize = 4 << 20;

struct Known {
    n: u32,
    /// Quanto la si è chiesta: più grande di com'è non diventa.
    size: Size,
    /// Niente, se non si legge.
    photo: Option<Arc<Photo>>,
}

impl Known {
    fn weight(&self) -> usize {
        self.photo.as_ref().map_or(0, |p| p.pixels.len() * 2 + p.veil.len())
    }

    fn fits(&self, (w, h): Size) -> bool {
        self.photo.is_none() || self.size.0 * 100 >= w * 97 && self.size.1 * 100 >= h * 97
    }
}

/// Le immagini sciolte. Per ultime quelle viste da poco.
#[derive(Default)]
pub struct Gallery {
    known: Vec<Known>,
    busy: bool,
    /// Quella in lavorazione non serve più a nessuno.
    lost: bool,
}

/// Grande quanto serve, senza superare di molto lo schermo.
fn measure((w, h): Size) -> Size {
    let k = (1400.0 / w as f32).min(1000.0 / h as f32).min(1.0);
    (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1))
}

impl Gallery {
    pub fn clear(&mut self) {
        self.known.clear();
        self.lost = self.busy;
    }

    /// Servono queste. Se ne manca una, e il secondo filo è libero, gliela si dà. `true`: ci sono tutte.
    pub fn want(&mut self, all: &[(u32, u32, u32)], mut data: impl FnMut(u32) -> Option<Vec<u8>>) -> bool {
        let mut whole = true;
        for &(n, w, h) in all {
            let size = measure((w, h));
            if let Some(i) = self.known.iter().position(|k| k.n == n && k.fits(size)) {
                let k = self.known.remove(i);
                self.known.push(k);
                continue;
            }
            if self.busy {
                whole = false;
                continue;
            }
            match data(n) {
                Some(d) => {
                    (self.busy, whole) = (true, false);
                    TALK.with(|t| t.photo = Some((n, size, d)));
                    aside::ring();
                }
                None => self.put(n, size, None),
            }
        }
        whole
    }

    fn put(&mut self, n: u32, size: Size, photo: Option<Photo>) {
        // Una poco più piccola non serve più; una miniatura sì, perché rimpicciolire all'ultimo viene male.
        self.known.retain(|k| k.n != n || k.size.0 * 3 < size.0 || k.size.0 > size.0);
        self.known.push(Known { n, size, photo: photo.map(Arc::new) });
        let mut all: usize = self.known.iter().map(Known::weight).sum();
        while all > MOST && self.known.len() > 1 {
            all -= self.known.remove(0).weight();
        }
    }

    /// Ritira ciò che è pronto, e dice quale immagine era.
    pub fn tick(&mut self) -> Option<u32> {
        let (n, size, got) = TALK.with(|t| t.got.take())?;
        self.busy = false;
        if core::mem::take(&mut self.lost) {
            return None;
        }
        self.put(n, size, got);
        Some(n)
    }

    /// Le migliori che ci sono: la più piccola che basta, se no la più grande.
    pub fn prints(&self, all: &[(u32, u32, u32)]) -> Arc<Prints> {
        let pick = |&(n, w, h): &(u32, u32, u32)| {
            let mine = || self.known.iter().filter(move |k| k.n == n && k.photo.is_some());
            let size = measure((w, h));
            let best = mine().filter(|k| k.fits(size)).min_by_key(|k| k.size.0).or_else(|| mine().max_by_key(|k| k.size.0));
            best.and_then(|k| Some((n, k.photo.clone()?)))
        };
        Arc::new(Prints(all.iter().filter_map(pick).collect()))
    }
}

/// Una tela: la diapositiva grande quanto si vede.
#[derive(Default)]
pub struct Sheet {
    pub w: i32,
    pub h: i32,
    /// Pixel per punto.
    pub scale: f32,
    strips: Vec<Vec<u16>>,
    stale: Vec<bool>,
}

impl Sheet {
    /// La più grande che sta in `room`.
    pub fn new(size: [f32; 2], room: (i32, i32)) -> Self {
        let scale = (room.0 as f32 / size[0]).min(room.1 as f32 / size[1]);
        let (w, h) = ((size[0] * scale + 0.01) as i32, (size[1] * scale + 0.01) as i32);
        let n = (h as usize).div_ceil(ROWS as usize);
        Self { w: w.max(1), h: h.max(1), scale, strips: (0..n).map(|_| Vec::new()).collect(), stale: vec![true; n] }
    }

    fn view(&self) -> View {
        View { scale: self.scale, left: 0.0, top: 0.0 }
    }

    /// Da rifare tutta, o solo dove cade un riquadro della diapositiva.
    pub fn spoil(&mut self, part: Option<[f32; 4]>) {
        let (from, to) = match part {
            None => (0, self.stale.len()),
            Some(b) => {
                let row = |y: f32| ((y * self.scale) as i32).clamp(0, self.h) / ROWS;
                (row(b[1] - 2.0) as usize, (row(b[3] + 3.0) as usize + 1).min(self.stale.len()))
            }
        };
        self.stale[from.min(to)..to].fill(true);
    }

    pub fn is_stale(&self) -> bool {
        self.stale.contains(&true)
    }

    fn work(&mut self, scene: &Arc<Scene>, faces: &Arc<Faces>, prints: Arc<Prints>, choice: Choice) -> Arc<Work> {
        let mut todo = Vec::new();
        // Si comincia dall'alto: chi prende, prende in fondo.
        for n in (0..self.stale.len()).rev().filter(|n| self.stale[*n]) {
            let rows = ROWS.min(self.h - n as i32 * ROWS);
            let mut strip = core::mem::take(&mut self.strips[n]);
            strip.resize((rows * self.w) as usize, 0);
            todo.push((n, strip));
        }
        let done = Vec::with_capacity(todo.len());
        Arc::new(Work { scene: scene.clone(), faces: faces.clone(), prints, view: self.view(), width: self.w, choice, todo: Shared::new(todo), done: Shared::new(done), busy: AtomicU32::new(0) })
    }

    fn take(&mut self, work: &Work) {
        for (n, rows) in work.done.with(core::mem::take) {
            (self.strips[n], self.stale[n]) = (rows, false);
        }
    }

    /// Dipinge ciò che è da rifare, in due. `false`: non c'era niente.
    pub fn draw(&mut self, scene: &Arc<Scene>, faces: &Arc<Faces>, prints: Arc<Prints>, choice: Choice) -> bool {
        if !self.is_stale() {
            return false;
        }
        let work = self.work(scene, faces, prints, choice);
        TALK.with(|t| t.help = Some(work.clone()));
        aside::ring();
        work.finish();
        TALK.with(|t| t.help = None);
        self.take(&work);
        true
    }

    /// La copia sullo schermo, con l'angolo in `at`. Le strisce che mancano restano com'erano.
    pub fn paint(&self, p: &mut Painter, (x, y): (i32, i32)) {
        p.rows(Rect::new(x, y, self.w, self.h), |row, from, to| {
            let (line, from) = ((row - y) as usize, (from - x) as usize);
            let strip = &self.strips[line / ROWS as usize];
            if let Some(line) = strip.get(line % ROWS as usize * self.w as usize..).filter(|l| !l.is_empty()) {
                to.copy_from_slice(&line[from..from + to.len()]);
            }
        });
    }
}

/// Una tela che il secondo filo dipinge con calma.
#[derive(Default)]
pub struct Back {
    now: Option<(Sheet, Arc<Work>)>,
}

impl Back {
    pub fn is_free(&self) -> bool {
        self.now.is_none()
    }

    pub fn start(&mut self, mut sheet: Sheet, scene: &Arc<Scene>, faces: &Arc<Faces>, prints: Arc<Prints>, choice: Choice) {
        let work = sheet.work(scene, faces, prints, choice);
        TALK.with(|t| t.back = Some(work.clone()));
        aside::ring();
        self.now = Some((sheet, work));
    }

    /// La tela, se è finita.
    pub fn tick(&mut self) -> Option<Sheet> {
        let (mut sheet, work) = self.now.take_if(|n| n.1.is_over())?;
        sheet.take(&work);
        Some(sheet)
    }

    /// La tela subito: ciò che manca si fa in due.
    pub fn rush(&mut self) -> Option<Sheet> {
        let (mut sheet, work) = self.now.take()?;
        work.finish();
        TALK.with(|t| t.back = None);
        sheet.take(&work);
        Some(sheet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheets_know_what_is_old() {
        let mut s = Sheet::new([960.0, 540.0], (824, 500));
        assert_eq!((s.w, s.h, s.strips.len()), (824, 463, 29));
        s.stale.fill(false);
        s.spoil(Some([0.0, 100.0, 50.0, 120.0]));
        let old: Vec<usize> = (0..29).filter(|n| s.stale[*n]).collect();
        assert_eq!(old, [5, 6]);
        s.spoil(Some([0.0, -100.0, 50.0, -80.0]));
        s.spoil(Some([0.0, 900.0, 50.0, 980.0]));
        assert!(s.stale[0] && s.stale[28]);
        let tall = Sheet::new([720.0, 540.0], (824, 500));
        assert_eq!((tall.w, tall.h), (666, 500));
    }

    #[test]
    fn small_and_big_pictures_live_together() {
        let mut g = Gallery::default();
        let one = |w: usize, h: usize| Some(Photo { width: w, height: h, pixels: vec![0; w * h], veil: Vec::new() });
        g.put(1, (160, 90), one(160, 90));
        g.put(1, (800, 450), one(800, 450));
        let side = |g: &Gallery, w| g.prints(&[(1, w, w * 9 / 16)]).photo(1).map(|p| p.width);
        assert_eq!((side(&g, 160), side(&g, 600), side(&g, 1400)), (Some(160), Some(800), Some(800)));
        assert!(g.want(&[(1, 780, 440), (2, 10, 10)], |n| (n == 1).then(|| panic!("c'è già"))));
        assert!(g.want(&[(2, 800, 800)], |_| panic!("si sa già che non si legge")));
        for n in 3..9 {
            g.put(n, (1000, 1000), one(1000, 1000));
        }
        assert_eq!(g.known.len(), 2);
    }
}

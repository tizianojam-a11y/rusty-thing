//! YouTube: un'app nostra, senza account (piano Y). "Per te" mescola gli ultimi video dei canali seguiti (dai feed
//! pubblici), "Cerca" usa la ricerca interna del sito, e "Dopo", "Preferiti" e "Visti" stanno sulla microSD. Le
//! richieste sono in `rusty-tube`, le schermate in [`face`], ciò che si ricorda in [`store`].
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod face;
pub mod player;
pub mod store;

use alloc::{boxed::Box, string::String, vec::Vec};
use face::{CELL_H, COLUMNS, Face, Focus, Open, PAGES, Page};
use rusty_image::{Picture, Want};
use rusty_sdk::{
    App,
    files::{self, Buffer, Task, poll},
    input, log, now, wait_until,
};
use rusty_tube::{
    Page as Results, Video,
    watch::{Details, Stream},
};
use rusty_ui::{
    Bands, Buffers, Painter, Rect,
    input::{Gesture, Pointer},
    keyboard::KeyEvent,
    steer::{Step, Steer},
    strings::Lang,
    theme::DARK,
};
use rusty_web::{Error, Options, net::Net};
use store::{List, Store};

/// Lo sfondo del video: nero.
struct Black;

impl rusty_sdk::Picture for Black {
    fn paint(&self, rows: &mut [u16], _width: usize, _y: usize) {
        rows.fill(0);
    }
}

/// Le fasce da ridisegnare che dice la tastiera: qui si ridisegna sempre tutto.
fn nothing() -> Bands {
    Bands::NONE
}

type Job<T> = Option<Task<Result<T, Error>>>;
/// Lavori che corrono insieme, ognuno col suo nome (un canale, una miniatura).
type Jobs<T> = Vec<(String, Task<Result<T, Error>>)>;

/// Un'app ha al massimo quattro prese di rete (`rusty_abi::SOCKETS`): ogni richiesta ne tiene una finché non ha finito.
const SOCKETS: usize = rusty_sdk::abi::SOCKETS;
/// Quante richieste di miniature insieme, e di feed dei canali, dentro quel limite.
const THUMBS_AT_ONCE: usize = 3;
const FEEDS_AT_ONCE: usize = 3;
/// Dopo quanto si riprova una miniatura che non è arrivata.
const RETRY: u64 = 8_000_000;
/// Miniature tenute in memoria (73 KB l'una).
const THUMBS_KEPT: usize = 36;

/// Le righe del video più alto che si sceglie: 360p va a 25 quadri al secondo, e nelle scene più pesanti ne salta qualcuno
/// (vedi docs/bench/bench.md).
const MOST_LINES: u32 = 360;
/// Video per canale nella playlist mista.
const PER_CHANNEL: usize = 2;

/// Scarica e scioglie una miniatura.
async fn thumbnail(url: String, want: Want) -> Result<Picture, Error> {
    let t = now();
    let o = Options { accept: "image/jpeg", most: 512 << 10, ..Options::default() };
    let r = rusty_web::get(&mut Net::web(), &url, &o).await?;
    if r.status() != 200 {
        return Err(Error::Strange);
    }
    let got = now();
    let p = rusty_sdk::jpeg::decode(&r.body, want).ok_or(Error::Strange)?;
    log!("youtube: miniatura {}x{}, {} KB in {} ms, sciolta in {} ms", p.width, p.height, r.body.len() / 1024, (got - t) / 1000, (now() - got) / 1000);
    Ok(p)
}

const SMALL_THUMB: Want = Want { width: face::THUMB_W as u32, height: face::THUMB_H as u32, under: [0; 3], as_is: false };
const BIG_THUMB: Want = Want { width: face::BIG.w as u32, height: face::BIG.h as u32, under: [0; 3], as_is: false };

/// La miniatura grande (1280×720), o quella media se il video è vecchio e non l'ha.
async fn big(id: String) -> Result<Picture, Error> {
    match thumbnail(alloc::format!("https://i.ytimg.com/vi/{id}/hq720.jpg"), BIG_THUMB).await {
        Ok(p) => Ok(p),
        Err(_) => thumbnail(rusty_tube::thumbnail(&id), BIG_THUMB).await,
    }
}

async fn channel(id: String) -> Result<Vec<Video>, Error> {
    let t = now();
    let got = rusty_tube::channel(&mut Net::web(), &id, true, None).await?;
    let v: Vec<Video> = got.map(|(feed, _)| rusty_tube::watch::from_feed(&feed)).unwrap_or_default();
    log!("youtube: canale, {} video in {} ms", v.len(), (now() - t) / 1000);
    Ok(v)
}

async fn search(query: String, next: Option<String>, language: u32) -> Result<Results, Error> {
    let t = now();
    let r = rusty_tube::search(&mut Net::web(), &query, next.as_deref(), language).await;
    match &r {
        Ok(p) => log!("youtube: ricerca, {} video in {} ms", p.videos.len(), (now() - t) / 1000),
        Err(e) => log!("youtube: ricerca fallita, {e:?} dopo {} ms", (now() - t) / 1000),
    }
    r
}

async fn details(id: String, language: u32) -> Result<Details, Error> {
    let t = now();
    let r = rusty_tube::watch::details(&mut Net::web(), &id, language).await;
    match &r {
        Ok(d) => log!("youtube: dettagli in {} ms, {} flussi, {} H.264, descrizione {} caratteri", (now() - t) / 1000, d.streams.len(), d.streams.iter().filter(|s| s.is_avc()).count(), d.description.chars().count()),
        Err(e) => log!("youtube: dettagli falliti, {e:?} dopo {} ms", (now() - t) / 1000),
    }
    r
}

async fn load() -> Result<String, files::Error> {
    let file = files::open(store::FILE).await?;
    let (data, n) = file.read(0, Buffer::new(file.size as usize)).await?;
    Ok(String::from_utf8_lossy(&data[..n.min(file.size as usize)]).into_owned())
}

async fn save(text: String) -> Result<(), files::Error> {
    let t = now();
    let r = write(&text).await;
    log!("youtube: liste salvate, {} byte in {} ms, {:?}", text.len(), (now() - t) / 1000, r);
    r
}

async fn write(text: &str) -> Result<(), files::Error> {
    match files::make_folder(store::FOLDER).await {
        Ok(()) | Err(files::Error::Exists) => {}
        Err(e) => return Err(e),
    }
    let mut draft = files::create(store::FILE, text.len() as u64).await?;
    let mut data = Buffer::new(text.len());
    data[..text.len()].copy_from_slice(text.as_bytes());
    draft.write(data, text.len()).await?;
    draft.replace(store::FILE).await
}

struct Tube {
    face: Face,
    store: Store,
    language: u32,
    loading: Option<Task<Result<String, files::Error>>>,
    saving: Option<Task<Result<(), files::Error>>>,
    /// Da salvare appena finisce il salvataggio in corso.
    save_again: bool,
    // "Per te": i canali ancora da chiedere, quelli in corso, e i video arrivati per canale.
    feeds_wanted: Vec<String>,
    feeds: Jobs<Vec<Video>>,
    feed_videos: Vec<(String, Vec<Video>)>,
    feed_failed: bool,
    // Cerca.
    searching: Job<Results>,
    next: Option<String>,
    results: Vec<Video>,
    // Miniature in arrivo, e quelle non arrivate con quando riprovarle.
    thumbs: Jobs<Picture>,
    missed: Vec<(String, u64)>,
    // Il video aperto.
    details: Job<Details>,
    big: Job<Picture>,
    /// I flussi del video aperto, la loro preparazione, e il video in corso con la memoria interna dei due core.
    streams: Vec<Stream>,
    preparing: Job<player::Ready>,
    picked: Option<Stream>,
    play: Option<player::Play>,
    fast: Option<(&'static mut [u8], &'static mut [u8])>,
    // Il dito e il controller.
    down: Option<(i32, i32)>,
    dragged: bool,
    scroll_from: i32,
    steer: Steer,
    dirty: bool,
}

impl Tube {
    fn new(language: u8, fast: &'static mut [u8]) -> Self {
        let lang = Lang::from_code(language);
        let mut t = Self {
            face: Face::new(lang),
            store: Store::default(),
            language: language as u32,
            loading: Some(Box::pin(load())),
            saving: None,
            save_again: false,
            feeds_wanted: Vec::new(),
            feeds: Vec::new(),
            feed_videos: Vec::new(),
            feed_failed: false,
            searching: None,
            next: None,
            results: Vec::new(),
            thumbs: Vec::new(),
            missed: Vec::new(),
            details: None,
            big: None,
            streams: Vec::new(),
            preparing: None,
            picked: None,
            play: None,
            fast: Some(fast.split_at_mut(fast.len() / 2)),
            down: None,
            dragged: false,
            scroll_from: 0,
            steer: Steer::new(),
            dirty: true,
        };
        t.face.status = Some(t.face.words.loading.into());
        t
    }

    fn remember(&mut self) {
        if self.saving.is_some() {
            self.save_again = true;
        } else {
            self.saving = Some(Box::pin(save(self.store.text())));
        }
    }

    /// Richiede i feed di tutti i canali seguiti.
    fn refresh_feed(&mut self) {
        self.feeds_wanted = self.store.channels.iter().map(|c| c.id.clone()).collect();
        self.feed_videos.retain(|(id, _)| self.store.follows(id));
        self.feed_failed = false;
    }

    /// Mette nella griglia ciò che si vede nella pagina scelta.
    fn fill(&mut self) {
        let f = &mut self.face;
        f.status = None;
        match f.page {
            Page::Feed => {
                let mut groups = alloc::vec![String::from(f.words.all)];
                groups.extend(self.store.groups());
                f.groups = groups;
                f.group = f.group.min(f.groups.len() - 1);
                let group = (f.group > 0).then(|| f.groups[f.group].clone());
                let feeds: Vec<Vec<Video>> = self
                    .feed_videos
                    .iter()
                    .filter(|(id, _)| group.as_ref().is_none_or(|g| self.store.channels.iter().any(|c| &c.id == id && &c.group == g)))
                    .map(|(_, v)| v.clone())
                    .collect();
                f.grid = rusty_tube::watch::mix(feeds, PER_CHANNEL);
                let busy = !self.feeds.is_empty() || !self.feeds_wanted.is_empty();
                if f.grid.is_empty() {
                    f.status = Some(String::from(if self.store.channels.is_empty() {
                        f.words.nothing_followed
                    } else if busy || self.loading.is_some() {
                        f.words.loading
                    } else if self.feed_failed {
                        f.words.no_net
                    } else {
                        f.words.empty_list
                    }));
                }
            }
            Page::Search => {
                f.grid = self.results.clone();
                if f.grid.is_empty() && !f.typing {
                    f.status = Some(String::from(if self.searching.is_some() {
                        f.words.loading
                    } else if f.query.is_empty() {
                        f.words.search_first
                    } else {
                        f.words.nothing_found
                    }));
                }
            }
            Page::Channels => {
                f.grid.clear();
                f.channels = self.store.channels.iter().map(|c| face::ChannelRow { name: c.name.clone(), group: c.group.clone() }).collect();
                if f.channels.is_empty() {
                    f.status = Some(f.words.nothing_followed.into());
                }
            }
            Page::Later | Page::Favorites | Page::Seen => {
                let list = match f.page {
                    Page::Later => List::Later,
                    Page::Favorites => List::Favorites,
                    _ => List::Seen,
                };
                f.grid = self.store.lists[list as usize].clone();
                if f.grid.is_empty() {
                    f.status = Some(f.words.empty_list.into());
                }
            }
        }
        f.scroll = f.scroll.min(f.most_scroll());
        self.dirty = true;
    }

    fn go(&mut self, page: Page) {
        let f = &mut self.face;
        f.open = None;
        self.details = None;
        self.big = None;
        if f.page != page {
            f.page = page;
            f.scroll = 0;
        }
        f.typing = page == Page::Search && f.query.is_empty();
        if f.typing {
            f.keyboard.reset(&mut nothing());
            f.keyboard.set_ready(false, &mut nothing());
        }
        if page == Page::Feed && self.feeds.is_empty() && self.feeds_wanted.is_empty() && self.feed_videos.is_empty() {
            self.refresh_feed();
        }
        self.fill();
    }

    fn open(&mut self, v: Video) {
        let s = &self.store;
        self.face.open = Some(Open {
            followed: s.follows(&v.channel_id),
            later: s.has(List::Later, &v.id),
            favorite: s.has(List::Favorites, &v.id),
            description: String::new(),
            big: None,
            note: None,
            video: v.clone(),
        });
        self.face.typing = false;
        // Le miniature lasciano le prese al video: lasciarle andare chiude i loro collegamenti.
        self.thumbs.clear();
        self.details = Some(Box::pin(details(v.id.clone(), self.language)));
        self.big = Some(Box::pin(big(v.id)));
        if matches!(self.face.focus, Some(Focus::Cell(_))) {
            self.face.focus = Some(Focus::Button(1));
        }
        self.dirty = true;
    }

    fn note(&mut self, text: &str) {
        if let Some(o) = self.face.open.as_mut() {
            o.note = Some(String::from(text));
        }
        self.dirty = true;
    }

    /// Chiude il video in corso e torna alla sua scheda.
    fn stop(&mut self) {
        if let Some(p) = self.play.take() {
            log!("player: chiuso, {}", p.report());
            log!("player: {}", p.load_report());
            log!("player: suono, {}", p.sound_report());
            self.fast = Some(p.video.close());
        }
        self.dirty = true;
    }

    fn close(&mut self) {
        self.face.open = None;
        self.details = None;
        self.big = None;
        if matches!(self.face.focus, Some(Focus::Button(_))) {
            self.face.focus = Some(Focus::Cell(0));
        }
        self.fill();
    }

    fn press(&mut self, i: usize) {
        let Some(o) = self.face.open.as_mut() else { return };
        let w = self.face.words;
        match i {
            0 => {
                if o.video.channel_id.is_empty() {
                    return;
                }
                o.followed = self.store.toggle_follow(&o.video.channel_id, &o.video.channel);
                let id = o.video.channel_id.clone();
                if o.followed {
                    self.feeds_wanted.push(id);
                } else {
                    self.feed_videos.retain(|(c, _)| *c != id);
                }
            }
            1 => {
                self.store.seen(&o.video);
                let it = self.face.lang == Lang::It;
                let pick = self.streams.iter().filter(|s| s.is_avc() && s.height <= MOST_LINES && s.init.is_some() && s.index.is_some()).max_by_key(|s| (s.height, s.bitrate));
                match pick {
                    Some(s) if self.preparing.is_none() && self.play.is_none() => {
                        self.picked = Some(s.clone());
                        // Il suono AAC-LC più ricco, con testa e indice per scaricarlo a pezzi.
                        let sound = self.streams.iter().filter(|a| a.is_aac_lc() && a.init.is_some() && a.index.is_some()).max_by_key(|a| a.bitrate).cloned();
                        self.preparing = Some(Box::pin(player::prepare(s.clone(), sound)));
                        o.note = Some(String::from(if it { "Si prepara il video…" } else { "Getting the video ready…" }));
                    }
                    Some(_) => {}
                    None if self.streams.is_empty() => o.note = Some(String::from(if it { "Un attimo: arrivano i dettagli del video." } else { "One moment: the video details are on their way." })),
                    None => o.note = Some(String::from(if it { "Questo video non ha un flusso H.264 che la scheda sappia leggere." } else { "This video has no H.264 stream the board can play." })),
                }
            }
            2 => {
                o.note = Some(String::from(if self.face.lang == Lang::It { "Si cerca la TV…" } else { "Looking for the TV…" }));
            }
            3 => o.later = self.store.toggle(List::Later, &o.video),
            4 => o.favorite = self.store.toggle(List::Favorites, &o.video),
            _ => return,
        }
        let _ = w;
        self.remember();
        self.dirty = true;
    }

    fn type_key(&mut self, e: KeyEvent) {
        let f = &mut self.face;
        match e {
            KeyEvent::Char(c) if f.query.chars().count() < 100 => f.query.push(c),
            KeyEvent::Char(_) => {}
            KeyEvent::Backspace => _ = f.query.pop(),
            KeyEvent::Enter => {
                self.start_search();
                return;
            }
        }
        let ready = !f.query.trim().is_empty();
        f.keyboard.set_ready(ready, &mut nothing());
        self.dirty = true;
    }

    fn start_search(&mut self) {
        let q = self.face.query.trim();
        if q.is_empty() {
            return;
        }
        self.face.typing = false;
        self.thumbs.clear();
        self.results.clear();
        self.next = None;
        self.face.scroll = 0;
        self.searching = Some(Box::pin(search(q.into(), None, self.language)));
        self.fill();
    }

    /// Ritorna `false` per uscire.
    fn gesture(&mut self, g: Gesture, t: u64) -> bool {
        match g {
            Gesture::Down { x, y } => {
                self.down = Some((x, y));
                self.dragged = false;
                self.scroll_from = self.face.scroll;
                self.face.focus = None;
                if self.face.typing && self.face.keyboard.rect().contains(x, y) {
                    let mut d = Bands::NONE;
                    if let Some(e) = self.face.keyboard.touch(g, t, &mut d) {
                        self.type_key(e);
                    }
                    self.dirty = true;
                }
            }
            Gesture::Move { x, y } => {
                if self.face.typing && self.down.is_some_and(|(dx, dy)| self.face.keyboard.rect().contains(dx, dy)) {
                    let mut d = Bands::NONE;
                    if let Some(e) = self.face.keyboard.touch(g, t, &mut d) {
                        self.type_key(e);
                    }
                    self.dirty = true;
                    return true;
                }
                if let Some((x0, y0)) = self.down
                    && self.face.open.is_none()
                    && x0 > face::CONTENT.x
                {
                    if (y - y0).abs() > 16 || self.dragged {
                        self.dragged = true;
                        let most = if self.face.page == Page::Channels {
                            (self.face.channels.len() as i32 * face::ROW - face::ROWS.h).max(0)
                        } else {
                            self.face.most_scroll()
                        };
                        let s = (self.scroll_from + y0 - y).clamp(0, most);
                        if s != self.face.scroll {
                            self.face.scroll = s;
                            self.dirty = true;
                        }
                    }
                    let _ = x;
                }
            }
            Gesture::Up => {
                let Some((x, y)) = self.down.take() else { return true };
                if self.face.typing && self.face.keyboard.rect().contains(x, y) {
                    let mut d = Bands::NONE;
                    if let Some(e) = self.face.keyboard.touch(g, t, &mut d) {
                        self.type_key(e);
                    }
                    self.dirty = true;
                    return true;
                }
                if self.dragged {
                    return true;
                }
                return self.tap(x, y);
            }
        }
        true
    }

    fn tap(&mut self, x: i32, y: i32) -> bool {
        if face::EXIT.contains(x, y) {
            return false;
        }
        for (i, p) in Page::ALL.iter().enumerate() {
            if face::rail_item(i).contains(x, y) {
                if self.face.open.is_some() && self.face.page == *p {
                    self.close();
                } else {
                    self.go(*p);
                }
                return true;
            }
        }
        if self.face.open.is_some() {
            for i in 0..face::BUTTONS {
                if face::button(i).contains(x, y) {
                    self.press(i);
                }
            }
            if face::BIG.contains(x, y) {
                self.press(1);
            }
            return true;
        }
        match self.face.page {
            Page::Search if face::FIELD.contains(x, y) => {
                self.face.typing = true;
                let ready = !self.face.query.trim().is_empty();
                self.face.keyboard.set_ready(ready, &mut nothing());
                self.fill();
                return true;
            }
            Page::Search if face::GO.contains(x, y) => {
                if self.face.query.trim().is_empty() {
                    self.face.typing = true;
                    self.fill();
                } else {
                    self.start_search();
                }
                return true;
            }
            Page::Feed => {
                if let Some(i) = self.face.chips().iter().position(|r| r.contains(x, y)) {
                    self.face.group = i;
                    self.face.scroll = 0;
                    self.fill();
                    return true;
                }
            }
            Page::Channels => {
                let i = ((y - face::ROWS.y + self.face.scroll) / face::ROW) as usize;
                let row = face::ROWS.y + i as i32 * face::ROW - self.face.scroll;
                if y >= face::ROWS.y && i < self.store.channels.len() {
                    if face::group_chip(row).contains(x, y) {
                        self.store.next_group(i, &self.face.words.groups);
                        self.remember();
                        self.fill();
                    } else if face::unfollow(row).contains(x, y) {
                        let id = self.store.channels.remove(i).id;
                        self.feed_videos.retain(|(c, _)| *c != id);
                        self.remember();
                        self.fill();
                    }
                }
                return true;
            }
            _ => {}
        }
        if self.face.typing {
            // Un tocco fuori dalla tastiera la chiude.
            self.face.typing = false;
            self.fill();
            return true;
        }
        if let Some(i) = self.face.cell_at(x, y) {
            let v = self.face.grid[i].clone();
            self.open(v);
        }
        true
    }

    /// Un passo del controller. `false`: uscire.
    fn step(&mut self, s: Step) -> bool {
        use rusty_hal::button as b;
        let f = &self.face;
        let focus = f.focus.unwrap_or(Focus::Rail(f.page as usize));
        let cells = f.grid.len();
        let mut next = focus;
        match (s, focus) {
            (Step::Press(b::B), _) => {
                if self.face.typing {
                    self.face.typing = false;
                    self.fill();
                } else if self.face.open.is_some() {
                    self.close();
                } else if matches!(focus, Focus::Rail(_)) {
                    return false;
                } else {
                    next = Focus::Rail(self.face.page as usize);
                }
            }
            (Step::Press(b::A), Focus::Rail(i)) => {
                if i == PAGES {
                    return false;
                }
                self.go(Page::ALL[i]);
                next = if self.face.page == Page::Channels { Focus::Row(0) } else { Focus::Cell(0) };
            }
            (Step::Press(b::A), Focus::Cell(i)) => {
                if let Some(v) = self.face.grid.get(i).cloned() {
                    self.open(v);
                    next = Focus::Button(1);
                }
            }
            (Step::Press(b::A), Focus::Button(i)) => self.press(i),
            (Step::Press(b::A), Focus::Row(i)) | (Step::Press(b::X), Focus::Row(i)) => {
                if i < self.store.channels.len() {
                    self.store.next_group(i, &self.face.words.groups);
                    self.remember();
                    self.fill();
                }
            }
            (Step::Press(b::Y), _) if self.face.page == Page::Search && self.face.open.is_none() => {
                self.face.typing = true;
                self.fill();
            }
            (Step::Press(b::LB), _) | (Step::Press(b::RB), _) if self.face.page == Page::Feed && self.face.open.is_none() => {
                let n = self.face.groups.len().max(1);
                let d = if s == Step::Press(b::RB) { 1 } else { n - 1 };
                self.face.group = (self.face.group + d) % n;
                self.face.scroll = 0;
                self.fill();
            }
            (Step::Left(d), Focus::Rail(i)) => next = Focus::Rail((i as i32 + d as i32).clamp(0, PAGES as i32) as usize),
            (Step::Across(1), Focus::Rail(_)) => {
                next = if self.face.open.is_some() {
                    Focus::Button(1)
                } else if self.face.page == Page::Channels {
                    Focus::Row(0)
                } else {
                    Focus::Cell(0)
                }
            }
            (Step::Across(d), Focus::Cell(i)) => {
                if d < 0 && i % COLUMNS == 0 {
                    next = Focus::Rail(self.face.page as usize);
                } else {
                    next = Focus::Cell((i as i32 + d as i32).clamp(0, cells.saturating_sub(1) as i32) as usize);
                }
            }
            (Step::Left(d), Focus::Cell(i)) => {
                let j = i as i32 + d as i32 * COLUMNS as i32;
                if j >= 0 && (j as usize) < cells {
                    next = Focus::Cell(j as usize);
                }
            }
            (Step::Right(d), _) if self.face.open.is_none() => {
                let most = self.face.most_scroll();
                self.face.scroll = (self.face.scroll + d as i32 * CELL_H / 2).clamp(0, most);
                self.dirty = true;
            }
            (Step::Left(d), Focus::Button(i)) => next = Focus::Button((i as i32 + d as i32).clamp(0, face::BUTTONS as i32 - 1) as usize),
            (Step::Across(-1), Focus::Button(_)) | (Step::Across(-1), Focus::Row(_)) => next = Focus::Rail(self.face.page as usize),
            (Step::Left(d), Focus::Row(i)) => next = Focus::Row((i as i32 + d as i32).clamp(0, self.store.channels.len().saturating_sub(1) as i32) as usize),
            _ => {}
        }
        if let Focus::Cell(i) = next {
            self.face.show_cell(i);
        }
        if let Focus::Row(i) = next {
            let top = i as i32 * face::ROW;
            let f = &mut self.face;
            if top < f.scroll {
                f.scroll = top;
            } else if top + face::ROW > f.scroll + face::ROWS.h {
                f.scroll = top + face::ROW - face::ROWS.h;
            }
        }
        self.face.focus = Some(next);
        self.dirty = true;
        true
    }

    /// Le prese di rete in uso.
    fn sockets(&self) -> usize {
        self.thumbs.len() + self.feeds.len() + self.searching.is_some() as usize + self.details.is_some() as usize + self.big.is_some() as usize
    }

    /// Le miniature che servono: quelle in vista, e la riga dopo. Col video aperto la rete è sua.
    fn want_thumbs(&mut self, t: u64) {
        if self.face.open.is_some() {
            return;
        }
        self.missed.retain(|m| m.1 > t);
        let f = &self.face;
        let first = (f.scroll / CELL_H).max(0) as usize * COLUMNS;
        let last = (((f.scroll + face::H) / CELL_H + 2) as usize * COLUMNS).min(f.grid.len());
        for i in first..last {
            if self.thumbs.len() >= THUMBS_AT_ONCE || self.sockets() >= SOCKETS {
                return;
            }
            let id = &f.grid[i].id;
            if f.thumb(id).is_none() && !self.thumbs.iter().any(|t| &t.0 == id) && !self.missed.iter().any(|m| &m.0 == id) {
                self.thumbs.push((id.clone(), Box::pin(thumbnail(rusty_tube::thumbnail(id), SMALL_THUMB))));
            }
        }
    }

    fn keep_thumb(&mut self, id: String, pic: Picture) {
        let f = &mut self.face;
        if f.thumbs.len() >= THUMBS_KEPT {
            // Via la prima che non è più nella griglia, o la più vecchia.
            let at = f.thumbs.iter().position(|(t, _)| !f.grid.iter().any(|v| &v.id == t)).unwrap_or(0);
            f.thumbs.remove(at);
        }
        f.thumbs.push((id, pic));
    }

    /// Porta avanti i lavori; torna entro quando ripassare.
    fn work(&mut self, t: u64) -> u64 {
        let mut next = t + 500_000;
        if let Some(r) = poll(&mut self.preparing) {
            let it = self.face.lang == Lang::It;
            match (r, self.picked.take(), self.fast.take()) {
                (Ok(ready), Some(s), Some((here, there))) => {
                    // Le miniature (fino a 2,6 MB) lasciano la memoria ai quadri: tornano dopo, riscaricate.
                    self.face.thumbs = Vec::new();
                    self.thumbs.clear();
                    match rusty_play::Video::new(&ready.track, ready.rooms(), here, there) {
                    Ok(v) => {
                        self.play = Some(player::Play::new(s, ready, v));
                    }
                    Err(back) => {
                        self.fast = Some(back);
                        self.note(if it { "Il flusso non è H.264." } else { "The stream is not H.264." });
                    }
                    }
                }
                (r, _, fast) => {
                    self.fast = fast;
                    log!("youtube: preparazione del video non riuscita: {:?}", r.err());
                    self.note(if it { "Il video non si è aperto: riprova." } else { "The video did not open: try again." });
                }
            }
        }
        if let Some(c) = rusty_sdk::clock() {
            self.face.now = c / 1_000_000;
        }
        if let Some(r) = poll(&mut self.loading) {
            if let Ok(text) = r {
                self.store = Store::parse(&text);
            }
            self.refresh_feed();
            self.fill();
        }
        if let Some(_r) = poll(&mut self.saving)
            && core::mem::take(&mut self.save_again)
        {
            self.remember();
        }
        // I feed dei canali.
        while self.feeds.len() < FEEDS_AT_ONCE
            && self.sockets() < SOCKETS
            && self.loading.is_none()
            && let Some(id) = self.feeds_wanted.pop()
        {
            let task: Task<Result<Vec<Video>, Error>> = Box::pin(channel(id.clone()));
            self.feeds.push((id, task));
        }
        let mut arrived = false;
        let mut i = 0;
        while i < self.feeds.len() {
            let mut slot = Some(core::mem::replace(&mut self.feeds[i].1, Box::pin(core::future::pending())));
            match poll(&mut slot) {
                Some(r) => {
                    let (id, _) = self.feeds.remove(i);
                    match r {
                        Ok(videos) => {
                            self.feed_videos.retain(|(c, _)| *c != id);
                            self.feed_videos.push((id, videos));
                        }
                        Err(_) => self.feed_failed = true,
                    }
                    arrived = true;
                }
                None => {
                    self.feeds[i].1 = slot.unwrap();
                    i += 1;
                }
            }
        }
        if arrived && self.face.page == Page::Feed && self.face.open.is_none() {
            self.fill();
        }
        if let Some(r) = poll(&mut self.searching) {
            match r {
                Ok(p) => {
                    // Una pagina senza video nuovi chiude la ricerca: altrimenti si chiederebbero pagine all'infinito.
                    let before = self.results.len();
                    for v in p.videos {
                        if !self.results.iter().any(|r| r.id == v.id) {
                            self.results.push(v);
                        }
                    }
                    self.next = if self.results.len() > before { p.next } else { None };
                }
                Err(_) => {
                    if self.face.page == Page::Search {
                        self.face.status = Some(self.face.words.no_net.into());
                    }
                }
            }
            if self.face.page == Page::Search && self.face.open.is_none() {
                self.fill();
                if self.results.is_empty() && self.face.status.is_none() {
                    self.face.status = Some(self.face.words.nothing_found.into());
                }
            }
        }
        // Alla fine dei risultati se ne chiedono altri.
        if self.face.page == Page::Search
            && self.face.open.is_none()
            && self.searching.is_none()
            && self.next.is_some()
            && !self.results.is_empty()
            && self.face.scroll + 2 * CELL_H >= self.face.most_scroll()
        {
            let q = self.face.query.trim().into();
            self.searching = Some(Box::pin(search(q, self.next.take(), self.language)));
        }
        // Le miniature.
        self.want_thumbs(t);
        let mut i = 0;
        while i < self.thumbs.len() {
            let mut slot = Some(core::mem::replace(&mut self.thumbs[i].1, Box::pin(core::future::pending())));
            match poll(&mut slot) {
                Some(r) => {
                    let (id, _) = self.thumbs.remove(i);
                    match r {
                        Ok(pic) => {
                            self.keep_thumb(id, pic);
                            self.dirty = true;
                        }
                        // Resta grigia, e si riprova fra un po'.
                        Err(e) => {
                            log!("youtube: miniatura non arrivata, {e:?}");
                            self.missed.push((id, t + RETRY));
                        }
                    }
                }
                None => {
                    self.thumbs[i].1 = slot.unwrap();
                    i += 1;
                }
            }
        }
        if let Some(r) = poll(&mut self.details)
            && let (Ok(d), Some(o)) = (r, self.face.open.as_mut())
        {
            o.description = d.description;
            if o.video.views.is_none() {
                o.video.views = d.video.views;
            }
            if o.video.length.is_none() {
                o.video.length = d.video.length;
            }
            if o.video.channel_id.is_empty() {
                o.video.channel_id = d.video.channel_id;
                o.followed = self.store.follows(&o.video.channel_id);
            }
            if o.video.channel.is_empty() {
                o.video.channel = d.video.channel;
            }
            if let Err(why) = d.playable {
                o.note = Some(why);
            }
            self.streams = d.streams;
            self.dirty = true;
        }
        if let Some(r) = poll(&mut self.big)
            && let (Ok(p), Some(o)) = (r, self.face.open.as_mut())
        {
            o.big = Some(p);
            self.dirty = true;
        }
        if self.face.typing
            && let Some(e) = self.face.keyboard.tick(t)
        {
            self.type_key(e);
        }
        let busy = !self.feeds.is_empty() || !self.thumbs.is_empty() || self.searching.is_some() || self.details.is_some() || self.big.is_some() || self.loading.is_some() || self.saving.is_some();
        if busy {
            next = t + 10_000;
        }
        if self.face.typing && let Some(r) = self.face.keyboard.repeats_at() {
            next = next.min(r);
        }
        next
    }
}

struct View<'a>(&'a Face);

impl rusty_sdk::Picture for View<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        self.0.paint(&mut Painter::new(rows, width, y as i32, &DARK));
    }
}

pub fn main(mut app: App) {
    let fast = core::mem::take(&mut app.fast);
    let mut tube = Tube::new(app.language, fast);
    let (mut pointer, mut buffers) = (Pointer::new(), Buffers::<{ rusty_sdk::abi::FRAMES }>::new());
    let (touch, pad) = input();
    pointer.ignore(&touch);
    tube.steer.ignore(&pad);
    loop {
        let t = now();
        let (touch, pad) = input();
        if tube.play.is_some() {
            // Mentre si guarda: un tocco o un tasto chiude il video.
            let touched = pointer.update(&touch, false).into_iter().flatten().count() > 0;
            let mut steps = 0;
            tube.steer.update(&pad, t, |_| steps += 1);
            let p = tube.play.as_mut().unwrap();
            let due = if touched || steps > 0 { None } else { p.work() };
            let Some(due) = due else {
                tube.stop();
                continue;
            };
            if p.black > 0 {
                p.black -= 1;
                app.screen.draw(&Black, 0..app.screen.bands());
                app.screen.show();
            } else if !p.video.show(p.clock(), app.screen.size()) {
                wait_until(due.min(now() + 20_000).min(p.video.wake().unwrap_or(u64::MAX)));
            }
            continue;
        }
        for g in pointer.update(&touch, false).into_iter().flatten() {
            if !tube.gesture(g, t) {
                return;
            }
        }
        let mut steps = Vec::new();
        tube.steer.update(&pad, t, |s| steps.push(s));
        for s in steps {
            if !tube.step(s) {
                return;
            }
        }
        let next = tube.work(t);
        let mut changed = Bands::NONE;
        if core::mem::take(&mut tube.dirty) {
            changed.mark(Rect::new(0, 0, face::W, face::H));
        }
        let bands = buffers.plan(changed, app.screen.back_index());
        if !bands.is_empty() {
            app.screen.draw(&View(&tube.face), bands.iter());
            app.screen.show();
        } else {
            wait_until(if tube.steer.holding() { t + 16_000 } else { next });
        }
    }
}

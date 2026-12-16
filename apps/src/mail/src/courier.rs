//! Il fattorino: parla coi server mentre la schermata continua a sentire le dita.
//!
//! Le commissioni si mettono in fila con [`Courier::ask`] e le notizie tornano una alla volta da [`Courier::turn`]. Un solo
//! collegamento resta aperto; se cade mentre non si faceva niente lo si riapre senza dirlo a nessuno.

use alloc::{
    boxed::Box,
    collections::VecDeque,
    format,
    rc::Rc,
    string::{String, ToString},
    vec::Vec,
};
use core::{
    cell::{Cell, RefCell},
    future::poll_fn,
    pin::pin,
    task::Poll,
};
use rusty_mail::{
    Error, Wire,
    account::{Account, Kind, Secret, Server},
    html::Page,
    imap::{BIGGEST, Folder, Key, Mark, Post, Use},
    letter::{Draft, Head, Person, Piece},
    oauth, smtp,
};
use rusty_sdk::{
    clock,
    files::{self, Buffer, Task},
    net, now, random,
};
use rusty_tls::{Stream, Trust};

/// Una commissione.
#[derive(Clone, Debug)]
pub enum Ask {
    /// Entrare e vedere le cartelle.
    Folders,
    /// Aprire una cartella e prenderne le ultime lettere.
    Open(String),
    /// Le lettere prima di quelle che si hanno già: quante sono sotto.
    More { below: u32 },
    /// C'è posta nuova? Quante erano.
    Check { had: u32 },
    Read { uid: u32, piece: Piece },
    Mark { uid: u32, mark: Mark, on: bool },
    Carry { uid: u32, to: String },
    /// Un allegato sulla microSD.
    Save { uid: u32, piece: Piece },
    /// Spedire. `sent`: dove metterne una copia, se il server non lo fa da sé.
    Send { draft: Box<Draft>, answers: Option<u32>, sent: Option<String> },
    /// Mettere una lettera in una cartella del server.
    File { path: String, letter: Vec<u8> },
    /// Il permesso di Microsoft: prima l'invito, poi si aspetta che l'utente dica di sì.
    Invite { client: String },
}

/// Che cosa è successo.
#[derive(Debug)]
pub enum News {
    Folders(Vec<Folder>),
    /// Le lettere di una cartella appena aperta, e quante ne restano sotto.
    Opened { path: String, heads: Vec<Head>, below: u32 },
    More { heads: Vec<Head>, below: u32 },
    Checked { heads: Vec<Head>, total: u32 },
    Page { uid: u32, page: Page },
    /// In centesimi.
    Progress(u32),
    /// Dove si trova adesso.
    Saved(String),
    Sent,
    Done,
    Invite(oauth::Invite),
    /// Il permesso nuovo: va conservato subito, quello di prima potrebbe non valere più.
    Permit(String),
    Wrong(Box<Ask>, Trouble),
}

/// Perché una commissione non è riuscita.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Trouble {
    /// Il Wi-Fi non c'è.
    Offline,
    /// Il server non esiste, o non risponde.
    Server,
    /// Il collegamento non è sicuro: il server non dimostra di essere lui.
    Unsafe,
    /// La scheda non sa ancora che ore sono, e senza non può controllare i certificati.
    NoClock,
    Mail(Error),
    /// Il collegamento si è interrotto: dove, e perché.
    Cut(Cut),
    Card(files::Error),
    /// Un allegato troppo grande.
    Big,
    /// Il permesso non è arrivato in tempo.
    Late,
}

impl From<Error> for Trouble {
    fn from(e: Error) -> Self {
        Self::Mail(e)
    }
}

impl From<files::Error> for Trouble {
    fn from(e: files::Error) -> Self {
        Self::Card(e)
    }
}

/// Gli stessi errori dicono altro quando vengono dalla rete.
fn wire(e: net::Error) -> Trouble {
    match e {
        net::Error::NotFound | net::Error::Refused => Trouble::Server,
        net::Error::Gone => Trouble::Offline,
        _ => Trouble::Mail(Error::Lost),
    }
}

impl From<rusty_tls::Error> for Trouble {
    fn from(e: rusty_tls::Error) -> Self {
        match e {
            rusty_tls::Error::Net(e) => wire(e),
            rusty_tls::Error::NoClock => Self::NoClock,
            rusty_tls::Error::Tls(_) | rusty_tls::Error::Name => Self::Unsafe,
        }
    }
}

/// Dopo quanto un server che tace non risponderà più.
const PATIENCE_US: u64 = 30_000_000;

/// Aspetta un lavoro, ma non per sempre.
async fn within<T>(us: u64, work: impl Future<Output = T>) -> Option<T> {
    let (end, mut work) = (now() + us, pin!(work));
    poll_fn(|cx| match work.as_mut().poll(cx) {
        Poll::Ready(it) => Poll::Ready(Some(it)),
        Poll::Pending if now() >= end => Poll::Ready(None),
        Poll::Pending => Poll::Pending,
    })
    .await
}

/// Aspetta un poco. Chi porta avanti il fattorino lo richiama almeno una volta al secondo.
async fn rest(us: u64) {
    let _ = within(us, core::future::pending::<()>()).await;
}

/// Come si è interrotto un collegamento. Niente che venga dalle lettere o dall'account: si può scrivere nel registro.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cut {
    /// L'ultimo comando spedito.
    pub at: &'static str,
    pub why: Why,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// Il server tace.
    Silent,
    /// Ha chiuso lui.
    Closed,
    /// La rete è caduta.
    Dropped,
    /// I byte arrivati non si decifrano.
    Garbled,
}

type Note = Rc<Cell<Cut>>;

impl From<&rusty_tls::Error> for Why {
    fn from(e: &rusty_tls::Error) -> Self {
        match e {
            rusty_tls::Error::Net(net::Error::Over) => Why::Closed,
            rusty_tls::Error::Net(_) => Why::Dropped,
            _ => Why::Garbled,
        }
    }
}

/// Un collegamento, in chiaro solo finché il server non sa cifrare.
enum Line {
    Plain(net::Stream),
    Safe(Box<Stream>),
}

struct Cable {
    line: Line,
    note: Note,
}

impl Cable {
    /// Il comando, se è uno di quelli che si conoscono: tutto il resto, password compresa, non si guarda.
    fn mark(&self, from: &[u8]) {
        const KNOWN: [&str; 13] = ["CAPABILITY", "LOGIN", "AUTHENTICATE", "LIST", "SELECT", "FETCH", "UID", "APPEND", "EHLO", "AUTH", "MAIL", "DATA", "POST"];
        if let Some(at) = from.split(|b| *b == b' ').take(2).find_map(|word| KNOWN.into_iter().find(|k| word.trim_ascii_end() == k.as_bytes())) {
            self.note.set(Cut { at, ..self.note.get() });
        }
    }

    fn done<T>(&self, got: Option<Result<T, rusty_tls::Error>>, from: u64) -> Result<T, Error> {
        let why = match got {
            Some(Ok(it)) => return Ok(it),
            Some(Err(e)) => {
                rusty_sdk::log!("posta: {e}");
                Why::from(&e)
            }
            None => Why::Silent,
        };
        let cut = Cut { why, ..self.note.get() };
        rusty_sdk::log!("posta: interrotto a {}, {why:?}, dopo {} ms", cut.at, (now() - from) / 1000);
        self.note.set(cut);
        Err(Error::Lost)
    }
}

impl Wire for Cable {
    async fn read(&mut self, to: &mut [u8]) -> Result<usize, Error> {
        let t = now();
        let got = match &mut self.line {
            Line::Plain(s) => within(PATIENCE_US, s.read(to)).await.map(|r| r.map_err(Into::into)),
            Line::Safe(s) => within(PATIENCE_US, s.read(to)).await,
        };
        self.done(got, t)
    }

    async fn write(&mut self, from: &[u8]) -> Result<(), Error> {
        self.mark(from);
        let t = now();
        let got = match &mut self.line {
            Line::Plain(s) => within(PATIENCE_US, s.write_all(from)).await.map(|r| r.map_err(Into::into)),
            Line::Safe(s) => within(PATIENCE_US, s.write_all(from)).await,
        };
        self.done(got, t)
    }
}

async fn safe(trust: &Trust, note: &Note, host: &str, port: u16) -> Result<Cable, Trouble> {
    note.set(Cut { at: "TLS", why: Why::Closed });
    let t = now();
    let s = within(PATIENCE_US, Stream::connect(trust, host, port)).await.ok_or(Trouble::Server).and_then(|r| {
        r.map_err(|e| {
            rusty_sdk::log!("posta: {e}");
            Trouble::from(e)
        })
    });
    rusty_sdk::log!("posta: collegamento {}, {} ms", if s.is_ok() { "pronto" } else { "non riuscito" }, (now() - t) / 1000);
    Ok(Cable { line: Line::Safe(Box::new(s?)), note: note.clone() })
}

#[derive(Default)]
struct Desk {
    asks: RefCell<VecDeque<Ask>>,
    news: RefCell<VecDeque<News>>,
    busy: Cell<bool>,
}

pub struct Courier {
    desk: Rc<Desk>,
    task: Option<Task<()>>,
}

impl Courier {
    /// `trust`: di chi ci si fida, per dire che un server è lui.
    pub fn new(account: Account, trust: Rc<Trust>) -> Self {
        let desk = Rc::<Desk>::default();
        let round = Round { account, trust, desk: desk.clone(), post: None, open: String::new(), access: None, note: Rc::new(Cell::new(Cut { at: "TLS", why: Why::Closed })) };
        Self { desk, task: Some(Box::pin(round.run())) }
    }

    pub fn ask(&self, ask: Ask) {
        self.desk.asks.borrow_mut().push_back(ask);
    }

    /// Sta facendo qualcosa, o ha qualcosa da fare.
    pub fn busy(&self) -> bool {
        self.desk.busy.get() || !self.desk.asks.borrow().is_empty()
    }

    /// Porta avanti il lavoro, e dà una notizia se c'è.
    pub fn turn(&mut self) -> Option<News> {
        let _ = files::poll(&mut self.task);
        self.desk.news.borrow_mut().pop_front()
    }

    /// Quando richiamarlo, se non succede altro: le attese hanno una fine, e qualcuno deve guardarla.
    pub fn next(&self, t: u64) -> u64 {
        if self.busy() { t + 500_000 } else { u64::MAX }
    }
}

struct Round {
    account: Account,
    trust: Rc<Trust>,
    desk: Rc<Desk>,
    post: Option<Post<Cable>>,
    /// La cartella aperta sul server.
    open: String,
    /// Il permesso fresco, e fin quando vale.
    access: Option<(String, u64)>,
    note: Note,
}

/// Lettere prese per volta: due schermate.
const FEW: u32 = 24;

impl Round {
    fn tell(&self, news: News) {
        self.desk.news.borrow_mut().push_back(news);
    }

    async fn run(mut self) {
        loop {
            let ask = poll_fn(|_| match self.desk.asks.borrow_mut().pop_front() {
                Some(a) => Poll::Ready(a),
                None => Poll::Pending,
            })
            .await;
            self.desk.busy.set(true);
            let old = self.post.is_some();
            let mut end = self.serve(&ask).await;
            if old && end == Err(Trouble::Mail(Error::Lost)) && !matches!(ask, Ask::Send { .. }) {
                // Era caduto mentre nessuno lo usava. Una lettera però non si spedisce mai due volte.
                self.post = None;
                end = self.serve(&ask).await;
            }
            if let Err(trouble) = end {
                if matches!(trouble, Trouble::Mail(Error::Lost | Error::Strange) | Trouble::Offline) {
                    self.post = None;
                }
                let trouble = if trouble == Trouble::Mail(Error::Lost) { Trouble::Cut(self.note.get()) } else { trouble };
                self.tell(News::Wrong(Box::new(ask), trouble));
            }
            self.desk.busy.set(false);
        }
    }

    /// Il permesso di Microsoft, rinnovato se serve. `None`: si entra con la password.
    async fn access(&mut self) -> Result<Option<String>, Trouble> {
        let Secret::Permit { client, refresh } = &self.account.secret else { return Ok(None) };
        if let Some((access, until)) = &self.access
            && now() < *until
        {
            return Ok(Some(access.clone()));
        }
        let mut cable = safe(&self.trust, &self.note, oauth::HOST, oauth::PORT).await?;
        let permit = oauth::renew(&mut cable, client, refresh).await?;
        let (client, access) = (client.clone(), permit.access.clone());
        if permit.refresh != *refresh {
            self.tell(News::Permit(permit.refresh.clone()));
        }
        self.account.secret = Secret::Permit { client, refresh: permit.refresh };
        // Due minuti di margine: un permesso non deve scadere a metà di un lavoro.
        self.access = Some((access.clone(), now() + u64::from(permit.lasts.saturating_sub(120)) * 1_000_000));
        Ok(Some(access))
    }

    /// La cassetta, aperta se non lo era, sulla cartella di prima.
    async fn post(&mut self) -> Result<&mut Post<Cable>, Trouble> {
        if self.post.is_none() {
            let access = self.access().await?;
            let Server { host, port, .. } = self.account.imap.clone();
            let cable = safe(&self.trust, &self.note, &host, port).await?;
            let key = match (&access, &self.account.secret) {
                (Some(a), _) => Key::Token(a),
                (None, Secret::Password(p)) => Key::Password(p),
                (None, Secret::Permit { .. }) => return Err(Error::Strange.into()),
            };
            let mut post = Post::enter(cable, &self.account.address, key).await?;
            if !self.open.is_empty() {
                post.open(&self.open).await?;
            }
            self.post = Some(post);
        }
        self.post.as_mut().ok_or(Trouble::Mail(Error::Lost))
    }

    async fn serve(&mut self, ask: &Ask) -> Result<(), Trouble> {
        match ask {
            Ask::Folders => {
                let folders = self.post().await?.folders().await?;
                self.tell(News::Folders(folders));
            }
            Ask::Open(path) => {
                self.open.clear();
                let post = self.post().await?;
                let total = post.open(path).await?;
                let below = total.saturating_sub(FEW);
                let heads = post.heads(below + 1, total).await?;
                self.open = path.clone();
                self.tell(News::Opened { path: path.clone(), heads, below });
            }
            Ask::More { below } => {
                let first = below.saturating_sub(FEW);
                let heads = self.post().await?.heads(first + 1, *below).await?;
                self.tell(News::More { heads, below: first });
            }
            Ask::Check { had } => {
                let path = self.open.clone();
                let post = self.post().await?;
                let total = post.open(&path).await?;
                // Se ce ne sono di meno, o troppe di più, la schermata rilegge tutto.
                let heads = if total > *had && total - had <= FEW { post.heads(had + 1, total).await? } else { Vec::new() };
                self.tell(News::Checked { heads, total });
            }
            Ask::Read { uid, piece } => {
                // Una lettera più lunga di così è una pubblicità: se ne legge l'inizio.
                let raw = self.post().await?.part(*uid, piece, (0, 1 << 20)).await?;
                files::breathe().await;
                self.tell(News::Page { uid: *uid, page: piece.page(&raw) });
            }
            Ask::Mark { uid, mark, on } => {
                self.post().await?.mark(*uid, *mark, *on).await?;
                self.tell(News::Done);
            }
            Ask::Carry { uid, to } => {
                self.post().await?.carry(*uid, to).await?;
                self.tell(News::Done);
            }
            Ask::Save { uid, piece } => {
                if piece.bytes() > BIGGEST {
                    return Err(Trouble::Big);
                }
                let path = self.save(*uid, piece).await?;
                self.tell(News::Saved(path));
            }
            Ask::Send { draft, answers, sent } => self.send(draft, *answers, sent.as_deref()).await?,
            Ask::File { path, letter } => {
                self.post().await?.file(path, letter.clone()).await?;
                self.tell(News::Done);
            }
            Ask::Invite { client } => self.invite(client).await?,
        }
        Ok(())
    }

    /// Porta un allegato sulla scheda, un pezzo per volta: in memoria non c'è mai intero.
    async fn save(&mut self, uid: u32, piece: &Piece) -> Result<String, Trouble> {
        let folder = "1/Posta";
        match files::make_folder(folder).await {
            Ok(()) | Err(files::Error::Exists) => {}
            Err(e) => return Err(e.into()),
        }
        let mut draft = files::create(folder, 0).await?;
        let mut opener = piece.opener();
        let (mut at, mut room, mut filled) = (0, Buffer::new(128 * 1024), 0);
        self.tell(News::Progress(0));
        loop {
            let raw = self.post().await?.part(uid, piece, (at, SLICE)).await?;
            at += raw.len() as u32;
            let last = (raw.len() as u32) < SLICE;
            let bytes = opener.open(&raw, last);
            let mut rest = &bytes[..];
            while !rest.is_empty() {
                let n = rest.len().min(room.len() - filled);
                room[filled..filled + n].copy_from_slice(&rest[..n]);
                (filled, rest) = (filled + n, &rest[n..]);
                if filled == room.len() {
                    room = draft.write(room, filled).await?;
                    filled = 0;
                }
            }
            if last {
                break;
            }
            self.tell(News::Progress((u64::from(at) * 100 / u64::from(piece.size.max(1))).min(99) as u32));
        }
        draft.write(room, filled).await?;
        let name = piece.name.as_deref().unwrap_or("allegato");
        let (stem, kind) = name.rsplit_once('.').map_or((name, String::new()), |(s, k)| (s, format!(".{k}")));
        for n in 1..1000 {
            let path = if n == 1 { format!("{folder}/{name}") } else { format!("{folder}/{stem} ({n}){kind}") };
            match draft.save(&path, None).await {
                Err(files::Error::Exists) => {}
                r => return r.map(|()| path).map_err(Trouble::Card),
            }
        }
        Err(Trouble::Card(files::Error::Exists))
    }

    async fn send(&mut self, draft: &Draft, answers: Option<u32>, sent: Option<&str>) -> Result<(), Trouble> {
        let access = self.access().await?;
        let key = match (&access, &self.account.secret) {
            (Some(a), _) => Key::Token(a),
            (None, Secret::Password(p)) => Key::Password(p),
            (None, Secret::Permit { .. }) => return Err(Error::Strange.into()),
        };
        let mut stamp = [0; 16];
        random(&mut stamp);
        let letter = draft.write(clock().ok_or(Trouble::NoClock)? / 1_000_000, u128::from_le_bytes(stamp))?;
        let Server { host, port, later } = self.account.smtp.clone();
        let mut cable = if later {
            let mut plain = Cable { line: Line::Plain(net::connect(&host, port).map_err(wire)?), note: self.note.clone() };
            smtp::before_tls(&mut plain).await.map_err(|e| if e == Error::Lost { Trouble::Server } else { e.into() })?;
            let Line::Plain(s) = plain.line else { return Err(Error::Strange.into()) };
            let s = within(PATIENCE_US, Stream::over(&self.trust, &host, s)).await.ok_or(Trouble::Server)??;
            Cable { line: Line::Safe(Box::new(s)), note: self.note.clone() }
        } else {
            safe(&self.trust, &self.note, &host, port).await?
        };
        let to: Vec<&Person> = draft.to.iter().chain(&draft.cc).collect();
        smtp::send(&mut cable, later, &self.account.address, key, &draft.from, &to, letter.clone()).await?;
        self.tell(News::Sent);
        // È partita. Ciò che segue sono altre commissioni: se non riescono, non è un motivo per spedirla di nuovo.
        let mut asks = self.desk.asks.borrow_mut();
        if let Some(path) = sent {
            asks.push_front(Ask::File { path: path.into(), letter });
        }
        if let Some(uid) = answers {
            asks.push_front(Ask::Mark { uid, mark: Mark::Answered, on: true });
        }
        Ok(())
    }

    async fn invite(&mut self, client: &str) -> Result<(), Trouble> {
        let invite = oauth::invite(&mut safe(&self.trust, &self.note, oauth::HOST, oauth::PORT).await?, client).await?;
        let end = now() + u64::from(invite.lasts) * 1_000_000;
        self.tell(News::Invite(invite.clone()));
        while now() < end {
            rest(u64::from(invite.every.clamp(5, 60)) * 1_000_000).await;
            // Una domanda persa non è la fine: si rifà.
            let Ok(mut cable) = safe(&self.trust, &self.note, oauth::HOST, oauth::PORT).await else { continue };
            match oauth::ask(&mut cable, client, &invite).await {
                Ok(Some(permit)) => {
                    self.access = Some((permit.access, now() + u64::from(permit.lasts.saturating_sub(120)) * 1_000_000));
                    self.account.secret = Secret::Permit { client: client.to_string(), refresh: permit.refresh.clone() };
                    self.tell(News::Permit(permit.refresh));
                    return Ok(());
                }
                Ok(None) | Err(Error::Lost) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Err(Trouble::Late)
    }
}

/// Byte di un allegato chiesti per volta: multiplo di una riga di base64 e del suo a capo.
const SLICE: u32 = 78 * 4096;

/// Dove mettere una copia di ciò che si spedisce. Google e Microsoft la tengono da soli.
pub fn sent_folder(a: &Account, folders: &[Folder]) -> Option<String> {
    folders.iter().find(|f| a.kind == Kind::Other && f.role == Use::Sent).map(|f| f.path.clone())
}

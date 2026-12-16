//! La cassetta della posta sul server.

use crate::{
    BITE, Error, Wire,
    letter::{Head, Piece, file_name},
};
use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::{fmt::Display, num::NonZeroU32};
use io_imap::{
    codec::{
        fragmentizer::Fragmentizer,
        imap_types::{
            body::{BodyStructure, SpecificFields},
            core::{AString, IString, Tag, Vec1},
            fetch::{MacroOrMessageDataItemNames, MessageDataItem, MessageDataItemName, Part, Section},
            flag::{Flag, FlagFetch, FlagNameAttribute, StoreType},
            mailbox::{ListMailbox, Mailbox},
            response::Capability,
            sequence::SequenceSet,
        },
    },
    coroutine::{ImapCoroutine, ImapCoroutineState, ImapYield},
    rfc3501::{
        append::{ImapMessageAppend, ImapMessageAppendOptions},
        capability::ImapCapabilityGet,
        copy::{ImapMessageCopy, ImapMessageCopyOptions},
        fetch::{ImapMessageFetch, ImapMessageFetchOptions},
        greeting::{ImapGreetingGet, ImapGreetingGetOptions},
        list::ImapMailboxList,
        login::{ImapLogin, ImapLoginOptions},
        logout::ImapLogout,
        select::{ImapMailboxSelect, ImapMailboxSelectOptions},
        store::{ImapMessageStoreOptions, ImapMessageStoreSilent},
    },
    rfc4315::expunge_uid::ImapMessageExpungeUid,
    rfc6851::r#move::{ImapMessageMove, ImapMessageMoveOptions},
    sasl::auth_xoauth2::{ImapAuthXoauth2, ImapAuthXoauth2Options},
};

/// La risposta più lunga che si accetta. Gli allegati si chiedono a pezzi.
const MOST: u32 = 4 << 20;
/// Byte oltre i quali un allegato non si scarica: nessun server ne accetta di così grandi.
pub const BIGGEST: u32 = 64 << 20;

/// Che cosa si tiene in una cartella.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Use {
    Inbox,
    Sent,
    Drafts,
    Archive,
    Junk,
    Trash,
    Other,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Folder {
    /// Come la chiama il server.
    pub path: String,
    /// L'ultimo pezzo, da mostrare.
    pub name: String,
    pub role: Use,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Seen,
    Answered,
    Flagged,
}

/// Come si dimostra chi si è.
#[derive(Clone, Copy)]
pub enum Key<'a> {
    Password(&'a str),
    /// Un permesso fresco, di [`crate::oauth`].
    Token(&'a str),
}

pub struct Post<W> {
    wire: W,
    pieces: Fragmentizer,
    /// Comandi dati: ognuno ha il suo numero.
    said: u32,
    bite: Vec<u8>,
    /// Il server sa spostare in un colpo solo, e cancellare solo ciò che si dice.
    moves: bool,
    exact: bool,
}

/// Ciò che il server ha detto, senza il nome del comando davanti.
fn said(e: impl Display) -> Error {
    let text = e.to_string();
    for mark in [" NO ", " BAD ", " BYE "] {
        if let Some((_, why)) = text.split_once(mark) {
            return Error::Server(why.trim().into());
        }
    }
    Error::Strange
}

fn utf8(s: &IString) -> String {
    String::from_utf8_lossy(s.as_ref()).into_owned()
}

fn one(uid: u32) -> Result<SequenceSet, Error> {
    let uid = NonZeroU32::new(uid).ok_or(Error::Strange)?;
    SequenceSet::try_from([uid].as_slice()).map_err(|_| Error::Strange)
}

fn mailbox(path: &str) -> Result<Mailbox<'static>, Error> {
    Mailbox::try_from(path.to_string()).map_err(|_| Error::Strange)
}

const FIELDS: [&str; 8] = ["From", "Reply-To", "To", "Cc", "Subject", "Date", "Message-ID", "References"];

impl<W: Wire> Post<W> {
    /// Fa fare a una conversazione di `io-imap` tutta la sua strada.
    async fn run<C: ImapCoroutine<Yield = ImapYield>>(&mut self, mut talk: C) -> Result<C::Return, Error> {
        let (mut tag, mut read) = (None::<Tag<'static>>, None::<usize>);
        loop {
            let arg = match (&tag, read) {
                (Some(t), _) => Some(t.as_ref().as_bytes()),
                (None, Some(n)) => Some(&self.bite[..n]),
                (None, None) => None,
            };
            let state = talk.resume(&mut self.pieces, arg);
            (tag, read) = (None, None);
            match state {
                ImapCoroutineState::Complete(r) => return Ok(r),
                ImapCoroutineState::Yielded(ImapYield::WantsTag) => {
                    self.said += 1;
                    tag = Some(Tag::try_from(format!("a{}", self.said)).map_err(|_| Error::Strange)?);
                }
                ImapCoroutineState::Yielded(ImapYield::WantsWrite(bytes)) => self.wire.write(&bytes).await?,
                ImapCoroutineState::Yielded(ImapYield::WantsRead) => read = Some(self.wire.read(&mut self.bite).await?),
            }
        }
    }

    /// Saluta il server e si fa riconoscere.
    pub async fn enter(wire: W, user: &str, key: Key<'_>) -> Result<Self, Error> {
        let mut post = Self { wire, pieces: Fragmentizer::new(MOST), said: 0, bite: vec![0; BITE], moves: false, exact: false };
        post.run(ImapGreetingGet::new(ImapGreetingGetOptions { ensure_capabilities: true })).await?.map_err(said)?;
        let access = |e: Error| if let Error::Server(why) = e { Error::Access(why) } else { e };
        let can = match key {
            Key::Password(password) => {
                let login = ImapLogin::new(user, password, ImapLoginOptions { ensure_capabilities: true, auto_id: None }).map_err(|_| Error::Access(String::new()))?;
                post.run(login).await?.map_err(|e| access(said(e)))?
            }
            Key::Token(token) => {
                let options = ImapAuthXoauth2Options { initial_request: true, ensure_capabilities: true, auto_id: None };
                post.run(ImapAuthXoauth2::new(user, token, options)).await?.map_err(|e| access(said(e)))?
            }
        };
        let can = if can.is_empty() { post.run(ImapCapabilityGet::new()).await?.map_err(said)? } else { can };
        post.moves = can.contains(&Capability::Move);
        post.exact = can.contains(&Capability::UidPlus);
        Ok(post)
    }

    /// Le cartelle, prima quelle di tutti i giorni.
    pub async fn folders(&mut self) -> Result<Vec<Folder>, Error> {
        let all = ListMailbox::try_from("*").map_err(|_| Error::Strange)?;
        let list = self.run(ImapMailboxList::new(mailbox("")?, all)).await?.map_err(said)?.data;
        let mut folders = Vec::new();
        for (path, divider, about) in list {
            let is = |mark: &str| about.iter().any(|a| a.to_string().eq_ignore_ascii_case(mark));
            if about.contains(&FlagNameAttribute::Noselect) || is("\\NonExistent") {
                continue;
            }
            let path = match path {
                Mailbox::Inbox => "INBOX".to_string(),
                Mailbox::Other(o) => String::from_utf8_lossy(o.inner().as_ref()).into_owned(),
            };
            let name = match divider {
                Some(d) => path.rsplit(d.inner()).next().unwrap_or(&path).to_string(),
                None => path.clone(),
            };
            let role = match () {
                () if path.eq_ignore_ascii_case("INBOX") => Use::Inbox,
                () if is("\\Sent") => Use::Sent,
                () if is("\\Drafts") => Use::Drafts,
                () if is("\\Junk") => Use::Junk,
                () if is("\\Trash") => Use::Trash,
                () if is("\\Archive") || is("\\All") => Use::Archive,
                () => Use::Other,
            };
            folders.push(Folder { path, name, role });
        }
        // Chi non dice a che cosa servono le chiama almeno così.
        for (name, role) in [("Sent", Use::Sent), ("Drafts", Use::Drafts), ("Deleted", Use::Trash), ("Trash", Use::Trash), ("Junk", Use::Junk), ("Archive", Use::Archive)] {
            if !folders.iter().any(|f| f.role == role)
                && let Some(f) = folders.iter_mut().find(|f| f.role == Use::Other && f.name.starts_with(name))
            {
                f.role = role;
            }
        }
        folders.sort_by(|a, b| a.role.cmp(&b.role).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        Ok(folders)
    }

    /// Apre una cartella, o la riapre per sapere se c'è posta nuova. Quante lettere contiene.
    pub async fn open(&mut self, path: &str) -> Result<u32, Error> {
        let seen = self.run(ImapMailboxSelect::new(mailbox(path)?, ImapMailboxSelectOptions::default())).await?.map_err(said)?;
        Ok(seen.data.exists.unwrap_or(0))
    }

    async fn fetch(&mut self, what: SequenceSet, uid: bool, items: Vec<MessageDataItemName<'static>>) -> Result<Vec<Vec<MessageDataItem<'static>>>, Error> {
        let options = ImapMessageFetchOptions { uid, ..Default::default() };
        let items = MacroOrMessageDataItemNames::MessageDataItemNames(items);
        let got = self.run(ImapMessageFetch::new(what, items, options)).await?.map_err(said)?;
        Ok(got.data.into_values().map(Vec1::into_inner).collect())
    }

    /// Le teste delle lettere da `first` a `last`, contando da 1 la più vecchia. La più nuova è la prima.
    pub async fn heads(&mut self, first: u32, last: u32) -> Result<Vec<Head>, Error> {
        let (Some(a), Some(b)) = (NonZeroU32::new(first), NonZeroU32::new(last).filter(|l| l.get() >= first)) else { return Ok(Vec::new()) };
        let set = SequenceSet::try_from(format!("{a}:{b}").as_str()).map_err(|_| Error::Strange)?;
        let fields: Vec<AString<'static>> = FIELDS.iter().filter_map(|f| AString::try_from(*f).ok()).collect();
        let section = Section::HeaderFields(None, Vec1::try_from(fields).map_err(|_| Error::Strange)?);
        let items = vec![
            MessageDataItemName::Uid,
            MessageDataItemName::Flags,
            MessageDataItemName::BodyStructure,
            MessageDataItemName::BodyExt { section: Some(section), partial: None, peek: true },
        ];
        let mut heads: Vec<Head> = self.fetch(set, false, items).await?.into_iter().map(head).filter(|h| h.uid != 0).collect();
        heads.reverse();
        Ok(heads)
    }

    /// Un pezzo com'è scritto nella lettera. Non la segna come letta.
    pub async fn piece(&mut self, uid: u32, piece: &Piece) -> Result<Vec<u8>, Error> {
        self.take(uid, piece, None).await
    }

    /// Solo `len` byte di un pezzo, da `at`. Se ne arrivano di meno è finito.
    pub async fn part(&mut self, uid: u32, piece: &Piece, (at, len): (u32, u32)) -> Result<Vec<u8>, Error> {
        self.take(uid, piece, NonZeroU32::new(len).map(|len| (at, len))).await
    }

    async fn take(&mut self, uid: u32, piece: &Piece, partial: Option<(u32, NonZeroU32)>) -> Result<Vec<u8>, Error> {
        let path: Vec<NonZeroU32> = piece.path.iter().filter_map(|n| NonZeroU32::new(*n)).collect();
        let section = Section::Part(Part(Vec1::try_from(path).map_err(|_| Error::Strange)?));
        let items = vec![MessageDataItemName::BodyExt { section: Some(section), partial, peek: true }];
        for item in self.fetch(one(uid)?, true, items).await?.into_iter().flatten() {
            if let MessageDataItem::BodyExt { data, .. } = item {
                return Ok(data.into_option().map(|d| d.into_owned()).unwrap_or_default());
            }
        }
        // Qualcuno l'ha cancellata da un'altra parte.
        Err(Error::Server(String::new()))
    }

    pub async fn mark(&mut self, uid: u32, mark: Mark, on: bool) -> Result<(), Error> {
        let flag = match mark {
            Mark::Seen => Flag::Seen,
            Mark::Answered => Flag::Answered,
            Mark::Flagged => Flag::Flagged,
        };
        self.store(uid, flag, on).await
    }

    async fn store(&mut self, uid: u32, flag: Flag<'static>, on: bool) -> Result<(), Error> {
        let how = if on { StoreType::Add } else { StoreType::Remove };
        self.run(ImapMessageStoreSilent::new(one(uid)?, how, vec![flag], ImapMessageStoreOptions { uid: true })).await?.map_err(said)
    }

    /// Porta una lettera in un'altra cartella. Anche eliminare è questo: la si porta nel cestino.
    pub async fn carry(&mut self, uid: u32, to: &str) -> Result<(), Error> {
        if self.moves {
            return self.run(ImapMessageMove::new(one(uid)?, mailbox(to)?, ImapMessageMoveOptions { uid: true })).await?.map_err(said).map(|_| ());
        }
        self.run(ImapMessageCopy::new(one(uid)?, mailbox(to)?, ImapMessageCopyOptions { uid: true })).await?.map_err(said)?;
        self.store(uid, Flag::Deleted, true).await?;
        // Senza questo resta segnata come eliminata, e la toglierà il server: cancellare tutto il resto non tocca a noi.
        if self.exact {
            self.run(ImapMessageExpungeUid::new(one(uid)?)).await?.map_err(said)?;
        }
        Ok(())
    }

    /// Mette una lettera in una cartella, già letta: quelle spedite, se non lo fa il server.
    pub async fn file(&mut self, path: &str, letter: Vec<u8>) -> Result<(), Error> {
        let options = ImapMessageAppendOptions { flags: vec![Flag::Seen], ..Default::default() };
        self.run(ImapMessageAppend::new(mailbox(path)?, letter, options)).await?.map_err(said).map(|_| ())
    }

    pub async fn leave(mut self) -> Result<(), Error> {
        self.run(ImapLogout::new()).await?.map_err(said).map(|_| ())
    }
}

/// Una testa da ciò che il server ha detto di lei.
fn head(items: Vec<MessageDataItem<'static>>) -> Head {
    let mut h = Head::default();
    for item in items {
        match item {
            MessageDataItem::Uid(n) => h.uid = n.get(),
            MessageDataItem::Flags(flags) => {
                for f in flags {
                    match f {
                        FlagFetch::Flag(Flag::Seen) => h.seen = true,
                        FlagFetch::Flag(Flag::Answered) => h.answered = true,
                        FlagFetch::Flag(Flag::Flagged) => h.flagged = true,
                        _ => {}
                    }
                }
            }
            MessageDataItem::BodyExt { data, .. } => {
                if let Some(raw) = data.into_option() {
                    h.read(&raw);
                }
            }
            MessageDataItem::BodyStructure(b) => walk(&b, &mut Vec::new(), &mut h.pieces),
            _ => {}
        }
    }
    h
}

/// I pezzi di una lettera, con il numero che dà loro il server.
fn walk(body: &BodyStructure, path: &mut Vec<u32>, out: &mut Vec<Piece>) {
    match body {
        BodyStructure::Multi { bodies, .. } => {
            for (n, b) in (1..).zip(bodies.as_ref()) {
                path.push(n);
                walk(b, path, out);
                path.pop();
            }
        }
        BodyStructure::Single { body, extension_data } => {
            let kind = match &body.specific {
                SpecificFields::Basic { r#type, subtype } => format!("{}/{}", utf8(r#type), utf8(subtype)),
                SpecificFields::Text { subtype, .. } => format!("text/{}", utf8(subtype)),
                SpecificFields::Message { .. } => "message/rfc822".into(),
            };
            let kind = kind.to_ascii_lowercase();
            let about = |list: &[(IString, IString)], key: &str| list.iter().find(|p| p.0.as_ref().eq_ignore_ascii_case(key.as_bytes())).map(|p| p.1.as_ref().to_vec());
            let place = extension_data.as_ref().and_then(|e| e.tail.as_ref()).and_then(|d| d.disposition.as_ref());
            let params = &body.basic.parameter_list;
            let name = place
                .and_then(|p| about(&p.1, "filename*").map(|n| file_name(&n, true)).or_else(|| about(&p.1, "filename").map(|n| file_name(&n, false))))
                .or_else(|| about(params, "name*").map(|n| file_name(&n, true)))
                .or_else(|| about(params, "name").map(|n| file_name(&n, false)));
            let attached = place.is_some_and(|p| p.0.as_ref().eq_ignore_ascii_case(b"attachment")) || !kind.starts_with("text/");
            let name = match name.filter(|n| !n.is_empty()) {
                // Un allegato senza nome: gliene si dà uno.
                None if attached => Some(format!("allegato.{}", kind.rsplit(['/', '+', '.']).next().unwrap_or("bin"))),
                // Un testo nel corpo può avere un nome anche se non è un allegato.
                name => name.filter(|_| attached),
            };
            out.push(Piece {
                path: if path.is_empty() { vec![1] } else { path.clone() },
                kind,
                charset: about(params, "charset").map(|c| String::from_utf8_lossy(&c).into_owned()).unwrap_or_default(),
                encoding: utf8(&body.basic.content_transfer_encoding),
                name,
                size: body.basic.size,
            });
        }
    }
}

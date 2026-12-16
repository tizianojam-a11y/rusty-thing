//! Una lettera: la testa, i pezzi di cui è fatta, e come se ne scrive una.

use crate::{
    Error,
    html::{self, Page},
};
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use mime::{
    build::MimeBuildOptions,
    builder::MimeBuilder,
    codec::rfc2047,
    header::marker::{CC, DATE, FROM, IN_REPLY_TO, MESSAGE_ID, REFERENCES, REPLY_TO, SUBJECT, TO},
    tree::cst::MimeCst,
    value::{
        address::{MimeAddress, MimeAddressList, MimeMailbox},
        datetime::MimeDateTime,
    },
};

/// Qualcuno.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Person {
    pub name: String,
    pub address: String,
}

impl Person {
    /// Come si mostra: il nome, o l'indirizzo se non ce l'ha.
    pub fn shown(&self) -> &str {
        if self.name.trim().is_empty() { &self.address } else { self.name.trim() }
    }
}

/// Un pezzo di una lettera: il testo, o un allegato.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Piece {
    /// Il suo numero per il server: `1.2` è il secondo del primo.
    pub path: Vec<u32>,
    /// `text/html`, in minuscolo.
    pub kind: String,
    pub charset: String,
    pub encoding: String,
    /// Con un nome è un allegato.
    pub name: Option<String>,
    /// Byte com'è scritto nella lettera: in base64, quattro ogni tre.
    pub size: u32,
}

impl Piece {
    /// Byte una volta letto, circa.
    pub fn bytes(&self) -> u32 {
        if self.encoding.eq_ignore_ascii_case("base64") { self.size / 78 * 57 + self.size % 78 * 3 / 4 } else { self.size }
    }

    /// I suoi byte, da come sono scritti nella lettera.
    pub fn decode(&self, raw: &[u8]) -> Vec<u8> {
        let whole = self.alone(raw, "application/octet-stream");
        let cst = MimeCst::parse(&whole);
        cst.root.decoded().map(|d| d.into_owned()).unwrap_or_default()
    }

    /// Per leggerne i byte un pezzo per volta.
    pub fn opener(&self) -> Opener {
        let is = |e: &str| self.encoding.eq_ignore_ascii_case(e);
        match () {
            () if is("base64") => Opener::Base64 { held: 0, count: 0 },
            () if is("quoted-printable") => Opener::Quoted(Vec::new()),
            () => Opener::Plain,
        }
    }

    /// Il testo, se lo è.
    pub fn page(&self, raw: &[u8]) -> Page {
        let kind = format!("text/plain; charset=\"{}\"", if self.charset.is_empty() { "utf-8" } else { &self.charset });
        let whole = self.alone(raw, &kind);
        let cst = MimeCst::parse(&whole);
        let text = cst.root.text().unwrap_or_default();
        if self.kind == "text/html" { html::read(&text) } else { html::plain(&text) }
    }

    /// Il pezzo come se fosse una lettera intera: così lo legge chi sa leggere le lettere.
    fn alone(&self, raw: &[u8], kind: &str) -> Vec<u8> {
        let clean = |s: &str| s.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').collect::<String>();
        let mut whole = format!("Content-Type: {}\r\nContent-Transfer-Encoding: {}\r\n\r\n", clean(kind), clean(&self.encoding)).into_bytes();
        whole.extend_from_slice(raw);
        whole
    }
}

/// Legge i byte di un allegato via via che arrivano: vedi [`Piece::opener`].
pub enum Opener {
    Base64 { held: u32, count: u32 },
    /// Ciò che resta dall'ultimo `=`.
    Quoted(Vec<u8>),
    Plain,
}

impl Opener {
    /// Il pezzo seguente. `last`: dopo non c'è altro.
    pub fn open(&mut self, raw: &[u8], last: bool) -> Vec<u8> {
        match self {
            Opener::Plain => raw.to_vec(),
            Opener::Base64 { held, count } => {
                let mut out = Vec::with_capacity(raw.len() * 3 / 4 + 3);
                for b in raw {
                    let v = match b {
                        b'A'..=b'Z' => b - b'A',
                        b'a'..=b'z' => b - b'a' + 26,
                        b'0'..=b'9' => b - b'0' + 52,
                        b'+' => 62,
                        b'/' => 63,
                        _ => continue,
                    };
                    *held = *held << 6 | u32::from(v);
                    *count += 6;
                    if *count >= 8 {
                        *count -= 8;
                        out.push((*held >> *count) as u8);
                    }
                }
                out
            }
            Opener::Quoted(held) => {
                held.extend_from_slice(raw);
                let (mut out, mut i) = (Vec::with_capacity(held.len()), 0);
                while i < held.len() {
                    if held[i] != b'=' {
                        out.push(held[i]);
                        i += 1;
                        continue;
                    }
                    let hex = |n: usize| held.get(i + n).and_then(|b| (*b as char).to_digit(16));
                    match (hex(1), hex(2)) {
                        (Some(a), Some(b)) => {
                            out.push((a * 16 + b) as u8);
                            i += 3;
                        }
                        _ if i + 2 >= held.len() && !last => break,
                        // Un a capo che non c'era.
                        _ if held[i + 1..].starts_with(b"\r\n") => i += 3,
                        _ if held[i + 1..].starts_with(b"\n") => i += 2,
                        _ => i += 1,
                    }
                }
                held.drain(..i);
                out
            }
        }
    }
}

/// Ciò che si sa di una lettera senza aprirla.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Head {
    /// Il suo numero nella cartella, che non cambia.
    pub uid: u32,
    pub from: Person,
    /// A chi si risponde, se non a `from`.
    pub reply_to: Option<Person>,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub subject: String,
    /// Secondi dal 1970.
    pub date: i64,
    pub seen: bool,
    pub answered: bool,
    pub flagged: bool,
    pub id: Option<String>,
    pub references: Vec<String>,
    pub pieces: Vec<Piece>,
}

impl Head {
    /// Legge la testa com'è scritta.
    pub fn read(&mut self, raw: &[u8]) {
        let cst = MimeCst::parse(raw);
        let root = &cst.root;
        let people = |l: Option<MimeAddressList>| l.map(people).unwrap_or_default();
        self.from = people(root.header::<FROM>()).into_iter().next().unwrap_or_default();
        self.reply_to = people(root.header::<REPLY_TO>()).into_iter().next().filter(|r| r.address != self.from.address);
        self.to = people(root.header::<TO>());
        self.cc = people(root.header::<CC>());
        self.subject = root.header::<SUBJECT>().map(|s| tidy(&s)).unwrap_or_default();
        self.date = root.header::<DATE>().map_or(0, |d| d.to_unix_seconds());
        self.id = root.header::<MESSAGE_ID>().and_then(|i| i.into_iter().next());
        self.references = root.header::<REFERENCES>().unwrap_or_default();
    }

    /// Il pezzo da leggere: l'HTML se c'è, perché la versione semplice è spesso monca.
    pub fn text(&self) -> Option<&Piece> {
        let of = |kind: &str| self.pieces.iter().find(|p| p.kind == kind && p.name.is_none());
        of("text/html").or_else(|| of("text/plain"))
    }

    pub fn attachments(&self) -> impl Iterator<Item = &Piece> {
        self.pieces.iter().filter(|p| p.name.is_some())
    }
}

fn people(list: MimeAddressList) -> Vec<Person> {
    let one = |m: MimeMailbox| m.address.map(|a| Person { name: m.name.map(|n| tidy(&n)).unwrap_or_default(), address: a });
    let all = list.items.into_iter().flat_map(|a| match a {
        MimeAddress::Mailbox(m) => Vec::from([m]),
        MimeAddress::Group(g) => g.mailboxes,
    });
    all.filter_map(one).collect()
}

/// Una riga sola, senza caratteri che non si vedono o che girano il testo.
pub fn tidy(text: &str) -> String {
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    let clean: String = text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !hidden(*c)).collect();
    clean.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Il nome di un allegato come lo scrive chi segue le regole vecchie (`=?utf-8?…`) o quelle nuove (`utf-8''…`).
pub fn file_name(raw: &[u8], extended: bool) -> String {
    let name = if extended {
        let text = String::from_utf8_lossy(raw);
        let mut out = Vec::new();
        let mut bytes = text.splitn(3, '\'').nth(2).unwrap_or(&text).bytes();
        while let Some(b) = bytes.next() {
            let hex = |b: Option<u8>| b.and_then(|b| (b as char).to_digit(16));
            match b {
                b'%' => match (hex(bytes.next()), hex(bytes.next())) {
                    (Some(a), Some(b)) => out.push((a * 16 + b) as u8),
                    _ => break,
                },
                b => out.push(b),
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    } else {
        rfc2047::decode_text(raw).into_owned()
    };
    // Un nome non può portare in un'altra cartella.
    let name = tidy(&name);
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    last.trim_start_matches('.').chars().filter(|c| !"<>:\"|?*".contains(*c)).take(120).collect()
}

/// Una lettera da spedire.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Draft {
    pub from: Person,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub subject: String,
    pub text: String,
    /// A quale risponde, e quelle prima di lei.
    pub answers: Option<String>,
    pub references: Vec<String>,
}

impl Draft {
    /// Com'è scritta quando viaggia. `stamp` sono numeri a caso: la riconosceranno da quelli.
    pub fn write(&self, now: i64, stamp: u128) -> Result<Vec<u8>, Error> {
        let box_of = |p: &Person| MimeAddress::Mailbox(MimeMailbox { name: Some(p.name.clone()).filter(|n| !n.is_empty()), address: Some(p.address.clone()) });
        let list = |all: &[Person]| MimeAddressList { items: all.iter().map(box_of).collect() };
        let domain = self.from.address.rsplit('@').next().unwrap_or("localhost");
        let mut m = MimeBuilder::default();
        let mut make = || {
            m.header::<DATE>(MimeDateTime::from_unix_seconds(now, 0))?;
            m.header::<FROM>(list(core::slice::from_ref(&self.from)))?;
            m.header::<TO>(list(&self.to))?;
            if !self.cc.is_empty() {
                m.header::<CC>(list(&self.cc))?;
            }
            m.header::<SUBJECT>(tidy(&self.subject))?;
            m.header::<MESSAGE_ID>(Vec::from([format!("{stamp:032x}@{domain}")]))?;
            if let Some(id) = &self.answers {
                m.header::<IN_REPLY_TO>(Vec::from([id.clone()]))?;
                m.header::<REFERENCES>(self.references.iter().chain([id]).cloned().collect())?;
            }
            m.text(self.text.clone());
            Ok(())
        };
        make().and_then(|()| m.write(&MimeBuildOptions::default())).map_err(|_: mime::build::MimeBuildError| Error::Strange)
    }
}

/// Gli indirizzi scritti dall'utente, separati da virgole o spazi. `Err`: il primo che non va.
pub fn addresses(text: &str) -> Result<Vec<Person>, Error> {
    let each = text.split([',', ';', ' ']).map(str::trim).filter(|a| !a.is_empty());
    each.map(|a| if crate::account::plausible(a) { Ok(Person { name: String::new(), address: a.into() }) } else { Err(Error::Address(a.to_string())) }).collect()
}

/// L'oggetto di una risposta: un segno solo davanti, anche se la lettera ha già fatto avanti e indietro.
pub fn about(subject: &str, mark: &str) -> String {
    let mut rest = subject.trim();
    while let Some((_, tail)) = rest.split_once(':').filter(|(h, _)| ["re", "r", "fwd", "fw", "i", "aw", "wg"].iter().any(|m| h.trim().eq_ignore_ascii_case(m))) {
        rest = tail.trim();
    }
    format!("{mark}: {rest}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heads_are_read() {
        let mut h = Head::default();
        h.read(b"From: =?utf-8?Q?Pi=C3=A9?= <a@b.it>\r\nTo: Uno <u@b.it>, d@b.it\r\nReply-To: c@b.it\r\nSubject: =?iso-8859-1?Q?Perch=E9?=\r\n  no\r\nDate: Wed, 16 Dec 2026 10:00:00 +0100\r\nMessage-ID: <x@y>\r\n\r\n");
        assert_eq!((h.from.shown(), &*h.from.address, &*h.subject, h.date), ("Pié", "a@b.it", "Perché no", 1_797_411_600));
        assert_eq!((h.to.len(), h.to[1].shown(), h.reply_to.unwrap().address.as_str(), h.id.as_deref()), (2, "d@b.it", "c@b.it", Some("x@y")));
    }

    #[test]
    fn pieces_are_decoded() {
        let p = Piece { kind: "text/html".into(), charset: "windows-1252".into(), encoding: "quoted-printable".into(), ..Piece::default() };
        assert_eq!(p.page(b"<p>Perch=E9 =80 5=\r\n0</p>").text(), "Perché € 50\n");
        let p = Piece { kind: "image/png".into(), encoding: "BASE64".into(), size: 80, ..Piece::default() };
        assert_eq!(p.decode(b"AAEC\r\n/w==\r\n"), [0, 1, 2, 255]);
        let p = Piece { kind: "text/plain".into(), charset: "utf-8".into(), encoding: "8bit".into(), ..Piece::default() };
        assert_eq!(p.page("è così".as_bytes()).text(), "è così\n");
    }

    #[test]
    fn attachments_open_a_bit_at_a_time() {
        for (encoding, raw, want) in [("BASE64", &b"AAEC\r\n/wB+\r\nfg==\r\n"[..], &[0, 1, 2, 255, 0, 126, 126][..]), ("quoted-printable", b"uno=3D=\r\ndue\r\n=E8", b"uno=due\r\n\xE8"), ("8bit", b"a=b", b"a=b")] {
            let p = Piece { encoding: encoding.into(), ..Piece::default() };
            for step in 1..=raw.len() {
                let mut o = p.opener();
                let mut got = Vec::new();
                for (i, c) in raw.chunks(step).enumerate() {
                    got.extend(o.open(c, (i + 1) * step >= raw.len()));
                }
                assert_eq!(got, want, "{encoding} a pezzi di {step}");
            }
        }
    }

    #[test]
    fn file_names_stay_in_their_folder() {
        assert_eq!(file_name(b"=?utf-8?Q?perch=C3=A9.pdf?=", false), "perché.pdf");
        assert_eq!(file_name(b"utf-8'it'perch%C3%A9%20no.pdf", true), "perché no.pdf");
        assert_eq!(file_name(b"../../App/x.app", false), "x.app");
        assert_eq!(file_name(b"..\\..\\.x?y", false), "xy");
    }

    #[test]
    fn a_draft_reads_back() {
        let d = Draft {
            from: Person { name: "Pié".into(), address: "a@b.it".into() },
            to: addresses("c@d.it, e@f.it").unwrap(),
            subject: "Così\r\nBcc: spia@x.it".into(),
            text: "Ciao è\n.\nfine".into(),
            answers: Some("x@y".into()),
            references: Vec::from(["w@y".into()]),
            ..Draft::default()
        };
        let raw = d.write(1_797_411_600, 7).unwrap();
        let text = core::str::from_utf8(&raw).unwrap();
        assert!(text.is_ascii() && !text.contains("\r\nBcc"), "{text}");
        let mut h = Head::default();
        h.read(&raw);
        assert_eq!((h.from.name.as_str(), h.to.len(), h.subject.as_str(), h.references.len()), ("Pié", 2, "Così Bcc: spia@x.it", 2));
        let cst = MimeCst::parse(&raw);
        assert_eq!(cst.root.text().unwrap().replace("\r\n", "\n").trim_end(), "Ciao è\n.\nfine");
        assert_eq!(addresses("a@b.it x"), Err(Error::Address("x".into())));
    }

    #[test]
    fn one_re_is_enough() {
        assert_eq!(about("RE: R: Fwd: Ciao: a tutti", "Re"), "Re: Ciao: a tutti");
        assert_eq!(about("Ciao", "I"), "I: Ciao");
    }
}

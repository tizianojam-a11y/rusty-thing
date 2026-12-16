//! Un server di posta finto ma che funziona: tiene le lettere, le dà a chi le chiede e si ricorda che cosa gli si è detto.
//! Parla cifrato, coi certificati di prova di `rusty-tls`.

#![allow(dead_code)]

use rustls::{
    RootCertStore, ServerConfig, ServerConnection, StreamOwned,
    pki_types::{CertificateDer, PrivateKeyDer},
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
};

type Tls = BufReader<StreamOwned<ServerConnection, TcpStream>>;

pub fn trust() -> rusty_tls::Trust {
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(&include_bytes!("../../../crates/rusty-tls/tests/data/root.der")[..])).unwrap();
    rusty_tls::Trust::only(roots)
}

fn config() -> Arc<ServerConfig> {
    let key = PrivateKeyDer::try_from(&include_bytes!("../../../crates/rusty-tls/tests/data/server.key.der")[..]).unwrap();
    let c = ServerConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider())).with_protocol_versions(&[&rustls::version::TLS13]).unwrap();
    let cert = CertificateDer::from(&include_bytes!("../../../crates/rusty-tls/tests/data/server.der")[..]);
    Arc::new(c.with_no_client_auth().with_single_cert(vec![cert], key).unwrap())
}

#[derive(Clone, Default)]
pub struct Letter {
    pub uid: u32,
    pub seen: bool,
    pub answered: bool,
    /// Le righe di intestazione, già scritte.
    pub head: String,
    pub html: String,
    /// Nome e contenuto, già in base64.
    pub file: Option<(String, String)>,
}

pub struct Office {
    pub password: String,
    /// Nome, segno, lettere dalla più vecchia.
    pub folders: Vec<(String, &'static str, Vec<Letter>)>,
    /// Ciò che è stato spedito, com'è arrivato.
    pub sent: Vec<String>,
    /// Chiude la porta in faccia al prossimo comando, una volta.
    pub hang_up: bool,
    next: u32,
}

#[derive(Clone)]
pub struct Postman(pub Arc<Mutex<Office>>);

/// Date, mittente, oggetto: tutta gente inventata.
pub fn letter(from: &str, subject: &str, date: &str, html: &str) -> Letter {
    let head = format!("From: {from}\r\nTo: Ada <ada@posta.prova>, gruppo@posta.prova\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{}@posta.prova>\r\n\r\n", subject.len() * 31 + from.len());
    Letter { head, html: html.into(), ..Letter::default() }
}

impl Postman {
    /// Apre i due sportelli, e torna con le loro porte: ricevere, spedire.
    pub fn open(password: &str) -> (Self, u16, u16) {
        let folders = [("INBOX", ""), ("Spedite", "\\Sent "), ("Bozze", "\\Drafts "), ("Cestino", "\\Trash "), ("Lavoro/Fatture", "")];
        let folders = folders.into_iter().map(|(n, r)| (n.to_string(), r, Vec::new())).collect();
        let me = Self(Arc::new(Mutex::new(Office { password: password.into(), folders, sent: Vec::new(), hang_up: false, next: 100 })));
        let ports = [Self::imap as fn(&Self, &mut Tls) -> Option<()>, Self::smtp].map(|talk| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let me = me.clone();
            thread::spawn(move || {
                for tcp in listener.incoming() {
                    let me = me.clone();
                    thread::spawn(move || {
                        let tls = StreamOwned::new(ServerConnection::new(config()).unwrap(), tcp.unwrap());
                        talk(&me, &mut BufReader::new(tls))
                    });
                }
            });
            port
        });
        (me, ports[0], ports[1])
    }

    pub fn deliver(&self, folder: &str, mut letter: Letter) -> u32 {
        let mut o = self.0.lock().unwrap();
        o.next += 1;
        letter.uid = o.next;
        let uid = letter.uid;
        o.folders.iter_mut().find(|f| f.0 == folder).unwrap().2.push(letter);
        uid
    }

    /// Le lettere di una cartella: numero, letta, risposta.
    pub fn state(&self, folder: &str) -> Vec<(u32, bool, bool)> {
        let o = self.0.lock().unwrap();
        o.folders.iter().find(|f| f.0 == folder).unwrap().2.iter().map(|l| (l.uid, l.seen, l.answered)).collect()
    }

    fn imap(&self, s: &mut Tls) -> Option<()> {
        say(s, "* OK pronto\r\n")?;
        let mut open = usize::MAX;
        loop {
            let mut line = hear(s)?;
            // Ciò che non sta in una riga viene annunciato con quanti byte sono.
            while let Some(n) = line.strip_suffix('}').and_then(|l| l.rsplit_once('{')).and_then(|l| l.1.trim_end_matches('+').parse::<usize>().ok()) {
                if !line.ends_with("+}") {
                    say(s, "+ scrivi\r\n")?;
                }
                let mut data = vec![0; n];
                s.read_exact(&mut data).ok()?;
                line = line[..line.rfind('{')?].to_string() + std::str::from_utf8(&data).ok()? + &hear(s)?;
            }
            if std::mem::take(&mut self.0.lock().unwrap().hang_up) {
                return None;
            }
            let (tag, rest) = line.split_once(' ')?;
            let words: Vec<String> = rest.split(' ').map(|w| w.trim_matches('"').to_string()).collect();
            let verb = if words[0] == "UID" { format!("UID {}", words[1]) } else { words[0].clone() };
            let mut out: Vec<u8> = Vec::new();
            let mut end = "OK fatto".to_string();
            {
                let mut o = self.0.lock().unwrap();
                match verb.as_str() {
                    "CAPABILITY" => out.extend(b"* CAPABILITY IMAP4rev1 UIDPLUS MOVE SASL-IR LITERAL+\r\n"),
                    "LOGIN" if words[2] != o.password => end = "NO [AUTHENTICATIONFAILED] Invalid credentials".into(),
                    "LOGIN" | "LOGOUT" => {}
                    "LIST" => {
                        for (name, role, _) in &o.folders {
                            out.extend(format!("* LIST ({role}\\HasNoChildren) \"/\" \"{name}\"\r\n").bytes());
                        }
                    }
                    "SELECT" => {
                        open = o.folders.iter().position(|f| f.0 == words[1])?;
                        let known = o.folders[open].2.len();
                        out.extend(format!("* FLAGS (\\Seen \\Answered)\r\n* {known} EXISTS\r\n* 0 RECENT\r\n* OK [UIDVALIDITY 3] si\r\n").bytes());
                        end = "OK [READ-WRITE] aperta".into();
                    }
                    "FETCH" => {
                        let (a, b) = words[1].split_once(':').unwrap_or((&words[1], &words[1]));
                        for n in a.parse::<usize>().ok()?..=b.parse::<usize>().ok()? {
                            out.extend(describe(n, o.folders[open].2.get(n - 1)?));
                        }
                    }
                    "UID FETCH" => {
                        let uid = words[2].parse::<u32>().ok()?;
                        let (n, l) = o.folders[open].2.iter().enumerate().find(|l| l.1.uid == uid)?;
                        let (part, from) = words[3].strip_prefix("BODY.PEEK[")?.split_once(']')?;
                        let whole = if part == "2" { &l.file.as_ref()?.1 } else { &l.html };
                        let (at, len) = from.trim_matches(['<', '>']).split_once('.').map_or((0, usize::MAX), |(a, l)| (a.parse().unwrap(), l.parse().unwrap()));
                        let data = &whole.as_bytes()[at.min(whole.len())..at.saturating_add(len).min(whole.len())];
                        out.extend(format!("* {} FETCH (UID {uid} BODY[{part}]<{at}> {{{}}}\r\n", n + 1, data.len()).bytes());
                        out.extend(data);
                        out.extend(b")\r\n");
                    }
                    "UID STORE" => {
                        let uid = words[2].parse::<u32>().ok()?;
                        let l = o.folders[open].2.iter_mut().find(|l| l.uid == uid)?;
                        let on = words[3].starts_with('+');
                        match words[4].as_str() {
                            "(\\Seen)" => l.seen = on,
                            "(\\Answered)" => l.answered = on,
                            w => panic!("segno sconosciuto: {w}"),
                        }
                    }
                    "UID MOVE" => {
                        let uid = words[2].parse::<u32>().ok()?;
                        let n = o.folders[open].2.iter().position(|l| l.uid == uid)?;
                        let l = o.folders[open].2.remove(n);
                        o.folders.iter_mut().find(|f| f.0 == words[3])?.2.push(l);
                        out.extend(format!("* {} EXPUNGE\r\n", n + 1).bytes());
                    }
                    "APPEND" => {
                        let l = Letter { seen: true, head: line.split_once("Date:").map(|l| format!("Date:{}", l.1)).unwrap_or_default(), ..Letter::default() };
                        o.folders.iter_mut().find(|f| f.0 == words[1])?.2.push(l);
                    }
                    _ => end = format!("BAD {verb}?"),
                }
            }
            s.get_mut().write_all(&out).ok()?;
            say(s, &format!("{tag} {end}\r\n"))?;
        }
    }

    fn smtp(&self, s: &mut Tls) -> Option<()> {
        say(s, "220 pronto\r\n")?;
        loop {
            let line = hear(s)?;
            match line.split(' ').next()? {
                "EHLO" => say(s, "250-x\r\n250-AUTH PLAIN LOGIN\r\n250 SIZE 1000000\r\n")?,
                "AUTH" => say(s, "235 entrato\r\n")?,
                "MAIL" => say(s, "250 si\r\n")?,
                "RCPT" if line.contains("nessuno@") => say(s, "550 Qui non abita nessuno con questo nome\r\n")?,
                "RCPT" | "RSET" => say(s, "250 si\r\n")?,
                "DATA" => {
                    say(s, "354 scrivi\r\n")?;
                    let mut text = String::new();
                    loop {
                        let l = hear(s)?;
                        if l == "." {
                            break;
                        }
                        text += &l;
                        text.push('\n');
                    }
                    self.0.lock().unwrap().sent.push(text);
                    say(s, "250 presa\r\n")?;
                }
                _ => {
                    say(s, "221 ciao\r\n")?;
                    return None;
                }
            }
        }
    }
}

/// Com'è fatta una lettera, senza il suo testo.
fn describe(n: usize, l: &Letter) -> Vec<u8> {
    let text = format!("(\"text\" \"html\" (\"charset\" \"utf-8\") NIL NIL \"8bit\" {} 1 NIL NIL NIL NIL)", l.html.len());
    let shape = match &l.file {
        None => text,
        Some((name, data)) => {
            format!("({text}(\"application\" \"octet-stream\" (\"name\" \"{name}\") NIL NIL \"base64\" {} NIL (\"attachment\" (\"filename\" \"{name}\")) NIL NIL) \"mixed\" (\"boundary\" \"a\") NIL NIL NIL)", data.len())
        }
    };
    let flags = if l.seen { "\\Seen" } else { "" };
    format!("* {n} FETCH (UID {} FLAGS ({flags}) BODYSTRUCTURE {shape} BODY[HEADER.FIELDS (From)] {{{}}}\r\n{})\r\n", l.uid, l.head.len(), l.head).into_bytes()
}

fn hear(s: &mut Tls) -> Option<String> {
    let mut line = Vec::new();
    s.read_until(b'\n', &mut line).ok()?;
    let line = String::from_utf8(line).ok()?;
    Some(line.strip_suffix("\r\n")?.to_string())
}

fn say(s: &mut Tls, what: &str) -> Option<()> {
    s.get_mut().write_all(what.as_bytes()).ok()
}

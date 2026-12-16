//! Un server finto, che risponde a copione e controlla che cosa gli si chiede.

use rusty_mail::{
    Error, Wire,
    imap::{Key, Mark, Post, Use},
    letter::{Draft, Person},
    oauth, smtp,
};
use std::{
    collections::VecDeque,
    pin::pin,
    task::{Context, Poll, Waker},
};

/// Ciò che ci si aspetta di leggere, e la risposta. `§` è il numero del comando. Una riga vuota: il server parla per primo.
type Script = VecDeque<(&'static str, Vec<u8>)>;

struct Fake {
    script: Script,
    heard: Vec<u8>,
    says: VecDeque<u8>,
    /// Byte per volta, per provare che i pezzi si ricompongono.
    step: usize,
    all: std::rc::Rc<std::cell::RefCell<String>>,
}

fn fake(step: usize, script: &[(&'static str, &str)]) -> Fake {
    let mut script: Script = script.iter().map(|(a, b)| (*a, b.as_bytes().to_vec())).collect();
    let says = if script.front().is_some_and(|s| s.0.is_empty()) { script.pop_front().unwrap().1.into() } else { VecDeque::new() };
    Fake { script, heard: Vec::new(), says, step, all: Default::default() }
}

impl Wire for Fake {
    async fn read(&mut self, into: &mut [u8]) -> Result<usize, Error> {
        if self.says.is_empty() {
            return Err(Error::Lost);
        }
        let n = self.step.min(into.len()).min(self.says.len());
        for b in &mut into[..n] {
            *b = self.says.pop_front().unwrap();
        }
        Ok(n)
    }

    async fn write(&mut self, data: &[u8]) -> Result<(), Error> {
        self.heard.extend_from_slice(data);
        self.all.borrow_mut().push_str(&String::from_utf8_lossy(data));
        let heard = String::from_utf8(self.heard.clone()).unwrap();
        let Some((want, answer)) = self.script.front() else { panic!("di troppo: {heard}") };
        // Un comando finisce dove finisce quello atteso.
        if !heard.ends_with("\r\n") || !heard.trim_end().ends_with(want.rsplit('…').next().unwrap().trim_end()) && want.contains('…') {
            return Ok(());
        }
        let (tag, body) = if want.starts_with('§') { heard.split_once(' ').unwrap() } else { ("", &*heard) };
        let want = want.trim_start_matches("§ ");
        let start = want.split('…').next().unwrap();
        assert!(if want.contains('…') { body.starts_with(start) } else { body.trim_end() == want }, "atteso {want:?}, sentito {body:?}");
        let answer = String::from_utf8_lossy(answer).replace('§', tag).into_bytes();
        self.says.extend(answer);
        self.heard.clear();
        self.script.pop_front();
        Ok(())
    }
}

fn run<T>(f: impl Future<Output = T>) -> T {
    let mut f = pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(t) => t,
        Poll::Pending => panic!("il server finto risponde subito"),
    }
}

const CAN: &str = "* CAPABILITY IMAP4rev1 UIDPLUS MOVE AUTH=PLAIN AUTH=XOAUTH2 SASL-IR\r\n";
const HELLO: &str = "* OK pronto\r\n";

fn can(end: &str) -> String {
    format!("{CAN}{end}")
}

#[test]
fn a_morning_with_the_mail() {
    let text = "<p>Ciao <b>mondo</b></p>";
    let header = "From: =?utf-8?Q?Pi=C3=A9?= <p@x.it>\r\nTo: io@gmail.com\r\nSubject: Il conto\r\nDate: Wed, 16 Dec 2026 10:00:00 +0100\r\nMessage-ID: <1@x.it>\r\n\r\n";
    let shape = r#"((("text" "plain" ("charset" "utf-8") NIL NIL "7bit" 12 1 NIL NIL NIL NIL)("text" "html" ("charset" "utf-8") NIL NIL "quoted-printable" 24 1 NIL NIL NIL NIL) "alternative" ("boundary" "b") NIL NIL NIL)("application" "pdf" ("name" "conto.pdf") NIL NIL "base64" 780 NIL ("attachment" ("filename" "=?utf-8?Q?conto_di_perch=C3=A9.pdf?=")) NIL NIL) "mixed" ("boundary" "a") NIL NIL NIL)"#;
    let heads = format!(
        "* 41 FETCH (UID 907 FLAGS (\\Seen) BODYSTRUCTURE (\"text\" \"plain\" NIL NIL NIL \"7bit\" 3 1) BODY[HEADER.FIELDS (From)] {{19}}\r\nFrom: uno@x.it\r\n\r\n\r\n)\r\n* 42 FETCH (UID 911 FLAGS () BODYSTRUCTURE {shape} BODY[HEADER.FIELDS (From)] {{{}}}\r\n{header})\r\n§ OK fatto\r\n",
        header.len()
    );
    let heads = heads.replace("{19}", &format!("{{{}}}", "From: uno@x.it\r\n\r\n\r\n".len()));
    let piece = format!("* 42 FETCH (UID 911 BODY[1.2] {{{}}}\r\n{text})\r\n§ OK fatto\r\n", text.len());
    for step in [1, 7, 4096] {
        let wire = fake(
            step,
            &[
                ("", HELLO),
                ("§ CAPABILITY", &can("§ OK fatto\r\n")),
                ("§ LOGIN …", "§ OK entrato\r\n"),
                ("§ CAPABILITY", &can("§ OK fatto\r\n")),
                ("§ LIST \"\" \"*\"", "* LIST (\\HasNoChildren) \"/\" \"Lavoro/Fatture &AOA-\"\r\n* LIST (\\HasNoChildren \\Trash) \"/\" \"[Gmail]/Cestino\"\r\n* LIST (\\HasChildren \\Noselect) \"/\" \"[Gmail]\"\r\n* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n§ OK fatto\r\n"),
                ("§ SELECT INBOX", "* FLAGS (\\Seen)\r\n* 42 EXISTS\r\n* 0 RECENT\r\n* OK [UIDVALIDITY 3] si\r\n§ OK [READ-WRITE] aperta\r\n"),
                ("§ FETCH 41:42 (UID FLAGS BODYSTRUCTURE BODY.PEEK[HEADER.FIELDS (From Reply-To To Cc Subject Date Message-ID References)])", &heads),
                ("§ UID FETCH 911 BODY.PEEK[1.2]", &piece),
                ("§ UID FETCH 911 BODY.PEEK[2]<4096.8192>", "* 42 FETCH (UID 911 BODY[2]<4096> {4}\r\nAAEC)\r\n§ OK fatto\r\n"),
                ("§ UID STORE 911 +FLAGS.SILENT (\\Seen)", "§ OK fatto\r\n"),
                ("§ UID MOVE 907 [Gmail]/Cestino", "* 41 EXPUNGE\r\n§ OK fatto\r\n"),
                ("§ LOGOUT", "* BYE ciao\r\n§ OK fatto\r\n"),
            ],
        );
        run(async {
            let mut post = Post::enter(wire, "io@gmail.com", Key::Password("un segreto")).await?;
            let folders = post.folders().await?;
            let names: Vec<_> = folders.iter().map(|f| (f.name.as_str(), f.role)).collect();
            assert_eq!(names, [("INBOX", Use::Inbox), ("Cestino", Use::Trash), ("Fatture à", Use::Other)]);
            assert_eq!(post.open(&folders[0].path).await?, 42);
            let heads = post.heads(41, 42).await?;
            let h = &heads[0];
            assert_eq!((h.uid, h.seen, h.from.shown(), h.subject.as_str(), h.id.as_deref()), (911, false, "Pié", "Il conto", Some("1@x.it")));
            assert_eq!((heads[1].uid, heads[1].seen, heads[1].from.shown()), (907, true, "uno@x.it"));
            let files: Vec<_> = h.attachments().map(|p| (p.name.as_deref().unwrap(), p.path.as_slice(), p.bytes())).collect();
            assert_eq!(files, [("conto di perché.pdf", &[2][..], 570)]);
            let text = h.text().unwrap();
            assert_eq!(text.path, [1, 2]);
            let page = text.page(&post.piece(h.uid, text).await?);
            assert_eq!(page.text(), "Ciao mondo\n");
            let file = h.attachments().next().unwrap();
            assert_eq!(post.part(h.uid, file, (4096, 8192)).await?, b"AAEC");
            post.mark(h.uid, Mark::Seen, true).await?;
            post.carry(heads[1].uid, &folders[1].path).await?;
            post.leave().await
        })
        .unwrap();
    }
}

#[test]
fn what_goes_wrong_is_told() {
    let wrong = fake(64, &[("", HELLO), ("§ CAPABILITY", &can("§ OK fatto\r\n")), ("§ LOGIN …", "§ NO [AUTHENTICATIONFAILED] Invalid credentials\r\n")]);
    match run(Post::enter(wrong, "io@gmail.com", Key::Password("x"))) {
        Err(Error::Access(why)) => assert!(why.contains("Invalid credentials"), "{why}"),
        Err(e) => panic!("{e:?}"),
        Ok(_) => panic!("entrato"),
    }
    let gone = fake(64, &[("", HELLO), ("§ CAPABILITY", "* CAPAB")]);
    assert!(matches!(run(Post::enter(gone, "io@gmail.com", Key::Password("x"))), Err(Error::Lost)));
    let noise = fake(64, &[("", "HTTP/1.1 400 Bad Request\r\n\r\n")]);
    assert!(run(Post::enter(noise, "io@gmail.com", Key::Password("x"))).is_err());
}

#[test]
fn sending() {
    let someone = |a: &str| Person { name: String::new(), address: a.into() };
    let draft = Draft { from: someone("io@gmail.com"), to: vec![someone("tu@x.it")], subject: "Prova".into(), text: "uno\n.due\n".into(), ..Draft::default() };
    let letter = draft.write(1_797_411_600, 1).unwrap();
    let hello = "250-x\r\n250-AUTH PLAIN LOGIN XOAUTH2\r\n250 SIZE 1000000\r\n";
    let wire = |end, next: (&'static str, &'static str)| {
        fake(
            3,
            &[
                ("", "220 pronto\r\n"),
                ("EHLO [127.0.0.1]", hello),
                ("AUTH PLAIN …", "235 entrato\r\n"),
                ("MAIL FROM:<io@gmail.com>…", "250 si\r\n"),
                ("RCPT TO:<tu@x.it>", end),
                next,
                ("Date:…\r\n.", "250 presa\r\n"),
                ("QUIT", "221 ciao\r\n"),
            ],
        )
    };
    let mut good = wire("250 si\r\n", ("DATA", "354 scrivi\r\n"));
    run(smtp::send(&mut good, false, "io@gmail.com", Key::Password("p"), &draft.from, &[&draft.to[0]], letter.clone())).unwrap();
    assert!(good.script.is_empty());
    assert!(good.all.borrow().contains("\r\n..due"), "un punto solo finirebbe la lettera");
    let mut bad = wire("550 chi?\r\n", ("RSET", "250 si\r\n"));
    assert_eq!(run(smtp::send(&mut bad, false, "io@gmail.com", Key::Password("p"), &draft.from, &[&draft.to[0]], letter)), Err(Error::Server("550 chi?".into())));
}

#[test]
fn microsoft_gives_a_permit() {
    let answer = |status: &str, body: &str| format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    let talk = |body: String| Plain { says: body.into_bytes(), at: 0, heard: String::new() };
    let mut w = talk(answer("200 OK", r#"{"user_code":"ABCD-EFG","device_code":"dd","verification_uri":"https://microsoft.com/link","expires_in":900,"interval":5}"#));
    let invite = run(oauth::invite(&mut w, "01234567-89ab-cdef-0123-456789abcdef")).unwrap();
    assert_eq!((invite.code.as_str(), invite.every), ("ABCD-EFG", 5));
    assert!(w.heard.contains("scope=https%3A%2F%2Foutlook.office.com%2FIMAP.AccessAsUser.All%20"));
    let mut w = talk(answer("400 Bad Request", r#"{"error":"authorization_pending","error_description":"aspetta"}"#));
    assert!(run(oauth::ask(&mut w, "x", &invite)).unwrap().is_none());
    let mut w = talk(answer("200 OK", r#"{"token_type":"Bearer","expires_in":3599,"access_token":"AA","refresh_token":"RR"}"#));
    let permit = run(oauth::ask(&mut w, "x", &invite)).unwrap().unwrap();
    assert_eq!((permit.access.as_str(), permit.refresh.as_str(), permit.lasts), ("AA", "RR", 3599));
    let mut w = talk(answer("200 OK", r#"{"access_token":"BB"}"#));
    assert_eq!(run(oauth::renew(&mut w, "x", "RR")).unwrap().refresh, "RR");
    let mut w = talk(answer("400 Bad Request", "{\"error\":\"invalid_grant\",\"error_description\":\"scaduto\\r\\nTrace\"}"));
    assert_eq!(run(oauth::renew(&mut w, "x", "RR")).err(), Some(Error::Access("scaduto".into())));
}

struct Plain {
    says: Vec<u8>,
    at: usize,
    heard: String,
}

impl Wire for Plain {
    async fn read(&mut self, into: &mut [u8]) -> Result<usize, Error> {
        let n = into.len().min(7).min(self.says.len() - self.at);
        into[..n].copy_from_slice(&self.says[self.at..self.at + n]);
        self.at += n;
        if n == 0 { Err(Error::Lost) } else { Ok(n) }
    }

    async fn write(&mut self, data: &[u8]) -> Result<(), Error> {
        self.heard.push_str(std::str::from_utf8(data).unwrap());
        Ok(())
    }
}

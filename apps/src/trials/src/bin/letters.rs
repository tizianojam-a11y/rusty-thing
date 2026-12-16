//! La posta sulla scheda, senza rete: un server che sta in memoria dà le sue lettere, e si misura quanto ci vuole a capirle, a
//! impaginarne una lunga e a disegnarla, e quanta pila serve.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::{collections::VecDeque, format, string::String, vec::Vec};
use core::cell::Cell;
use mail::read::Reader;
use rusty_desk::Desk;
use rusty_mail::{
    Error, Wire,
    imap::{Key, Post},
};
use rusty_sdk::{App, abi, files, log, now};
use rusty_type::Type;
use rusty_ui::{Bands, Painter, Rect, strings::Lang, theme::{Color, DARK}};

rusty_sdk::app!(main);

const SHAPE: &str = r#"((("text" "plain" ("charset" "utf-8") NIL NIL "7bit" 12 1 NIL NIL NIL NIL)("text" "html" ("charset" "utf-8") NIL NIL "8bit" 60000 1 NIL NIL NIL NIL) "alternative" ("boundary" "b") NIL NIL NIL)("application" "pdf" ("name" "conto.pdf") NIL NIL "base64" 780 NIL ("attachment" ("filename" "=?utf-8?Q?conto_di_perch=C3=A9.pdf?=")) NIL NIL) "mixed" ("boundary" "a") NIL NIL NIL)"#;
const HEAD: &str = "From: =?utf-8?Q?Pi=C3=A9?= <p@x.prova>\r\nTo: io@x.prova\r\nSubject: =?utf-8?Q?Il_conto_di_perch=C3=A9?=\r\nDate: Wed, 16 Dec 2026 10:00:00 +0100\r\nMessage-ID: <1@x.prova>\r\n\r\n";

/// Risponde da sé a ciò che gli si scrive.
struct Echo {
    says: VecDeque<u8>,
    letter: String,
}

impl Wire for Echo {
    async fn read(&mut self, to: &mut [u8]) -> Result<usize, Error> {
        let n = to.len().min(self.says.len());
        for (b, s) in to.iter_mut().zip(self.says.drain(..n)) {
            *b = s;
        }
        if n == 0 { Err(Error::Lost) } else { Ok(n) }
    }

    async fn write(&mut self, data: &[u8]) -> Result<(), Error> {
        let line = core::str::from_utf8(data).map_err(|_| Error::Strange)?;
        let (tag, rest) = line.split_once(' ').ok_or(Error::Strange)?;
        if rest.starts_with("CAPABILITY") {
            self.says.extend(b"* CAPABILITY IMAP4rev1 UIDPLUS MOVE SASL-IR\r\n");
        } else if rest.starts_with("SELECT") {
            self.says.extend(b"* FLAGS (\\Seen)\r\n* 24 EXISTS\r\n* 0 RECENT\r\n");
        } else if rest.starts_with("FETCH") {
            for n in 1..=24 {
                self.says.extend(format!("* {n} FETCH (UID {n} FLAGS (\\Seen) BODYSTRUCTURE {SHAPE} BODY[HEADER.FIELDS (From)] {{{}}}\r\n{HEAD})\r\n", HEAD.len()).bytes());
            }
        } else if rest.starts_with("UID FETCH") {
            self.says.extend(format!("* 1 FETCH (UID 1 BODY[1.2] {{{}}}\r\n{})\r\n", self.letter.len(), self.letter).bytes());
        }
        self.says.extend(format!("{tag} OK fatto\r\n").bytes());
        Ok(())
    }
}

/// Quanti byte di pila si segnano per vedere fin dove si arriva.
const MARKED: usize = 34 * 1024;

#[inline(never)]
fn mark() -> usize {
    let mut room = [0xA5u8; MARKED];
    core::hint::black_box(&mut room).as_ptr() as usize
}

fn used(low: usize) -> usize {
    // SAFETY: i byte da `low` in su sono pila di questo filo, segnata da `mark` e mappata; si leggono soltanto.
    let free = (0..MARKED).take_while(|i| unsafe { ((low + i) as *const u8).read_volatile() } == 0xA5).count();
    MARKED - free
}

struct Show<'a>(&'a Desk, &'a Reader);
impl rusty_sdk::Picture for Show<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        let p = &mut Painter::new(rows, width, y as i32, &DARK);
        p.fill(Rect::new(0, 0, 1024, 600), Color::Screen);
        self.1.paint(self.0, p);
    }
}

fn main(mut app: App) {
    let low = mark();
    let mut letter = String::new();
    while letter.len() < 60_000 {
        letter += "<p>Ti mando il conto di <b>dicembre</b>: sono <i>87 euro</i>, come il mese scorso; puoi pagare entro il 15 gennaio, e se qualcosa non torna <a href=\"https://conto.prova/\">scrivimi pure</a>.</p>";
    }
    let t = now();
    let lap = Cell::new(t);
    let step = |what: &str| {
        let us = now() - lap.get();
        log!("letters: {what} in {us} us, pila {}", used(low));
        rusty_sdk::wait_until(now() + 30_000);
        lap.set(now());
    };
    let echo = Echo { says: b"* OK pronto\r\n".iter().copied().collect(), letter };
    let got: Result<(), Error> = files::wait(async {
        let mut post = Post::enter(echo, "io@x.prova", Key::Password("x")).await?;
        let count = post.open("INBOX").await?;
        step("entrata");
        let heads = post.heads(1, count).await?;
        step("24 lettere d'elenco");
        let head = heads.first().ok_or(Error::Strange)?;
        let piece = head.text().ok_or(Error::Strange)?;
        let raw = post.part(head.uid, piece, (0, 1 << 20)).await?;
        step("60 KB di lettera");
        let page = piece.page(&raw);
        step("HTML capito");
        let mut d = Desk { lang: Lang::It, t: Type::new(), dirty: Bands::ALL };
        step("caratteri pronti");
        let mut r = Reader::new(&mut d, head, "io@x.prova", true);
        step("intestazione impaginata");
        r.set_page(&mut d, &page);
        step("lettera impaginata");
        let all: Vec<_> = Bands::ALL.iter().collect();
        for _ in 0..3 {
            app.screen.draw(&Show(&d, &r), all.iter().copied());
            step("schermata disegnata");
            app.screen.show();
            rusty_sdk::wait_until(now() + 40_000);
            lap.set(now());
        }
        Ok(())
    });
    log!("letters: {got:?}, {} ms in tutto, {} fogli", (now() - t) / 1000, abi::FRAMES);
}

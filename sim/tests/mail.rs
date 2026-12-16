//! Una mattina con la posta, contro un server finto: si entra, si legge, si salva un allegato, si risponde.

mod postman;
mod robot;

use postman::{Letter, Postman, letter, trust};
use robot::{Robot, ready};
use rusty_mail::account::unpack;
use rusty_sdk::{App, files, pc, pc::Reader};
use std::time::{Duration, Instant};

const BILL: &str = "<p>Ciao Ada,</p><p>ti mando il conto di <b>dicembre</b>. Sono <i>87 euro</i>, come il mese scorso; puoi pagare entro il 15 gennaio, e se qualcosa non torna scrivimi pure.</p><h2>In breve</h2><ul><li>energia: 52 euro</li><li>gas: 35 euro, perché l’inverno è arrivato presto</li></ul><p>Tutto il resto è <a href=\"https://conto.prova/ada/dicembre?numero=12\">sulla tua pagina</a>.</p><blockquote><p>Mi mandi il conto di dicembre?</p><p>Grazie, Ada</p></blockquote>";

fn main(app: App) {
    ready();
    mail::run(app, trust());
    // Ciò che è rimasto sulla scheda, prima che sparisca.
    let saved = files::wait(async {
        let f = files::open("1/Posta/conto dicembre.pdf").await?;
        let (room, n) = f.read(0, files::Buffer::new(files::Buffer::MOST)).await?;
        Ok::<_, files::Error>((f.size, room[..n.min(200)].to_vec()))
    });
    assert_eq!(saved, Ok((300_000, (0..200u32).map(|i| (i % 251) as u8).collect())));
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn base64(data: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for (i, c) in data.chunks(3).enumerate() {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for k in 0..4 {
            out.push(if k <= c.len() { ABC[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
        }
        if i % 19 == 18 {
            out += "\r\n";
        }
    }
    out
}

#[test]
fn a_morning() {
    let (post, imap, smtp) = Postman::open("segreta9");
    pc::STAND_INS.lock().unwrap().extend([("posta.prova", 993, imap), ("posta.prova", 465, smtp)]);
    let people = [
        ("Grace Hopper <grace@nave.prova>", "Il manuale del compilatore, seconda bozza"),
        ("Circolo degli scacchi <circolo@scacchi.prova>", "Torneo di Natale: chi porta il panettone?"),
        ("=?utf-8?Q?Biblioteca_comunale_di_Forl=C3=AC?= <prestiti@biblioteca.prova>", "Il libro che aspettavi =?utf-8?Q?=C3=A8?= arrivato"),
        ("Charles Babbage <charles@macchina.prova>", "Ho bisogno di altri ingranaggi, e anche di un posto dove mettere tutti quelli che ho comprato l'anno scorso"),
        ("nonna@casa.prova", ""),
    ];
    for n in 0..40u32 {
        let (from, subject) = people[n as usize % people.len()];
        let html = format!("<p>Lettera numero {n}.</p>").repeat(1 + n as usize % 30);
        let l = letter(from, subject, &format!("{} Dec 2026 {:02}:15:00 +0100", 1 + n / 4, 8 + n % 12), &html);
        post.deliver("INBOX", Letter { seen: n < 35, ..l });
    }
    let file: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let bill = letter("Luce e Gas <conti@energia.prova>", "Il conto di dicembre", "Tue, 15 Dec 2026 10:00:00 +0100", BILL);
    let bill = post.deliver("INBOX", Letter { file: Some(("conto dicembre.pdf".into(), base64(&file))), ..bill });

    let (r, app) = Robot::resume(Reader::blank(64), false, main, b"", &[".pdf"]);
    r.save("mail-whose");
    r.tap(500, 344);
    r.write("ada");
    r.save("mail-address");
    // La chiocciola, il dominio, e avanti.
    r.tap(140, 140);
    r.write("posta.prova");
    r.tap(900, 560);
    r.write("sbagliata");
    r.save("mail-password");
    r.tap(900, 560);
    // Il dominio dà `imap.posta.prova`, che non esiste: si scrive il server giusto.
    let soon = || std::thread::sleep(Duration::from_millis(600));
    soon();
    r.save("mail-server");
    for _ in 0..2 {
        r.erase(16);
        r.write("posta.prova");
        r.tap(900, 560);
    }
    soon();
    r.still();
    r.save("mail-refused");
    // Di nuovo, con quella giusta.
    r.write("segreta9");
    r.tap(900, 560);
    soon();
    r.still();
    r.save("mail-list");
    let kept = unpack(&pc::KEPT.lock().unwrap()).unwrap();
    assert_eq!((kept.len(), kept[0].address.as_str(), kept[0].imap.host.as_str()), (1, "ada@posta.prova", "posta.prova"));
    assert_eq!((kept[0].smtp.host.as_str(), kept[0].smtp.port), ("posta.prova", 465));

    // La lettera in cima, col suo allegato.
    r.tap(600, 40);
    soon();
    r.save("mail-letter");
    wait("aprendola è letta", || post.state("INBOX").last() == Some(&(bill, true, false)));
    r.tap(600, 178);
    soon();
    r.still();
    r.save("mail-saved");
    r.drag(600, 560, 60);
    r.save("mail-letter-end");

    // Rispondere, anche se intanto il collegamento è caduto.
    post.0.lock().unwrap().hang_up = true;
    r.tap(116, 135);
    r.write("grazie, pago domani.");
    r.save("mail-writing");
    r.tap(900, 48);
    r.save("mail-written");
    r.tap(900, 48);
    soon();
    r.save("mail-going");
    wait("parte", || post.0.lock().unwrap().sent.len() == 1);
    wait("resta la copia, e il segno", || post.state("Spedite").len() == 1 && post.state("INBOX").last().unwrap().2);
    let sent = post.0.lock().unwrap().sent[0].clone();
    assert!(sent.contains("grazie, pago domani.") && sent.contains("In-Reply-To: <") && sent.contains("conti@energia.prova"), "{sent}");
    r.still();

    // Più giù ci sono le altre.
    for _ in 0..4 {
        r.drag(600, 560, 60);
    }
    soon();
    r.save("mail-bottom");
    r.assert_idle("l'elenco");

    // Un'altra cartella, e poi si butta via una lettera.
    r.tap(116, 315);
    soon();
    r.save("mail-trash");
    r.tap(116, 153);
    soon();
    r.tap(600, 124);
    soon();
    r.tap(116, 535);
    wait("è nel cestino", || post.state("Cestino").len() == 1);
    r.save("mail-deleted");

    // Una lettera a chi non c'è: il server lo dice, e non si perde niente.
    r.tap(116, 550);
    r.write("gra");
    r.save("mail-guess");
    r.tap(160, 200);
    r.write("nessuno@posta.prova");
    r.tap(900, 48);
    r.write("prova");
    r.tap(900, 48);
    r.write("ciao");
    r.tap(900, 48);
    r.tap(900, 48);
    soon();
    r.save("mail-nobody");
    r.tap(48, 48);
    r.save("mail-sure");
    r.tap(640, 358);
    r.tap(184, 48);
    r.save("mail-accounts");
    r.tap(48, 48);
    r.tap(48, 48);
    assert_eq!(app.join().unwrap(), 0);
}

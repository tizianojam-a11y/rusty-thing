//! La posta vera, dal PC, con lo stesso codice del tablet: si entra, si guardano le cartelle e le ultime lettere.
//!
//!     cargo run -p rusty-sim --example posta
//!
//! La password si scrive qui e non si vede. Non finisce in nessun file, e di ciò che arriva si dicono solo i numeri.

use mail::courier::{Ask, Courier, News};
use rusty_mail::{
    account::{Account, Kind, Secret},
    imap::Use,
};
use rusty_sdk::{App, abi::Input, now, pc, wait_until};
use rusty_tls::Trust;
use std::{io::Write, rc::Rc};

struct Nothing;

impl pc::Board for Nothing {
    fn show(&mut self, _: &[u16]) -> bool {
        true
    }
    fn input(&mut self) -> Input {
        Input::default()
    }
}

fn turn(courier: &mut Courier, ask: Ask) -> Option<News> {
    let t = now();
    courier.ask(ask);
    loop {
        if let Some(news) = courier.turn() {
            println!("   {} ms", (now() - t) / 1000);
            return match news {
                News::Wrong(_, why) => {
                    println!("NON RIUSCITO: {why:?}");
                    None
                }
                it => Some(it),
            };
        }
        wait_until(now() + 5_000);
    }
}

fn main_app(_: App) {
    print!("Indirizzo: ");
    std::io::stdout().flush().unwrap();
    let mut address = String::new();
    std::io::stdin().read_line(&mut address).unwrap();
    let address = address.trim().to_string();
    let password = rpassword::prompt_password("Password per le app (non si vede mentre scrivi): ").unwrap().replace(' ', "");
    let kind = Kind::of(&address);
    println!("caselle di {kind:?}, password di {} caratteri", password.chars().count());
    let (imap, smtp) = kind.servers(&address);
    let account = Account { kind, address, name: String::new(), secret: Secret::Password(password), imap, smtp };
    let mut courier = Courier::new(account, Rc::new(Trust::web()));

    println!("1. Si entra");
    let Some(News::Folders(folders)) = turn(&mut courier, Ask::Folders) else { return };
    println!("   entrato, {} cartelle", folders.len());
    let Some(inbox) = folders.iter().find(|f| f.role == Use::Inbox) else { return println!("   manca la posta in arrivo") };
    println!("2. Si apre la posta in arrivo");
    let Some(News::Opened { heads, below, .. }) = turn(&mut courier, Ask::Open(inbox.path.clone())) else { return };
    println!("   {} lettere lette, altre {below} sotto", heads.len());
    let Some((uid, piece)) = heads.iter().find_map(|h| Some((h.uid, h.text()?.clone()))) else { return println!("   nessuna da aprire") };
    println!("3. Si apre la più recente");
    let Some(News::Page { page, .. }) = turn(&mut courier, Ask::Read { uid, piece }) else { return };
    println!("   {} caratteri", page.text().chars().count());
    println!("TUTTO BENE");
}

fn main() {
    pc::run(main_app, false, Box::new(Nothing));
}

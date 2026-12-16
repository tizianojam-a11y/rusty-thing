//! Spedire una lettera.

use crate::{BITE, Error, Wire, imap::Key, letter::Person};
use alloc::{
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::fmt::Display;
use io_smtp::{
    coroutine::{SmtpCoroutine, SmtpCoroutineState, SmtpYield},
    rfc3207::starttls::SmtpStartTls,
    rfc5321::{
        ehlo::SmtpEhlo,
        greeting::SmtpGreetingGet,
        quit::SmtpQuit,
        SmtpEhloDomain, SmtpForwardPath, SmtpMailbox, SmtpReversePath,
    },
    sasl::{
        auth_plain::{SmtpAuthPlain, SmtpAuthPlainOptions},
        auth_xoauth2::{SmtpAuthXoauth2, SmtpAuthXoauth2Options},
    },
    message::{SmtpMessageSend, SmtpMessageSendOptions},
};
use secrecy::SecretString;

/// Il nome con cui ci si presenta: il server vede già da dove si chiama, e il nome vero non serve.
const ME: &str = "[127.0.0.1]";

fn me() -> Result<SmtpEhloDomain<'static>, Error> {
    SmtpEhloDomain::try_from(ME).map_err(|_| Error::Strange)
}

async fn run<C: SmtpCoroutine<Yield = SmtpYield>>(wire: &mut impl Wire, mut talk: C) -> Result<C::Return, Error> {
    let mut bite = vec![0; BITE / 4];
    let mut got = None::<usize>;
    loop {
        match talk.resume(got.take().map(|n| &bite[..n])) {
            SmtpCoroutineState::Complete(r) => return Ok(r),
            SmtpCoroutineState::Yielded(SmtpYield::WantsWrite(bytes)) => wire.write(&bytes).await?,
            SmtpCoroutineState::Yielded(SmtpYield::WantsRead) => got = Some(wire.read(&mut bite).await?),
        }
    }
}

/// Ciò che ha detto il server, dal suo numero in poi.
fn said(e: impl Display) -> Error {
    let text = e.to_string();
    match text.find("rejected") {
        Some(at) => Error::Server(text[at + 8..].trim_start_matches([':', ' ']).into()),
        None => Error::Strange,
    }
}

/// I primi passi in chiaro con un server che cifra dopo. Da qui in poi il collegamento va cifrato, e poi si chiama [`send`].
pub async fn before_tls(wire: &mut impl Wire) -> Result<(), Error> {
    run(wire, SmtpGreetingGet::new()).await?.map_err(said)?;
    run(wire, SmtpEhlo::new(me()?)).await?.map_err(said)?;
    run(wire, SmtpStartTls::new()).await?.map_err(said).map(|_| ())
}

/// Spedisce `letter`. `greeted`: il server ha già salutato, in chiaro.
pub async fn send(wire: &mut impl Wire, greeted: bool, user: &str, key: Key<'_>, from: &Person, to: &[&Person], letter: Vec<u8>) -> Result<(), Error> {
    // Un indirizzo sbagliato si scopre prima di disturbare il server.
    let wrong = |p: &Person| Error::Address(p.address.clone());
    let back = SmtpMailbox::try_from(&*from.address).map_err(|_| wrong(from))?;
    let mut paths = Vec::new();
    for p in to {
        paths.push(SmtpForwardPath(SmtpMailbox::try_from(&*p.address).map_err(|_| wrong(p))?));
    }
    if !greeted {
        run(wire, SmtpGreetingGet::new()).await?.map_err(said)?;
    }
    run(wire, SmtpEhlo::new(me()?)).await?.map_err(said)?;
    let refused = |e: Error| if let Error::Server(why) = e { Error::Access(why) } else { e };
    match key {
        Key::Password(p) => {
            let talk = SmtpAuthPlain::new(None::<&str>, user, &SecretString::from(p.to_string()), me()?, SmtpAuthPlainOptions::default());
            run(wire, talk).await?.map_err(|e| refused(said(e)))?;
        }
        Key::Token(t) => {
            let talk = SmtpAuthXoauth2::new(user, &SecretString::from(t.to_string()), me()?, SmtpAuthXoauth2Options::default());
            run(wire, talk).await?.map_err(|e| refused(said(e)))?;
        }
    }
    run(wire, SmtpMessageSend::new(SmtpReversePath::SmtpMailbox(back), paths, letter, SmtpMessageSendOptions::default())).await?.map_err(|e| match said(&e) {
        Error::Strange => Error::Server(String::new()),
        e => e,
    })?;
    // È già partita: se il saluto va male non importa.
    let _ = run(wire, SmtpQuit::new()).await;
    Ok(())
}

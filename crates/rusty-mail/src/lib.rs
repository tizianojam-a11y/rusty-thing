//! Posta elettronica: il lavoro, senza la rete e senza lo schermo.
//!
//! [`Wire`] è il collegamento, cifrato da chi lo apre. Sopra ci stanno le caselle ([`imap`]), l'invio ([`smtp`]) e l'accesso
//! con Microsoft ([`oauth`]). [`letter`] legge e scrive le lettere, [`html`] riduce quelle in HTML a testo con un po' di forma,
//! [`account`] dice a chi ci si collega e come.
//!
//! I protocolli li fanno `io-imap`, `io-smtp` e `mime-rs` (MIT o Apache), che non toccano la rete: qui si portano i byte.
//!
//! Indirizzi, password e lettere sono dell'utente: nessun errore di qui li contiene, tranne ciò che il server ha detto, che
//! si mostra a lui e non va nel registro.

#![no_std]

extern crate alloc;

pub mod account;
pub mod html;
pub mod imap;
pub mod letter;
pub mod oauth;
pub mod smtp;

use alloc::string::String;

/// Che cosa è andato storto.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    /// Il collegamento si è interrotto, o non è mai cominciato.
    Lost,
    /// Il server non accetta nome e password, o il permesso non vale più. Come l'ha detto lui.
    Access(String),
    /// Il server ha detto di no.
    Server(String),
    /// Il server ha detto qualcosa che non si capisce.
    Strange,
    /// Un indirizzo che non può essere giusto.
    Address(String),
}

/// Un collegamento con un server.
#[allow(async_fn_in_trait)]
pub trait Wire {
    /// Aspetta almeno un byte.
    async fn read(&mut self, to: &mut [u8]) -> Result<usize, Error>;
    async fn write(&mut self, from: &[u8]) -> Result<(), Error>;
}

/// Byte letti per volta.
pub(crate) const BITE: usize = 16 * 1024;

//! Home Assistant, senza schermo (sotto-piano H): l'accesso ufficiale ([`login`]), il collegamento dal vivo ([`link`]), la
//! casa come la racconta il server ([`model`]), ciò che si può chiedere a ogni entità ([`control`]) e come si dice ([`words`]).
//!
//! Le API sono quelle documentate su developers.home-assistant.io: `/auth/login_flow`, `/auth/token` e
//! `/api/websocket`. Gli elenchi di aree, dispositivi ed entità sono i comandi `config/*_registry/list` che usa la
//! pagina web di Home Assistant, dal codice del server.

#![no_std]
#![allow(async_fn_in_trait)]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod control;
pub mod link;
pub mod login;
pub mod model;
pub mod words;

pub use rusty_web::json::{self, Json};

/// Perché non si entra, o perché il collegamento è finito.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// La rete o il server non rispondono.
    Net(rusty_web::Error),
    /// Nome utente, password o codice sbagliati.
    Wrong,
    /// Il server non riconosce più questo tablet: bisogna rientrare.
    Denied,
    /// Una risposta che non ci si aspetta, col suo stato HTTP.
    Server(u16),
}

impl From<rusty_web::Error> for Trouble {
    fn from(e: rusty_web::Error) -> Self {
        Trouble::Net(e)
    }
}

#[cfg(test)]
mod tests;

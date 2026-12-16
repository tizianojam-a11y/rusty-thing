//! Internet: una presa TCP verso un nome, per le app con `net = yes` nella loro scheda.
//!
//! I byte viaggiano come sono: chi vuole che nessuno li legga ci mette sopra TLS, vedi `rusty-tls`.

use crate::sys;
use core::{future::poll_fn, task::Poll};
pub use rusty_abi::Error;

/// Una presa aperta. Quando si lascia andare spedisce ciò che resta e saluta.
pub struct Stream(u32);

/// Comincia a collegarsi. Torna subito: se il nome non esiste ([`Error::NotFound`]), se nessuno risponde
/// ([`Error::Refused`]) o se la rete non c'è ([`Error::Gone`]) lo dice la prima lettura o scrittura.
pub fn connect(name: &str, port: u16) -> Result<Stream, Error> {
    sys::connect(name, port).map(Stream)
}

impl Stream {
    /// Ciò che è arrivato: zero byte se per ora non c'è niente. [`Error::Over`]: l'altra parte ha finito.
    pub fn try_read(&mut self, to: &mut [u8]) -> Result<usize, Error> {
        sys::recv(self.0, to)
    }

    /// Quanti byte ha preso: zero se la rete non sta dietro.
    pub fn try_write(&mut self, from: &[u8]) -> Result<usize, Error> {
        sys::send(self.0, from)
    }

    /// Aspetta almeno un byte.
    pub async fn read(&mut self, to: &mut [u8]) -> Result<usize, Error> {
        poll_fn(|_| match self.try_read(to) {
            Ok(0) => Poll::Pending,
            r => Poll::Ready(r),
        })
        .await
    }

    pub async fn write_all(&mut self, mut from: &[u8]) -> Result<(), Error> {
        while !from.is_empty() {
            let n = poll_fn(|_| match self.try_write(from) {
                Ok(0) => Poll::Pending,
                r => Poll::Ready(r),
            })
            .await?;
            from = &from[n..];
        }
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        sys::hang_up(self.0);
    }
}

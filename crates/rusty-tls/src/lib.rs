//! Collegamenti cifrati per le app.
//!
//! [`Session`] è il protocollo senza la rete: byte cifrati da una parte, in chiaro dall'altra. [`Stream`] lo mette sopra una
//! presa di [`rusty_sdk::net`]. Chi c'è dall'altra parte lo garantisce la catena di certificati fino a una delle radici di
//! Mozilla: se non torna, non si collega, e non c'è modo di dire "fa niente".

#![no_std]

extern crate alloc;

use alloc::{string::ToString, sync::Arc, vec::Vec};
use core::{fmt, future::poll_fn, task::Poll, time::Duration};
pub use rustls;
use rustls::{
    CipherSuite, ClientConfig, NamedGroup, RootCertStore,
    client::{Resumption, UnbufferedClientConnection},
    crypto::CryptoProvider,
    pki_types::{ServerName, UnixTime},
    time_provider::TimeProvider,
    unbuffered::ConnectionState,
};
use rustls_rustcrypto as rc;
use rusty_sdk::{files::breathe, net};

/// Il generatore del sistema, per chi lo chiede a `getrandom`.
#[cfg(target_os = "none")]
#[unsafe(no_mangle)]
// SAFETY: è la firma che vuole `getrandom` col ripiego "custom", scelto in `apps/.cargo/config.toml`.
unsafe extern "Rust" fn __getrandom_v03_custom(dest: *mut u8, len: usize) -> Result<(), getrandom::Error> {
    // SAFETY: `getrandom` dà memoria sua, lunga `len`; si azzera prima di prenderne un riferimento.
    let to = unsafe {
        dest.write_bytes(0, len);
        core::slice::from_raw_parts_mut(dest, len)
    };
    rusty_sdk::random(to);
    Ok(())
}

#[derive(Debug)]
pub enum Error {
    /// La presa di rete.
    Net(net::Error),
    /// L'altra parte non è chi dice di essere, o parla in un modo che non torna.
    Tls(rustls::Error),
    /// Non si sa ancora che ore sono: senza, i certificati non si possono controllare.
    NoClock,
    /// Un nome che non si può scrivere in un certificato.
    Name,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Net(e) => write!(f, "rete: {e:?}"),
            Error::Tls(e) => write!(f, "cifratura: {e}"),
            Error::NoClock => f.write_str("manca l'ora"),
            Error::Name => f.write_str("nome sbagliato"),
        }
    }
}

impl From<net::Error> for Error {
    fn from(e: net::Error) -> Self {
        Error::Net(e)
    }
}

impl From<rustls::Error> for Error {
    fn from(e: rustls::Error) -> Self {
        Error::Tls(e)
    }
}

#[derive(Debug)]
struct Clock;

impl TimeProvider for Clock {
    fn current_time(&self) -> Option<UnixTime> {
        rusty_sdk::clock().and_then(|t| u64::try_from(t).ok()).map(|t| UnixTime::since_unix_epoch(Duration::from_micros(t)))
    }
}

/// Le scelte del collegamento, uguali per tutti. P-256 per primo: i server di Microsoft non accettano altro. ChaCha20 prima
/// di AES: un'app non ha le istruzioni AES, e così va più veloce.
fn provider() -> CryptoProvider {
    let mut p = rc::provider();
    p.kx_groups.sort_by_key(|k| k.name() != NamedGroup::secp256r1);
    p.cipher_suites.sort_by_key(|s| {
        !matches!(
            s.suite(),
            CipherSuite::TLS13_CHACHA20_POLY1305_SHA256 | CipherSuite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256 | CipherSuite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256
        )
    });
    p
}

/// Di chi ci si fida. Farla costa memoria e un po' di tempo: se ne fa una e si tiene.
#[derive(Clone)]
pub struct Trust(Arc<ClientConfig>);

impl Trust {
    /// Le autorità di cui si fida Firefox.
    pub fn web() -> Self {
        Self::only(RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() })
    }

    pub fn only(roots: RootCertStore) -> Self {
        let mut config = ClientConfig::builder_with_details(Arc::new(provider()), Arc::new(Clock))
            .with_safe_default_protocol_versions()
            .expect("le cifrature che abbiamo bastano a entrambe le versioni")
            .with_root_certificates(roots)
            .with_no_client_auth();
        config.resumption = Resumption::disabled();
        Self(Arc::new(config))
    }
}

/// Il protocollo, senza la rete.
pub struct Session {
    tls: UnbufferedClientConnection,
    /// Cifrati, arrivati e non ancora letti: un pezzo di TLS si capisce solo intero, e può essere di 16 KB.
    arrived: Vec<u8>,
    /// Cifrati, da spedire.
    leaving: Vec<u8>,
    /// In chiaro, per chi legge, dal `seen` in poi.
    plain: Vec<u8>,
    seen: usize,
    ready: bool,
    over: bool,
}

/// Byte che TLS aggiunge al massimo a un pezzo, con margine.
const EXTRA: usize = 256;
/// Byte in chiaro per pezzo.
const RECORD: usize = 16 * 1024;

impl Session {
    pub fn new(trust: &Trust, host: &str) -> Result<Self, Error> {
        rusty_sdk::clock().ok_or(Error::NoClock)?;
        let name = ServerName::try_from(host.to_string()).map_err(|_| Error::Name)?;
        let tls = UnbufferedClientConnection::new(trust.0.clone(), name)?;
        Ok(Self { tls, arrived: Vec::new(), leaving: Vec::new(), plain: Vec::new(), seen: 0, ready: false, over: false })
    }

    /// Byte arrivati dalla rete.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.arrived.extend_from_slice(bytes);
    }

    /// Byte da spedire. Quelli spediti si tolgono con [`Session::sent`].
    pub fn leaving(&self) -> &[u8] {
        &self.leaving
    }

    pub fn sent(&mut self, n: usize) {
        self.leaving.drain(..n);
    }

    /// Il saluto è finito: si può scrivere.
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// L'altra parte ha chiuso, e lo ha detto: ciò che si è letto è tutto.
    pub fn over(&self) -> bool {
        self.over
    }

    /// Un passo del protocollo. Dice se conviene farne subito un altro; se no, servono byte dalla rete o c'è da spedire.
    pub fn step(&mut self) -> Result<bool, Error> {
        let status = self.tls.process_tls_records(&mut self.arrived);
        let mut discard = status.discard;
        let again = match status.state? {
            ConnectionState::ReadTraffic(mut t) => {
                if self.seen > 0 {
                    self.plain.drain(..self.seen);
                    self.seen = 0;
                }
                while let Some(record) = t.next_record() {
                    let record = record?;
                    discard += record.discard;
                    self.plain.extend_from_slice(record.payload);
                }
                true
            }
            ConnectionState::EncodeTlsData(mut t) => {
                let at = self.leaving.len();
                self.leaving.resize(at + RECORD + EXTRA, 0);
                let n = t.encode(&mut self.leaving[at..]).map_err(|e| rustls::Error::General(e.to_string()))?;
                self.leaving.truncate(at + n);
                true
            }
            ConnectionState::TransmitTlsData(t) => {
                // Ciò che c'è da spedire aspetta in `leaving`, e parte prima di ogni altra cosa.
                t.done();
                true
            }
            ConnectionState::WriteTraffic(_) => {
                self.ready = true;
                false
            }
            ConnectionState::PeerClosed | ConnectionState::Closed => {
                self.over = true;
                false
            }
            _ => false,
        };
        self.arrived.drain(..discard);
        Ok(again)
    }

    /// Cifra `from`, da spedire. Vale solo quando si è [`ready`](Session::ready).
    pub fn write(&mut self, from: &[u8]) -> Result<(), Error> {
        for piece in from.chunks(RECORD) {
            loop {
                let status = self.tls.process_tls_records(&mut self.arrived);
                let discard = status.discard;
                let done = if let ConnectionState::WriteTraffic(mut t) = status.state? {
                    let at = self.leaving.len();
                    self.leaving.resize(at + piece.len() + EXTRA, 0);
                    let n = t.encrypt(piece, &mut self.leaving[at..]).map_err(|e| rustls::Error::General(e.to_string()))?;
                    self.leaving.truncate(at + n);
                    true
                } else {
                    false
                };
                self.arrived.drain(..discard);
                if done {
                    break;
                }
                // Prima c'è qualcosa da leggere.
                if !self.step()? && !self.ready || self.over {
                    return Err(Error::Net(net::Error::Over));
                }
            }
        }
        Ok(())
    }

    /// Ciò che è arrivato, in chiaro.
    pub fn read(&mut self, to: &mut [u8]) -> usize {
        let n = to.len().min(self.plain.len() - self.seen);
        to[..n].copy_from_slice(&self.plain[self.seen..][..n]);
        self.seen += n;
        if self.seen == self.plain.len() {
            (self.plain, self.seen) = (core::mem::take(&mut self.plain), 0);
            self.plain.clear();
        }
        n
    }

    /// Versione e cifratura, per il registro.
    pub fn kind(&self) -> (Option<rustls::ProtocolVersion>, Option<CipherSuite>) {
        (self.tls.protocol_version(), self.tls.negotiated_cipher_suite().map(|s| s.suite()))
    }
}

/// Un collegamento cifrato.
pub struct Stream {
    net: net::Stream,
    tls: Session,
    buffer: Vec<u8>,
}

/// Quanto si aspetta l'ora.
const CLOCK_TIME: u64 = 15_000_000;

/// Byte chiesti alla rete per volta: un pezzo di TLS.
const BITE: usize = 16 * 1024;

impl Stream {
    pub async fn connect(trust: &Trust, host: &str, port: u16) -> Result<Self, Error> {
        Self::over(trust, host, net::connect(host, port)?).await
    }

    /// Cifra una presa già aperta, per i server che lo fanno solo dopo due parole in chiaro (`STARTTLS`).
    pub async fn over(trust: &Trust, host: &str, mut net: net::Stream) -> Result<Self, Error> {
        // L'ora arriva poco dopo la rete. Intanto la presa dice se la rete manca: senza, "che ore sono" non è il guaio vero.
        let deadline = rusty_sdk::now() + CLOCK_TIME;
        poll_fn(|_| match net.try_write(&[]) {
            Err(e) => Poll::Ready(Err(Error::Net(e))),
            Ok(_) if rusty_sdk::clock().is_some() || rusty_sdk::now() >= deadline => Poll::Ready(Ok(())),
            Ok(_) => Poll::Pending,
        })
        .await?;
        let mut s = Self { net, tls: Session::new(trust, host)?, buffer: alloc::vec![0; BITE] };
        while !s.tls.ready() {
            s.turn().await?;
        }
        Ok(s)
    }

    /// Spedisce ciò che c'è, e fa avanzare il protocollo finché non serve altro dalla rete; allora aspetta.
    async fn turn(&mut self) -> Result<(), Error> {
        let before = (self.tls.ready, self.tls.plain.len() - self.tls.seen);
        while self.tls.step()? {
            // Nell'apertura ogni passo può essere una firma da controllare: in mezzo l'app guarda le dita. Dopo sono solo
            // byte da decifrare (16 KB in ~2 ms): cedere il turno a ogni boccone faceva aspettare il prossimo giro dell'app,
            // e il lettore di YouTube, che gira ogni ~70 ms, scaricava a 60 KB/s (2026-12-20).
            if !self.tls.ready {
                breathe().await;
            }
        }
        self.flush().await?;
        if self.tls.over || before != (self.tls.ready, self.tls.plain.len() - self.tls.seen) {
            return Ok(());
        }
        let n = self.net.read(&mut self.buffer).await?;
        self.tls.feed(&self.buffer[..n]);
        Ok(())
    }

    async fn flush(&mut self) -> Result<(), Error> {
        self.net.write_all(self.tls.leaving()).await?;
        self.tls.leaving.clear();
        Ok(())
    }

    /// Aspetta almeno un byte. [`net::Error::Over`]: l'altra parte ha finito, e lo ha detto. Se la presa si chiude senza
    /// dirlo è [`net::Error::Gone`]: qualcuno può aver tagliato.
    pub async fn read(&mut self, to: &mut [u8]) -> Result<usize, Error> {
        loop {
            let n = self.tls.read(to);
            if n > 0 || to.is_empty() {
                return Ok(n);
            }
            if self.tls.over {
                return Err(Error::Net(net::Error::Over));
            }
            match self.turn().await {
                Err(Error::Net(net::Error::Over)) => return Err(Error::Net(net::Error::Gone)),
                r => r?,
            }
        }
    }

    pub async fn write_all(&mut self, from: &[u8]) -> Result<(), Error> {
        self.tls.write(from)?;
        self.flush().await
    }

    pub fn kind(&self) -> (Option<rustls::ProtocolVersion>, Option<CipherSuite>) {
        self.tls.kind()
    }
}

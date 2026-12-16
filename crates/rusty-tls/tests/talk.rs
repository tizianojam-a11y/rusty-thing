//! Contro un server vero, quello di rustls, con certificati fatti per la prova e scritti qui accanto. Le chiavi in `data/`
//! non proteggono niente.

use rustls::{
    RootCertStore, ServerConfig, ServerConnection,
    pki_types::{CertificateDer, PrivateKeyDer},
};
use rusty_tls::{Error, Session, Trust, rustls};
use rusty_sdk::{App, abi::Input, pc};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, atomic::{AtomicU16, Ordering}},
    thread,
};

fn trust() -> Trust {
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(&include_bytes!("data/root.der")[..])).unwrap();
    Trust::only(roots)
}

fn server(versions: &[&'static rustls::SupportedProtocolVersion]) -> Arc<ServerConfig> {
    let key = PrivateKeyDer::try_from(&include_bytes!("data/server.key.der")[..]).unwrap();
    let config = ServerConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider())).with_protocol_versions(versions).unwrap();
    Arc::new(config.with_no_client_auth().with_single_cert(vec![CertificateDer::from(&include_bytes!("data/server.der")[..])], key).unwrap())
}

/// Porta i byte da una parte all'altra, pochi per volta.
fn shake(session: &mut Session, server: &mut ServerConnection) -> Result<Vec<u8>, Error> {
    let mut heard = Vec::new();
    for _ in 0..20_000 {
        while session.step()? {}
        let n = server.read_tls(&mut &session.leaving()[..session.leaving().len().min(700)]).unwrap();
        session.sent(n);
        server.process_new_packets().unwrap();
        let mut some = [0; 4096];
        while let Ok(n @ 1..) = server.reader().read(&mut some) {
            heard.extend_from_slice(&some[..n]);
        }
        let mut out = Vec::new();
        while server.wants_write() {
            server.write_tls(&mut out).unwrap();
        }
        for piece in out.chunks(501) {
            session.feed(piece);
            while session.step()? {}
        }
        if n == 0 && out.is_empty() {
            break;
        }
    }
    Ok(heard)
}

#[test]
fn both_versions_carry_everything() {
    for version in [&rustls::version::TLS13, &rustls::version::TLS12] {
        let mut s = ServerConnection::new(server(&[version])).unwrap();
        let mut c = Session::new(&trust(), "posta.prova").unwrap();
        shake(&mut c, &mut s).unwrap();
        assert!(c.ready());
        assert_eq!(c.kind().0, Some(version.version));
        let long: Vec<u8> = (0..70_000u32).map(|i| (i * 7 % 253) as u8).collect();
        c.write(&long).unwrap();
        assert_eq!(shake(&mut c, &mut s).unwrap(), long);
        s.writer().write_all(&long[..60_000]).unwrap();
        s.send_close_notify();
        shake(&mut c, &mut s).unwrap();
        let (mut back, mut some) = (Vec::new(), [0; 333]);
        while let n @ 1.. = c.read(&mut some) {
            back.extend_from_slice(&some[..n]);
        }
        assert!(back == long[..60_000]);
        assert!(c.over());
    }
}

#[test]
fn nobody_can_pretend() {
    // Il nome è di un altro.
    let mut s = ServerConnection::new(server(&[&rustls::version::TLS13])).unwrap();
    let mut c = Session::new(&trust(), "banca.prova").unwrap();
    assert!(matches!(shake(&mut c, &mut s), Err(Error::Tls(rustls::Error::InvalidCertificate(_)))));
    // L'autorità non è tra quelle di cui ci si fida.
    let mut s = ServerConnection::new(server(&[&rustls::version::TLS12])).unwrap();
    let mut c = Session::new(&Trust::web(), "posta.prova").unwrap();
    assert!(matches!(shake(&mut c, &mut s), Err(Error::Tls(rustls::Error::InvalidCertificate(_)))));
    assert!(matches!(Session::new(&trust(), "non va bene"), Err(Error::Name)));
}

struct Fake;
impl pc::Board for Fake {
    fn show(&mut self, _: &[u16]) -> bool {
        true
    }
    fn input(&mut self) -> Input {
        Input::default()
    }
}

static PORT: AtomicU16 = AtomicU16::new(0);

fn main(_: App) {
    rusty_sdk::files::wait(async {
        let net = rusty_sdk::net::connect("127.0.0.1", PORT.load(Ordering::Relaxed)).unwrap();
        let mut s = rusty_tls::Stream::over(&trust(), "posta.prova", net).await.unwrap();
        s.write_all(b"ciao!").await.unwrap();
        let mut back = [0; 20];
        assert_eq!((s.read(&mut back).await.unwrap(), &back[..5]), (5, &b"ciao!"[..]));
        assert!(matches!(s.read(&mut back).await, Err(Error::Net(rusty_sdk::net::Error::Gone))));
        let mut nobody = rusty_sdk::net::connect("127.0.0.1", 1).unwrap();
        assert_eq!(nobody.read(&mut back).await, Err(rusty_sdk::net::Error::Refused));
    });
}

#[test]
fn over_a_real_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    PORT.store(listener.local_addr().unwrap().port(), Ordering::Relaxed);
    let there = thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        let mut tls = rustls::StreamOwned::new(ServerConnection::new(server(&[&rustls::version::TLS13])).unwrap(), tcp);
        let mut line = [0; 5];
        tls.read_exact(&mut line).unwrap();
        tls.write_all(&line).unwrap();
        // Chiude senza salutare.
    });
    assert_eq!(pc::run(main, false, Box::new(Fake)), 0);
    there.join().unwrap();
}

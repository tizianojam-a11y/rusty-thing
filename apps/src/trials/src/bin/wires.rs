//! La rete, dalla scheda: numeri a caso, ora, cassaforte, prese che non vanno, e un saluto cifrato con due server di posta.
//! Non entra in nessun account: dei server guarda solo la prima riga.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::{string::String, vec};
use rusty_sdk::{
    App,
    files::{self, breathe},
    log,
    net::{self, Error},
    now, wait_until,
};
use rusty_tls::{Stream, Trust};

rusty_sdk::app!(main);

async fn greet(trust: &Trust, host: &str) -> Result<String, rusty_tls::Error> {
    let t = now();
    let mut s = Stream::connect(trust, host, 993).await?;
    let up = now();
    let mut line = [0; 200];
    let n = s.read(&mut line).await?;
    log!("wires: {host}, {:?}, saluto TLS in {} ms, prima riga dopo altri {} ms", s.kind(), (up - t) / 1000, (now() - up) / 1000);
    Ok(String::from_utf8_lossy(&line[..n.min(4)]).into_owned())
}

/// Quanto corre: un pezzo di dati da un server fatto per misurare.
async fn fast(trust: &Trust) -> Result<(), rusty_tls::Error> {
    let mut s = Stream::connect(trust, "speed.cloudflare.com", 443).await?;
    s.write_all(b"GET /__down?bytes=4000000 HTTP/1.1\r\nHost: speed.cloudflare.com\r\nUser-Agent: app\r\nConnection: close\r\n\r\n").await?;
    let (mut room, mut all, mut from) = (vec![0; 16 * 1024], 0, now());
    while all < 4_000_000 {
        let n = s.read(&mut room).await?;
        if all == 0 {
            from = now();
        }
        all += n;
        breathe().await;
    }
    let us = now() - from;
    log!("wires: {:?}, {} KB in {} ms, {} KB/s", s.kind().1, all / 1024, us / 1000, all as u64 * 1_000_000 / 1024 / us);
    Ok(())
}

async fn refused(host: &str, port: u16) -> Result<usize, Error> {
    net::connect(host, port)?.read(&mut [0; 8]).await
}

fn main(_: App) {
    let mut dice = [[0u8; 300]; 2];
    let t = now();
    dice.iter_mut().for_each(|d| rusty_sdk::random(d));
    let ones = dice.iter().flatten().map(|b| b.count_ones()).sum::<u32>();
    log!("wires: 600 byte a caso in {} us, {ones} bit accesi su 4800, diversi {}", now() - t, dice[0] != dice[1]);
    // La cassaforte: ciò che c'è resta tra un'apertura e l'altra.
    let mut room = [0; 4000];
    let t = now();
    let was = rusty_sdk::kept(&mut room).map(|n| room[..n].iter().all(|b| *b == 0x5A) && n == 3000);
    let read = now() - t;
    let t = now();
    let kept = if was.is_some() { rusty_sdk::keep(&[]) } else { rusty_sdk::keep(&[0x5A; 3000]) };
    log!("wires: cassaforte, prima {was:?} in {read} us, poi {kept:?} in {} us", now() - t);
    // L'ora arriva qualche secondo dopo essere entrati in rete.
    let patience = now() + 25_000_000;
    while rusty_sdk::clock().is_none() && now() < patience {
        wait_until(now() + 200_000);
    }
    let Some(clock) = rusty_sdk::clock() else {
        log!("wires: senza rete, {:?}", files::wait(refused("imap.gmail.com", 993)));
        return;
    };
    log!("wires: ora {}", clock / 1_000_000);
    log!("wires: nome inventato {:?}, porta chiusa {:?}", files::wait(refused("non-esiste.invalid", 80)), files::wait(refused("127.0.0.1", 9)));
    let t = now();
    let trust = Trust::web();
    log!("wires: autorità pronte in {} us", now() - t);
    for host in ["imap.gmail.com", "outlook.office365.com"] {
        let got = files::wait(greet(&trust, host));
        log!("wires: {host} dice {got:?}");
    }
    log!("wires: corsa {:?}", files::wait(fast(&trust)));
}

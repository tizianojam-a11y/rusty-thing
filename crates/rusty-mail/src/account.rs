//! A chi ci si collega, e con quali credenziali.

use alloc::{string::String, vec::Vec};
use core::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Google,
    Microsoft,
    /// Un server qualunque, con nome e password.
    Other,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Secret {
    Password(String),
    /// L'app registrata presso Microsoft, e il permesso che l'utente le ha dato. Si cambia a ogni uso: vale sempre l'ultimo.
    Permit { client: String, refresh: String },
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Secret::Password(_) => "Password(…)",
            Secret::Permit { .. } => "Permit(…)",
        })
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Server {
    pub host: String,
    pub port: u16,
    /// Si comincia in chiaro e si cifra dopo due parole, invece che da subito.
    pub later: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Account {
    pub kind: Kind,
    pub address: String,
    /// Come ci si firma; può essere vuoto.
    pub name: String,
    pub secret: Secret,
    pub imap: Server,
    pub smtp: Server,
}

/// I domini delle caselle gratuite di Microsoft, senza il paese.
const MICROSOFT: [&str; 4] = ["outlook.", "hotmail.", "live.", "msn."];

impl Kind {
    /// Di chi è un indirizzo.
    pub fn of(address: &str) -> Self {
        let domain = address.rsplit('@').next().unwrap_or_default().to_ascii_lowercase();
        match &*domain {
            "gmail.com" | "googlemail.com" => Kind::Google,
            d if MICROSOFT.iter().any(|m| d.starts_with(m)) => Kind::Microsoft,
            _ => Kind::Other,
        }
    }

    /// I suoi server: ricevere, spedire. Per un dominio sconosciuto sono quelli più probabili.
    pub fn servers(self, address: &str) -> (Server, Server) {
        let s = |host: &str, port, later| Server { host: host.into(), port, later };
        match self {
            Kind::Google => (s("imap.gmail.com", 993, false), s("smtp.gmail.com", 465, false)),
            Kind::Microsoft => (s("outlook.office365.com", 993, false), s("smtp-mail.outlook.com", 587, true)),
            Kind::Other => {
                let domain = address.rsplit('@').next().unwrap_or_default();
                (s(&alloc::format!("imap.{domain}"), 993, false), s(&alloc::format!("smtp.{domain}"), 465, false))
            }
        }
    }
}

/// Se può essere un indirizzo: qualcosa, una chiocciola, un dominio con un punto.
pub fn plausible(address: &str) -> bool {
    let mut parts = address.split('@');
    let (Some(user), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else { return false };
    let fine = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_graphic() && !"<>(),;:\"\\[]".contains(c));
    fine(user) && fine(domain) && domain.contains('.') && domain.split('.').all(|p| !p.is_empty())
}

/// Cresce se cambia ciò che segue.
const VERSION: u8 = 1;

/// Ciò che l'app affida al sistema: gli account, uno dopo l'altro.
pub fn pack(accounts: &[Account]) -> Vec<u8> {
    let mut b = Vec::from([VERSION, accounts.len() as u8]);
    let text = |b: &mut Vec<u8>, s: &str| {
        b.extend_from_slice(&(s.len() as u16).to_le_bytes());
        b.extend_from_slice(s.as_bytes());
    };
    for a in accounts {
        b.push(a.kind as u8);
        text(&mut b, &a.address);
        text(&mut b, &a.name);
        match &a.secret {
            Secret::Password(p) => {
                b.push(0);
                text(&mut b, p);
            }
            Secret::Permit { client, refresh } => {
                b.push(1);
                text(&mut b, client);
                text(&mut b, refresh);
            }
        }
        for s in [&a.imap, &a.smtp] {
            text(&mut b, &s.host);
            b.extend_from_slice(&s.port.to_le_bytes());
            b.push(s.later as u8);
        }
    }
    b
}

pub fn unpack(mut b: &[u8]) -> Option<Vec<Account>> {
    fn byte(b: &mut &[u8]) -> Option<u8> {
        b.split_off_first().copied()
    }
    fn short(b: &mut &[u8]) -> Option<u16> {
        Some(u16::from_le_bytes([byte(b)?, byte(b)?]))
    }
    fn text(b: &mut &[u8]) -> Option<String> {
        let n = short(b)? as usize;
        Some(core::str::from_utf8(b.split_off(..n)?).ok()?.into())
    }
    let b = &mut b;
    if byte(b)? != VERSION {
        return None;
    }
    let count = byte(b)?;
    let mut all = Vec::new();
    for _ in 0..count {
        let kind = match byte(b)? {
            0 => Kind::Google,
            1 => Kind::Microsoft,
            _ => Kind::Other,
        };
        let (address, name) = (text(b)?, text(b)?);
        let secret = match byte(b)? {
            0 => Secret::Password(text(b)?),
            _ => Secret::Permit { client: text(b)?, refresh: text(b)? },
        };
        let mut server = || Some(Server { host: text(b)?, port: short(b)?, later: byte(b)? != 0 });
        let (imap, smtp) = (server()?, server()?);
        all.push(Account { kind, address, name, secret, imap, smtp });
    }
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_is_who() {
        assert_eq!(Kind::of("a@GMAIL.com"), Kind::Google);
        for a in ["a@hotmail.it", "a@outlook.com", "a@live.com", "a@msn.com"] {
            assert_eq!(Kind::of(a), Kind::Microsoft);
        }
        assert_eq!(Kind::of("a@outlook-finto.example"), Kind::Other);
        assert!(plausible("nome.cognome+x@posta.example"));
        for a in ["", "a", "a@", "@b.c", "a@b", "a b@c.d", "a@b..c", "a@b@c.d", "<a@b.c>"] {
            assert!(!plausible(a), "{a}");
        }
    }

    #[test]
    fn accounts_come_back() {
        let make = |kind: Kind, address: &str, secret| {
            let (imap, smtp) = kind.servers(address);
            Account { kind, address: address.into(), name: "Pié".into(), secret, imap, smtp }
        };
        let all = [
            make(Kind::Google, "a@gmail.com", Secret::Password("abcd".into())),
            make(Kind::Microsoft, "b@hotmail.com", Secret::Permit { client: "c".into(), refresh: "r".repeat(1500) }),
            make(Kind::Other, "c@posta.example", Secret::Password(String::new())),
        ];
        let b = pack(&all);
        assert_eq!(unpack(&b).unwrap(), all);
        assert!(b.len() < 3968, "{}", b.len());
        for n in 0..b.len() {
            assert!(unpack(&b[..n]).is_none());
        }
        assert!(!alloc::format!("{all:?}").contains("abcd"));
    }
}

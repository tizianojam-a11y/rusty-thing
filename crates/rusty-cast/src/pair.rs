//! L'abbinamento di un ricevitore al tablet, una volta sola: da lì la chiave dei sigilli è la stessa a ogni accensione.
//!
//! Scambio di chiavi X25519 (RFC 7748) con un impegno, come ZRTP (RFC 6189) e il confronto numerico del Bluetooth:
//!
//! 1. il ricevitore manda l'impronta della sua chiave pubblica ([`COMMIT`]), non la chiave;
//! 2. il tablet risponde con la sua chiave pubblica ([`OFFER`]);
//! 3. il ricevitore manda la sua ([`REVEAL`]); il tablet controlla che sia quella dell'impronta.
//!
//! Tutti e due mostrano lo stesso codice di 4 cifre, ricavato dalle due chiavi pubbliche; la persona lo confronta e
//! tocca "Abbina", e il tablet risponde con [`ACCEPT`] (e una prova che ha la chiave) o con [`REFUSE`].
//!
//! Chi ascolta la rete vede solo chiavi pubbliche: la chiave comune non si ricava. Chi si mette in mezzo deve scegliere
//! le sue chiavi prima di vedere quelle che decidono il codice (l'impronta lo obbliga, da tutte e due le parti): i due
//! codici coincidono per caso una volta su 10.000, e la persona vede che non coincidono.

use sha2::{Digest, Sha256};
use x25519_dalek::{X25519_BASEPOINT_BYTES, x25519};

/// La versione del protocollo, dopo la sigla di ogni messaggio.
pub const VERSION: u8 = 1;
pub const COMMIT: &[u8; 4] = b"RCSC";
pub const OFFER: &[u8; 4] = b"RCSY";
pub const REVEAL: &[u8; 4] = b"RCSR";
pub const ACCEPT: &[u8; 4] = b"RCSK";
pub const REFUSE: &[u8; 4] = b"RCSN";
/// Il messaggio più lungo: sigla, versione, 32 byte.
pub const LONGEST: usize = 37;
/// Un abbinamento lasciato a metà si dimentica dopo tanto: il tempo di guardare i due codici.
pub const PATIENCE_US: u64 = 60_000_000;

fn hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    parts.iter().for_each(|p| h.update(p));
    h.finalize().into()
}

/// La chiave pubblica di un segreto di 32 byte a caso.
pub fn public(secret: &[u8; 32]) -> [u8; 32] {
    x25519(*secret, X25519_BASEPOINT_BYTES)
}

/// L'impronta che impegna il ricevitore alla sua chiave pubblica.
pub fn commitment(asker: &[u8; 32]) -> [u8; 32] {
    hash(&[b"rusty-cast 1 impegno", asker])
}

/// Il codice da confrontare, da 0 a 9999.
pub fn code(asker: &[u8; 32], tablet: &[u8; 32]) -> u16 {
    let h = hash(&[b"rusty-cast 1 codice", asker, tablet]);
    (u32::from_be_bytes([h[0], h[1], h[2], h[3]]) % 10_000) as u16
}

/// La chiave dei sigilli. Niente se l'altra chiave pubblica è uno dei punti deboli che danno sempre zero (RFC 7748, 6.1).
pub fn key(secret: &[u8; 32], asker: &[u8; 32], tablet: &[u8; 32], other: &[u8; 32]) -> Option<[u8; 32]> {
    let shared = x25519(*secret, *other);
    if shared.iter().all(|&b| b == 0) {
        return None;
    }
    Some(hash(&[b"rusty-cast 1 chiave", &shared, asker, tablet]))
}

/// La prova, nell'[`ACCEPT`], che il tablet ha la stessa chiave.
pub fn proof(key: &[u8; 32]) -> [u8; 16] {
    let h = hash(&[b"rusty-cast 1 accettato", key]);
    h[..16].try_into().expect("16 di 32")
}

/// La chiave dei sigilli di un'accensione: dall'abbinamento e da un sale a caso, nuovo a ogni accensione, che il
/// tablet manda in chiaro nel saluto. Il numero usato una volta dei sigilli (flusso e indice) nasce a caso a ogni
/// accensione: con la stessa chiave per sempre, prima o poi due accensioni lo ripeterebbero, e GCM non lo regge.
pub fn session(key: &[u8; 32], salt: &[u8; 16]) -> [u8; 32] {
    hash(&[b"rusty-cast 1 sessione", key, salt])
}

/// Un messaggio: sigla, versione, contenuto. Ritorna i byte scritti in `out`.
pub fn message(tag: &[u8; 4], body: &[u8], out: &mut [u8; LONGEST]) -> usize {
    out[..4].copy_from_slice(tag);
    out[4] = VERSION;
    out[5..5 + body.len()].copy_from_slice(body);
    5 + body.len()
}

/// Il contenuto di un messaggio con questa sigla e questa lunghezza, o niente.
pub fn read<'a>(tag: &[u8; 4], len: usize, data: &'a [u8]) -> Option<&'a [u8]> {
    (data.len() == 5 + len && data[..4] == *tag && data[4] == VERSION).then(|| &data[5..])
}

fn array(b: &[u8]) -> [u8; 32] {
    b.try_into().expect("32 byte")
}

/// Il ricevitore che chiede di abbinarsi.
pub struct Asker {
    secret: [u8; 32],
    public: [u8; 32],
    /// Dopo l'[`OFFER`]: il codice e la chiave.
    agreed: Option<(u16, [u8; 32])>,
}

/// Che cosa è successo con un messaggio arrivato.
#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    Nothing,
    /// Il codice da mostrare: ora tocca alla persona, sul tablet.
    Code(u16),
    /// Il tablet ha detto di sì: la chiave da tenere.
    Paired([u8; 32]),
    Refused,
}

impl Asker {
    /// `secret`: 32 byte a caso, nuovi a ogni abbinamento.
    pub fn new(secret: [u8; 32]) -> Self {
        Asker { public: public(&secret), secret, agreed: None }
    }

    /// Che cosa mandare (e rimandare, finché non arriva risposta): l'impronta, poi la chiave pubblica.
    pub fn next(&self, out: &mut [u8; LONGEST]) -> usize {
        match self.agreed {
            None => message(COMMIT, &commitment(&self.public), out),
            Some(_) => message(REVEAL, &self.public, out),
        }
    }

    pub fn hear(&mut self, data: &[u8]) -> Heard {
        if let Some(b) = read(OFFER, 32, data) {
            if self.agreed.is_some() {
                return Heard::Nothing;
            }
            let tablet = array(b);
            let Some(key) = key(&self.secret, &self.public, &tablet, &tablet) else { return Heard::Nothing };
            let code = code(&self.public, &tablet);
            self.agreed = Some((code, key));
            return Heard::Code(code);
        }
        match self.agreed {
            Some((_, key)) if read(ACCEPT, 16, data) == Some(&proof(&key)[..]) => Heard::Paired(key),
            Some(_) if read(REFUSE, 0, data).is_some() => Heard::Refused,
            _ => Heard::Nothing,
        }
    }
}

/// Il tablet che risponde a un ricevitore. Uno alla volta.
pub struct Answer {
    commitment: [u8; 32],
    secret: [u8; 32],
    public: [u8; 32],
    /// Dopo il [`REVEAL`] giusto: il codice e la chiave.
    pub agreed: Option<(u16, [u8; 32])>,
}

impl Answer {
    /// All'[`COMMIT`] di un ricevitore; `secret`: 32 byte a caso. Niente se il messaggio non è un impegno.
    pub fn new(data: &[u8], secret: [u8; 32]) -> Option<Self> {
        let c = read(COMMIT, 32, data)?;
        Some(Answer { commitment: array(c), public: public(&secret), secret, agreed: None })
    }

    /// Lo stesso ricevitore che rimanda l'impronta (la risposta si era persa)?
    pub fn same(&self, data: &[u8]) -> bool {
        read(COMMIT, 32, data) == Some(&self.commitment[..])
    }

    /// La risposta all'impronta: la chiave pubblica del tablet.
    pub fn offer(&self, out: &mut [u8; LONGEST]) -> usize {
        message(OFFER, &self.public, out)
    }

    /// Alla chiave pubblica del ricevitore: il codice da mostrare, la prima volta che arriva giusta.
    pub fn hear(&mut self, data: &[u8]) -> Option<u16> {
        let b = read(REVEAL, 32, data)?;
        let asker = array(b);
        if self.agreed.is_some() || commitment(&asker) != self.commitment {
            return None;
        }
        let key = key(&self.secret, &asker, &self.public, &asker)?;
        let code = code(&asker, &self.public);
        self.agreed = Some((code, key));
        Some(code)
    }

    /// La risposta della persona.
    pub fn verdict(&self, yes: bool, out: &mut [u8; LONGEST]) -> usize {
        match (yes, self.agreed) {
            (true, Some((_, key))) => message(ACCEPT, &proof(&key), out),
            _ => message(REFUSE, &[], out),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 7748, 6.1: le chiavi di Alice e Bob e il segreto comune.
    #[test]
    fn il_vettore_della_rfc() {
        let hex = |s: &str| -> [u8; 32] { core::array::from_fn(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()) };
        let alice = hex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
        let bob = hex("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
        assert_eq!(public(&alice), hex("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a"));
        assert_eq!(public(&bob), hex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f"));
        assert_eq!(x25519(alice, public(&bob)), hex("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742"));
    }

    fn talk(pc: &mut Asker, tablet: &mut Option<Answer>, secret: [u8; 32]) -> (u16, u16) {
        let mut out = [0; LONGEST];
        let n = pc.next(&mut out);
        *tablet = Answer::new(&out[..n], secret);
        let t = tablet.as_mut().unwrap();
        let mut back = [0; LONGEST];
        let m = t.offer(&mut back);
        let Heard::Code(a) = pc.hear(&back[..m]) else { panic!("niente codice") };
        let n = pc.next(&mut out);
        let b = t.hear(&out[..n]).expect("impronta giusta");
        (a, b)
    }

    #[test]
    fn i_due_codici_e_la_chiave_coincidono() {
        let (mut pc, mut tablet) = (Asker::new([1; 32]), None);
        let (a, b) = talk(&mut pc, &mut tablet, [2; 32]);
        assert_eq!(a, b);
        assert!(a < 10_000);
        let t = tablet.unwrap();
        let mut out = [0; LONGEST];
        let n = t.verdict(true, &mut out);
        let Heard::Paired(k) = pc.hear(&out[..n]) else { panic!("non abbinato") };
        assert_eq!(Some(k), t.agreed.map(|a| a.1));
        // Un altro abbinamento, altre chiavi a caso: un'altra chiave.
        let (mut pc2, mut t2) = (Asker::new([3; 32]), None);
        talk(&mut pc2, &mut t2, [4; 32]);
        assert_ne!(t2.unwrap().agreed.unwrap().1, k);
        assert_ne!(session(&k, &[0; 16]), session(&k, &[1; 16]), "ogni accensione la sua chiave");
    }

    #[test]
    fn il_no_e_le_prove_false() {
        let (mut pc, mut tablet) = (Asker::new([5; 32]), None);
        talk(&mut pc, &mut tablet, [6; 32]);
        let t = tablet.unwrap();
        let mut out = [0; LONGEST];
        let mut fake = [0; LONGEST];
        let n = message(ACCEPT, &[0; 16], &mut fake);
        assert_eq!(pc.hear(&fake[..n]), Heard::Nothing, "una prova senza la chiave non vale");
        let n = t.verdict(false, &mut out);
        assert_eq!(pc.hear(&out[..n]), Heard::Refused);
    }

    #[test]
    fn la_chiave_diversa_dall_impronta_si_rifiuta() {
        let pc = Asker::new([7; 32]);
        let mut out = [0; LONGEST];
        let n = pc.next(&mut out);
        let mut t = Answer::new(&out[..n], [8; 32]).unwrap();
        assert!(t.same(&out[..n]));
        // Chi sta in mezzo manda una sua chiave dopo l'impronta di un altro.
        let n = message(REVEAL, &public(&[9; 32]), &mut out);
        assert_eq!(t.hear(&out[..n]), None);
        // Un punto debile (zero) non dà una chiave.
        assert_eq!(key(&[8; 32], &[0; 32], &[0; 32], &[0; 32]), None);
        // Sigla o versione sbagliata, lunghezza sbagliata: niente.
        assert!(Answer::new(b"RCSC\x02aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", [1; 32]).is_none());
        assert!(Answer::new(b"RCSC\x01abc", [1; 32]).is_none());
    }
}

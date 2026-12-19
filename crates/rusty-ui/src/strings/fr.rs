//! Le parole in francese. Le voci che mancano si leggono in inglese: la traduzione arriva col passo L5 del piano, e la rilegge una
//! persona di madrelingua.

use super::Text;

// Una voce sola, il ripiego, finché non arrivano le parole: poi una riga per voce, come in `it.rs`.
#[allow(clippy::match_single_binding)]
pub const fn word(t: Text) -> Option<&'static str> {
    match t {
        _ => None,
    }
}

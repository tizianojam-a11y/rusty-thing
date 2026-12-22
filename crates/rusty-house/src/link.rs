//! Il collegamento dal vivo, `/api/websocket`: ci si presenta col token breve, poi i messaggi vanno e vengono da due code.
//! Chi ha lo schermo ci mette i comandi e ne prende le novità, senza aspettare mai.

use crate::{Json, Trouble, json::quote};
use alloc::{collections::VecDeque, format, rc::Rc, string::String};
use core::cell::{Cell, RefCell};
use rusty_web::{Connect, ws};

/// Il messaggio più lungo che si accetta: tutti gli stati di una casa grande.
const MOST: usize = 4 << 20;
/// Silenzio dopo il quale si chiede se c'è ancora qualcuno, e quanto si aspetta la risposta, in microsecondi.
const QUIET: u64 = 25_000_000;
const PATIENCE: u64 = 10_000_000;

/// Le due code. I comandi hanno un numero, e il server li vuole sempre crescenti: li dà la coda, uno per collegamento.
#[derive(Default)]
pub struct Line {
    last: Cell<u32>,
    out: RefCell<VecDeque<String>>,
    inbox: RefCell<VecDeque<String>>,
}

impl Line {
    /// Mette in coda un comando, dato senza parentesi e senza numero (`"type":"get_states"`). Torna il suo numero.
    pub fn ask(&self, body: &str) -> u32 {
        let id = self.last.get() + 1;
        self.last.set(id);
        self.out.borrow_mut().push_back(format!(r#"{{"id":{id},{body}}}"#));
        id
    }

    /// Il prossimo comando in coda, come partirà: per le prove.
    #[cfg(test)]
    pub(crate) fn take_out(&self) -> Option<String> {
        self.out.borrow_mut().pop_front()
    }

    /// La prossima novità dal server.
    pub fn take(&self) -> Option<String> {
        self.inbox.borrow_mut().pop_front()
    }
}

/// Tiene il collegamento finché dura, e torna il perché è finito. Il primo messaggio nella coda è `auth_ok`.
pub async fn run<C: Connect>(c: &mut C, base: &str, access: &str, seed: u32, line: &Rc<Line>) -> Trouble {
    match talk(c, base, access, seed, line).await {
        Err(t) => t,
        Ok(()) => Trouble::Net(rusty_web::Error::Cut),
    }
}

async fn talk<C: Connect>(c: &mut C, base: &str, access: &str, seed: u32, line: &Rc<Line>) -> Result<(), Trouble> {
    // `http` diventa `ws`, `https` diventa `wss`.
    let url = format!("ws{}/api/websocket", base.strip_prefix("http").ok_or(rusty_web::Error::Url)?);
    let mut s = ws::connect(c, &url, seed, &[], MOST).await?;
    loop {
        let ws::Message::Text(t) = s.receive().await? else { return Ok(()) };
        match Json::parse(&t).and_then(|j| j.get("type")?.str()).as_deref() {
            Some("auth_required") => s.send_text(&format!(r#"{{"type":"auth","access_token":{}}}"#, quote(access))).await?,
            Some("auth_ok") => {
                line.inbox.borrow_mut().push_back(t);
                break;
            }
            _ => return Err(Trouble::Denied),
        }
    }
    let mut heard = c.now();
    let mut asked = false;
    loop {
        loop {
            // Fuori dal prestito: spedire può aspettare la rete, e intanto lo schermo accoda.
            let next = line.out.borrow_mut().pop_front();
            let Some(m) = next else { break };
            s.send_text(&m).await?;
        }
        let limit = heard + if asked { QUIET + PATIENCE } else { QUIET };
        match s.receive_unless(|| !line.out.borrow().is_empty() || c.now() > limit).await? {
            Some(ws::Message::Text(t)) => {
                (heard, asked) = (c.now(), false);
                line.inbox.borrow_mut().push_back(t);
            }
            Some(ws::Message::Binary(_)) => heard = c.now(),
            Some(ws::Message::Close(_)) => return Ok(()),
            None if c.now() > limit => {
                if asked {
                    return Err(rusty_web::Error::Late.into());
                }
                asked = true;
                line.ask(r#""type":"ping""#);
            }
            None => {}
        }
    }
}

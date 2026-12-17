//! Una richiesta, dall'inizio alla fine: Claude scrive, l'officina prova, e se non va si ricomincia col resoconto in mano.

use crate::{
    Error, Outcome, Report, Workshop,
    claude::{self, Trouble},
};
use std::{
    fmt,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

/// Quante volte Claude può rimediare prima di arrendersi.
const REPAIRS: u32 = 4;

/// A che punto si è.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Thinking,
    Writing,
    Trying,
    /// Qualcosa non andava: Claude la sistema.
    Fixing,
    /// Claude guarda com'è venuta.
    Looking,
}

#[derive(Debug)]
pub struct Done {
    pub id: String,
    pub name: String,
    /// Che cosa dice Claude a chi usa il tablet.
    pub text: String,
    pub app: PathBuf,
    pub pictures: Vec<PathBuf>,
}

#[derive(Debug)]
pub enum Failure {
    Claude(Trouble),
    /// Dopo tutti i tentativi non va ancora: l'ultimo resoconto.
    Unfit(Box<Report>),
    Shop(Error),
}

impl From<Trouble> for Failure {
    fn from(t: Trouble) -> Self {
        Self::Claude(t)
    }
}

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Self::Shop(e)
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Claude(t) => write!(f, "{t}"),
            Self::Unfit(r) => {
                let what = match r.outcome {
                    Outcome::Fell(_) => "cade appena parte",
                    Outcome::Stuck => "resta bloccata",
                    _ => "non si compila",
                };
                write!(f, "Dopo {} tentativi l'app {what}", REPAIRS + 1)
            }
            Self::Shop(e) => write!(f, "{e}"),
        }
    }
}

/// Esaudisce una richiesta. `id`: l'app da cambiare; senza, ne nasce una nuova.
pub fn work(shop: &Workshop, id: Option<&str>, wish: &str, stop: &AtomicBool, tell: &mut dyn FnMut(Stage)) -> Result<Done, Failure> {
    let old = id.is_some();
    let id = match id {
        Some(id) => {
            shop.build_check(id)?;
            id.to_owned()
        }
        None => shop.fresh()?,
    };
    let (folder, guide) = (shop.furnish(&id)?, shop.guide());
    let mut session = shop.session(&id);
    let first = if old { "Questa app c'è già. Chi la usa chiede di cambiarla così" } else { "Chi usa il tablet chiede" };
    let mut say = |text: &str, stage: Stage, tell: &mut dyn FnMut(Stage)| {
        tell(stage);
        let mut seen = |_: &str| {
            if stage == Stage::Thinking {
                tell(Stage::Writing);
            }
        };
        let mut reply = claude::ask(&shop.claude, (&folder, &guide), session.as_deref(), text, stop, &mut seen);
        // Il discorso di prima può non esserci più: si ricomincia, e il codice lo rilegge.
        if session.is_some() && matches!(&reply, Err(Trouble::Other(why)) if why.to_lowercase().contains("no conversation found")) {
            reply = claude::ask(&shop.claude, (&folder, &guide), None, text, stop, &mut seen);
        }
        let reply = reply?;
        shop.remember(&id, &reply.session)?;
        session = Some(reply.session);
        Ok::<_, Failure>(reply.text)
    };

    let mut text = say(&format!("{first}:\n\n{wish}"), Stage::Thinking, tell).inspect_err(|_| {
        // Di un'app mai cominciata non resta niente.
        if !old {
            shop.forget(&id);
        }
    })?;
    let (mut repairs, mut looked) = (0, false);
    loop {
        tell(Stage::Trying);
        let report = shop.build(&id)?;
        if stop.load(Ordering::Relaxed) {
            return Err(Trouble::Stopped.into());
        }
        shop.show(&id, &report)?;
        let Outcome::Ready(app) = &report.outcome else {
            if repairs == REPAIRS {
                return Err(Failure::Unfit(Box::new(report)));
            }
            repairs += 1;
            text = say(&format!("L'officina ha provato l'app e non va. Sistemala.\n\n{report}"), Stage::Fixing, tell)?;
            continue;
        };
        if looked {
            return Ok(Done { name: shop.name(&id), text, app: app.clone(), pictures: report.pictures, id });
        }
        looked = true;
        // Un solo sguardo: costa, ma ciò che non si legge o non si vede salta fuori qui.
        let before = shop.stamp(&id);
        let eye = "L'app si compila e nella prova resta in piedi. Guarda `schermo/prima.png` e `schermo/dopo.png`: se qualcosa è tagliato, si sovrappone, non si \
                   legge o non è ciò che è stato chiesto, sistemalo. Se va bene non toccare niente. In ogni caso rispondi con la frase per chi usa il tablet.";
        text = say(eye, Stage::Looking, tell)?;
        if shop.stamp(&id) == before {
            return Ok(Done { name: shop.name(&id), text, app: app.clone(), pictures: report.pictures, id });
        }
    }
}

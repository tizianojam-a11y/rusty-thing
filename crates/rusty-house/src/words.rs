//! Come si dice: domini, stati e comandi, in italiano e in inglese. Gli stati sono quelli di Home Assistant; uno che non è
//! qui si mostra com'è.

use crate::{
    control::{Dial, Row, plain},
    model::{Entity, seconds},
};
use alloc::{format, string::String};

type Pair = (&'static str, &'static str, &'static str);

/// I tipi, nell'ordine in cui si mostrano.
const DOMAINS: &[Pair] = &[
    ("light", "Luci", "Lights"),
    ("switch", "Interruttori e prese", "Switches"),
    ("climate", "Clima", "Climate"),
    ("cover", "Tapparelle e porte", "Covers"),
    ("fan", "Ventilatori", "Fans"),
    ("lock", "Serrature", "Locks"),
    ("media_player", "Musica e TV", "Media players"),
    ("vacuum", "Aspirapolvere", "Vacuums"),
    ("lawn_mower", "Tagliaerba", "Lawn mowers"),
    ("humidifier", "Umidificatori", "Humidifiers"),
    ("water_heater", "Scaldabagni", "Water heaters"),
    ("valve", "Valvole", "Valves"),
    ("siren", "Sirene", "Sirens"),
    ("alarm_control_panel", "Allarmi", "Alarms"),
    ("camera", "Telecamere", "Cameras"),
    ("binary_sensor", "Sensori sì o no", "Binary sensors"),
    ("sensor", "Sensori", "Sensors"),
    ("weather", "Meteo", "Weather"),
    ("person", "Persone", "People"),
    ("device_tracker", "Posizioni", "Device trackers"),
    ("remote", "Telecomandi", "Remotes"),
    ("button", "Pulsanti", "Buttons"),
    ("number", "Numeri", "Numbers"),
    ("select", "Scelte", "Selects"),
    ("input_boolean", "Aiutanti: interruttori", "Helpers: toggles"),
    ("input_number", "Aiutanti: numeri", "Helpers: numbers"),
    ("input_select", "Aiutanti: scelte", "Helpers: dropdowns"),
    ("input_button", "Aiutanti: pulsanti", "Helpers: buttons"),
    ("input_text", "Aiutanti: testi", "Helpers: texts"),
    ("input_datetime", "Aiutanti: date", "Helpers: dates"),
    ("timer", "Conti alla rovescia", "Timers"),
    ("counter", "Contatori", "Counters"),
    ("group", "Gruppi", "Groups"),
    ("scene", "Scene", "Scenes"),
    ("script", "Script", "Scripts"),
    ("automation", "Automazioni", "Automations"),
    ("update", "Aggiornamenti", "Updates"),
    ("sun", "Sole", "Sun"),
    ("zone", "Zone", "Zones"),
    ("calendar", "Calendari", "Calendars"),
    ("todo", "Liste", "To-do lists"),
    ("event", "Eventi", "Events"),
];

const STATES: &[Pair] = &[
    ("on", "Acceso", "On"),
    ("off", "Spento", "Off"),
    ("unavailable", "Non disponibile", "Unavailable"),
    ("unknown", "Sconosciuto", "Unknown"),
    ("open", "Aperto", "Open"),
    ("closed", "Chiuso", "Closed"),
    ("opening", "Si apre", "Opening"),
    ("closing", "Si chiude", "Closing"),
    ("locked", "Chiusa a chiave", "Locked"),
    ("unlocked", "Non chiusa a chiave", "Unlocked"),
    ("locking", "Si chiude", "Locking"),
    ("unlocking", "Si apre", "Unlocking"),
    ("jammed", "Bloccata", "Jammed"),
    ("home", "In casa", "Home"),
    ("not_home", "Fuori casa", "Away"),
    ("heat", "Riscalda", "Heat"),
    ("cool", "Raffresca", "Cool"),
    ("heat_cool", "Caldo e freddo", "Heat/Cool"),
    ("auto", "Automatico", "Auto"),
    ("dry", "Deumidifica", "Dry"),
    ("fan_only", "Solo ventola", "Fan only"),
    ("eco", "Eco", "Eco"),
    ("electric", "Elettrico", "Electric"),
    ("performance", "Potenza piena", "Performance"),
    ("high_demand", "Richiesta alta", "High demand"),
    ("heat_pump", "Pompa di calore", "Heat pump"),
    ("gas", "Gas", "Gas"),
    ("playing", "In riproduzione", "Playing"),
    ("paused", "In pausa", "Paused"),
    ("idle", "Fermo", "Idle"),
    ("standby", "In attesa", "Standby"),
    ("buffering", "Carica", "Buffering"),
    ("docked", "Alla base", "Docked"),
    ("cleaning", "Pulisce", "Cleaning"),
    ("returning", "Torna alla base", "Returning"),
    ("mowing", "Taglia l'erba", "Mowing"),
    ("error", "Errore", "Error"),
    ("active", "Attivo", "Active"),
    ("disarmed", "Disinserito", "Disarmed"),
    ("armed_home", "Inserito, in casa", "Armed home"),
    ("armed_away", "Inserito, fuori casa", "Armed away"),
    ("armed_night", "Inserito, notte", "Armed night"),
    ("arming", "Si inserisce", "Arming"),
    ("pending", "In attesa", "Pending"),
    ("triggered", "Scattato", "Triggered"),
    ("above_horizon", "Sopra l'orizzonte", "Above horizon"),
    ("below_horizon", "Sotto l'orizzonte", "Below horizon"),
    ("sunny", "Sereno", "Sunny"),
    ("clear-night", "Notte serena", "Clear night"),
    ("cloudy", "Nuvoloso", "Cloudy"),
    ("partlycloudy", "Poco nuvoloso", "Partly cloudy"),
    ("rainy", "Pioggia", "Rainy"),
    ("pouring", "Pioggia forte", "Pouring"),
    ("snowy", "Neve", "Snowy"),
    ("snowy-rainy", "Neve e pioggia", "Sleet"),
    ("fog", "Nebbia", "Fog"),
    ("hail", "Grandine", "Hail"),
    ("lightning", "Temporale", "Lightning"),
    ("lightning-rainy", "Temporale e pioggia", "Thunderstorm"),
    ("windy", "Vento", "Windy"),
    ("windy-variant", "Vento e nuvole", "Windy"),
    ("exceptional", "Eccezionale", "Exceptional"),
    ("none", "Nessuno", "None"),
    ("away", "Fuori casa", "Away"),
    ("comfort", "Comfort", "Comfort"),
    ("sleep", "Notte", "Sleep"),
    ("boost", "Massimo", "Boost"),
    ("low", "Basso", "Low"),
    ("medium", "Medio", "Medium"),
    ("high", "Alto", "High"),
];

/// Una classe di sensori sì o no, e come si dicono "sì" e "no" nelle due lingue.
type Class = (&'static str, [&'static str; 2], [&'static str; 2]);

const BINARY: &[Class] = &[
    ("door", ["Aperta", "Chiusa"], ["Open", "Closed"]),
    ("garage_door", ["Aperta", "Chiusa"], ["Open", "Closed"]),
    ("window", ["Aperta", "Chiusa"], ["Open", "Closed"]),
    ("opening", ["Aperto", "Chiuso"], ["Open", "Closed"]),
    ("lock", ["Non chiusa a chiave", "Chiusa a chiave"], ["Unlocked", "Locked"]),
    ("motion", ["Movimento", "Nessun movimento"], ["Detected", "Clear"]),
    ("moving", ["In movimento", "Fermo"], ["Moving", "Not moving"]),
    ("occupancy", ["Occupato", "Libero"], ["Detected", "Clear"]),
    ("presence", ["In casa", "Fuori casa"], ["Home", "Away"]),
    ("smoke", ["Fumo", "Nessun fumo"], ["Detected", "Clear"]),
    ("gas", ["Gas", "Niente gas"], ["Detected", "Clear"]),
    ("carbon_monoxide", ["Monossido", "Niente monossido"], ["Detected", "Clear"]),
    ("moisture", ["Bagnato", "Asciutto"], ["Wet", "Dry"]),
    ("battery", ["Batteria scarica", "Batteria carica"], ["Low", "Normal"]),
    ("battery_charging", ["In carica", "Non in carica"], ["Charging", "Not charging"]),
    ("connectivity", ["Collegato", "Scollegato"], ["Connected", "Disconnected"]),
    ("plug", ["Attaccato", "Staccato"], ["Plugged in", "Unplugged"]),
    ("power", ["C'è corrente", "Senza corrente"], ["Detected", "Clear"]),
    ("problem", ["Problema", "Tutto bene"], ["Problem", "OK"]),
    ("safety", ["Pericolo", "Al sicuro"], ["Unsafe", "Safe"]),
    ("tamper", ["Manomesso", "Integro"], ["Tampered", "Clear"]),
    ("running", ["In funzione", "Fermo"], ["Running", "Not running"]),
    ("sound", ["Rumore", "Silenzio"], ["Detected", "Clear"]),
    ("vibration", ["Vibra", "Fermo"], ["Detected", "Clear"]),
    ("light", ["Luce", "Buio"], ["Detected", "Clear"]),
    ("heat", ["Caldo", "Normale"], ["Hot", "Normal"]),
    ("cold", ["Freddo", "Normale"], ["Cold", "Normal"]),
    ("update", ["Da aggiornare", "Aggiornato"], ["Update available", "Up-to-date"]),
];

const COMMANDS: &[Pair] = &[
    ("turn_on", "Avvia", "Activate"),
    ("turn_off", "Spegni", "Turn off"),
    ("trigger", "Esegui ora", "Run now"),
    ("press", "Premi", "Press"),
    ("open_cover", "Apri", "Open"),
    ("stop_cover", "Ferma", "Stop"),
    ("close_cover", "Chiudi", "Close"),
    ("open_valve", "Apri", "Open"),
    ("close_valve", "Chiudi", "Close"),
    ("lock", "Chiudi a chiave", "Lock"),
    ("unlock", "Apri la serratura", "Unlock"),
    ("media_previous_track", "Precedente", "Previous"),
    ("media_play_pause", "Play / pausa", "Play / pause"),
    ("media_next_track", "Successivo", "Next"),
    ("media_stop", "Ferma", "Stop"),
    ("start", "Parti", "Start"),
    ("pause", "Pausa", "Pause"),
    ("stop", "Ferma", "Stop"),
    ("return_to_base", "Alla base", "Return home"),
    ("locate", "Dove sei?", "Locate"),
    ("start_mowing", "Taglia", "Mow"),
    ("dock", "Alla base", "Dock"),
];

fn say(list: &[Pair], word: &str, english: bool) -> Option<&'static str> {
    list.iter().find(|p| p.0 == word).map(|p| if english { p.2 } else { p.1 })
}

/// Il nome di un tipo, al plurale. Uno nuovo si mostra col suo nome tecnico.
pub fn domain(d: &str, english: bool) -> String {
    say(DOMAINS, d, english).map_or_else(|| d.replace('_', " "), String::from)
}

/// Il posto di un tipo nell'elenco.
pub fn rank(d: &str) -> usize {
    DOMAINS.iter().position(|p| p.0 == d).unwrap_or(DOMAINS.len())
}

/// Un comando, o una scelta data dal server.
pub fn button(what: Row, text: &str, english: bool) -> String {
    let known = match what {
        Row::Commands => say(COMMANDS, text, english),
        Row::Mode | Row::Preset | Row::Fan => say(STATES, text, english),
        _ => None,
    };
    known.map_or_else(|| text.into(), String::from)
}

pub fn row(what: Row, english: bool) -> &'static str {
    let (it, en) = match what {
        Row::Commands => ("Comandi", "Actions"),
        Row::Mode => ("Modo", "Mode"),
        Row::Preset => ("Programma", "Preset"),
        Row::Fan => ("Ventola", "Fan"),
        Row::Source => ("Sorgente", "Source"),
        Row::Options => ("Scelta", "Option"),
        Row::Effect => ("Effetto", "Effect"),
    };
    if english { en } else { it }
}

pub fn dial(what: Dial, english: bool) -> &'static str {
    let (it, en) = match what {
        Dial::Brightness => ("Luminosità", "Brightness"),
        Dial::Kelvin => ("Bianco, da caldo a freddo", "White, warm to cold"),
        Dial::Hue => ("Colore", "Color"),
        Dial::Saturation => ("Intensità del colore", "Saturation"),
        Dial::Speed => ("Velocità", "Speed"),
        Dial::Position => ("Posizione", "Position"),
        Dial::Tilt => ("Inclinazione", "Tilt"),
        Dial::Volume => ("Volume", "Volume"),
        Dial::Temperature => ("Temperatura", "Temperature"),
        Dial::Low => ("Temperatura minima", "Low temperature"),
        Dial::High => ("Temperatura massima", "High temperature"),
        Dial::Humidity => ("Umidità", "Humidity"),
        Dial::Number => ("Valore", "Value"),
    };
    if english { en } else { it }
}

/// Un numero come si scrive nella lingua: la virgola in italiano.
pub fn comma(s: String, english: bool) -> String {
    if english { s } else { s.replace('.', ",") }
}

/// Un valore misurato, coi decimali scelti dall'utente o al più due.
fn measure(e: &Entity, english: bool) -> String {
    let s = e.state.as_str();
    let value = match (s.parse::<f64>(), e.decimals) {
        (Ok(v), Some(d)) => comma(format!("{v:.*}", d.min(6) as usize), english),
        (Ok(v), None) => {
            let decimals = s.split_once('.').map_or(0, |p| p.1.len());
            comma(if decimals > 2 { format!("{v:.2}") } else { s.into() }, english)
        }
        _ => s.into(),
    };
    match e.text("unit_of_measurement") {
        Some(u) if u == "%" => format!("{value}%"),
        Some(u) => format!("{value} {u}"),
        None => value,
    }
}

/// Lo stato in parole, con ciò che conta di quel tipo: "Acceso · 70%", "Riscalda · 20,5°".
pub fn state(e: &Entity, english: bool, now: i64) -> String {
    let s = e.state.as_str();
    let pick = |it: &str, en: &str| String::from(if english { en } else { it });
    let word = |s: &str| say(STATES, s, english).map_or_else(|| String::from(s), String::from);
    if s == "unknown" && matches!(e.domain(), "scene" | "button" | "input_button" | "event") {
        // Mai premuto, mai avviata: non è un guasto.
        return pick("Mai", "Never");
    }
    if matches!(s, "unavailable" | "unknown") {
        return word(s);
    }
    let with = |a: String, b: Option<String>| match b {
        Some(b) => format!("{a} · {b}"),
        None => a,
    };
    let degrees = |name: &str| e.number(name).map(|t| comma(format!("{}°", plain(t)), english));
    match e.domain() {
        "sensor" | "number" | "input_number" | "counter" => match e.text("device_class").as_deref() {
            Some("timestamp") => seconds(s).map_or_else(|| s.into(), |t| ago(t, now, english)),
            // Un sensore a scelte: le parole che si conoscono si traducono.
            Some("enum") => word(s),
            _ => measure(e, english),
        },
        "binary_sensor" => {
            let class = e.text("device_class").unwrap_or_default();
            match BINARY.iter().find(|b| b.0 == class) {
                Some(b) => (if english { b.2 } else { b.1 })[(s != "on") as usize].into(),
                None => word(s),
            }
        }
        "light" if s == "on" => with(word(s), e.number("brightness").map(|b| format!("{}%", (b / 2.55 + 0.5) as i32))),
        "fan" if s == "on" => with(word(s), e.number("percentage").map(|p| format!("{}%", plain(p)))),
        "cover" => with(word(s), e.number("current_position").filter(|p| (1.0..100.0).contains(p)).map(|p| format!("{}%", plain(p)))),
        "climate" => with(word(s), degrees("current_temperature")),
        "weather" => with(word(s), degrees("temperature")),
        "media_player" => with(word(s), e.text("media_title")),
        "automation" | "script" => {
            let last = e.text("last_triggered").and_then(|t| seconds(&t)).map(|t| ago(t, now, english));
            let how = match (e.domain(), s) {
                ("automation", "on") => pick("Attiva", "Enabled"),
                ("automation", _) => pick("Disattivata", "Disabled"),
                (_, "on") => pick("In corso", "Running"),
                _ => pick("Pronto", "Ready"),
            };
            with(how, last)
        }
        "scene" | "button" | "input_button" | "event" => seconds(s).map_or_else(|| word(s), |t| ago(t, now, english)),
        "update" if s == "on" => pick("Da aggiornare", "Update available"),
        "update" => pick("Aggiornato", "Up-to-date"),
        _ => word(s),
    }
}

/// "3 ore fa", "fra 2 giorni". Senza l'ora giusta (`now` zero) non si sa.
pub fn ago(at: i64, now: i64, english: bool) -> String {
    if now <= 0 {
        return "—".into();
    }
    let d = now - at;
    let (n, unit) = match d.abs() {
        0..=59 => return String::from(if english { "just now" } else { "adesso" }),
        s @ 60..=3599 => (s / 60, 0),
        s @ 3600..=86_399 => (s / 3600, 1),
        s => (s / 86_400, 2),
    };
    let word = match (english, n == 1) {
        (false, true) => ["minuto", "ora", "giorno"],
        (false, false) => ["minuti", "ore", "giorni"],
        (true, true) => ["minute", "hour", "day"],
        (true, false) => ["minutes", "hours", "days"],
    }[unit];
    match (english, d < 0) {
        (false, false) => format!("{n} {word} fa"),
        (false, true) => format!("fra {n} {word}"),
        (true, false) => format!("{n} {word} ago"),
        (true, true) => format!("in {n} {word}"),
    }
}

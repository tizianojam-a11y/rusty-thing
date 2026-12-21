//! Che cosa si può chiedere a un'entità: il tocco sul riquadro, e i comandi della sua scheda, come nella pagina web. I nomi
//! dei servizi vengono dai file `services.yaml` di Home Assistant, i bit delle capacità dalle sue costanti
//! `*EntityFeature`.

use crate::{json::quote, link::Line, model::Entity};
use alloc::{format, string::String, vec::Vec};

/// Un servizio da chiamare su un'entità.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub domain: String,
    pub service: &'static str,
    /// I campi di `service_data`, senza parentesi.
    pub data: String,
}

impl Call {
    /// Mette il comando in coda. Torna il suo numero.
    pub fn send(&self, line: &Line, entity: &str) -> u32 {
        line.ask(&format!(
            r#""type":"call_service","domain":"{}","service":"{}","service_data":{{{}}},"target":{{"entity_id":{}}}"#,
            self.domain,
            self.service,
            self.data,
            quote(entity)
        ))
    }
}

/// Una grandezza che si regola.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dial {
    Brightness,
    Kelvin,
    Hue,
    Saturation,
    Speed,
    Position,
    Tilt,
    Volume,
    Temperature,
    /// Il minimo e il massimo di un clima che ne tiene due.
    Low,
    High,
    Humidity,
    Number,
}

/// Un comando di una scheda.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// Un interruttore, e com'è adesso.
    Switch(bool),
    Slider { what: Dial, value: f32, min: f32, max: f32, step: f32, unit: String },
    /// Pulsanti in fila: il titolo della fila, e per ognuno la scritta, se è quello scelto, e la chiamata.
    Buttons { what: Row, items: Vec<(String, bool, Call)> },
}

/// Che cosa sono i pulsanti di una fila: la scritta dei comandi la sceglie `words`, quella delle scelte la dà il server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// Comandi: la scritta è il nome del servizio.
    Commands,
    Mode,
    Preset,
    Fan,
    Source,
    Options,
    Effect,
}

/// Ha un interruttore nella scheda.
fn switches(e: &Entity) -> bool {
    match e.domain() {
        "light" | "switch" | "input_boolean" | "fan" | "siren" | "humidifier" | "automation" | "remote" | "group" => true,
        "climate" => e.can(128 | 256),
        _ => false,
    }
}

/// È acceso, aperto, in funzione: il riquadro si colora.
pub fn active(e: &Entity) -> bool {
    match e.domain() {
        "scene" | "button" | "input_button" | "sensor" | "number" | "input_number" | "select" | "input_select" | "event" | "update" | "weather" | "sun" | "image" => false,
        "lock" => matches!(e.state.as_str(), "unlocked" | "open" | "opening" | "unlocking" | "jammed"),
        "person" | "device_tracker" => e.state == "home",
        "vacuum" | "lawn_mower" => matches!(e.state.as_str(), "cleaning" | "returning" | "mowing"),
        "media_player" => !matches!(e.state.as_str(), "off" | "standby" | "idle" | "unavailable" | "unknown"),
        "alarm_control_panel" => e.state != "disarmed" && !e.lost(),
        _ => !matches!(e.state.as_str(), "off" | "closed" | "unavailable" | "unknown" | "" | "idle" | "not_home"),
    }
}

fn call(domain: &str, service: &'static str, data: String) -> Call {
    Call { domain: domain.into(), service, data }
}

/// Il tocco sull'icona del riquadro, come nella pagina web: luci, prese e simili si accendono e si spengono, scene e
/// pulsanti partono. Serrature, tapparelle e il resto no (`None`): un tocco per sbaglio non deve aprire la porta, si passa
/// dalla scheda. Torna anche lo stato che ci si aspetta, da mostrare subito.
pub fn tap(e: &Entity) -> Option<(Call, Option<&'static str>)> {
    if e.lost() {
        return None;
    }
    let d = e.domain();
    match d {
        "scene" => Some((call(d, "turn_on", String::new()), None)),
        "button" | "input_button" => Some((call(d, "press", String::new()), None)),
        "light" | "switch" | "input_boolean" | "fan" | "humidifier" | "automation" | "group" => Some(switch(e)),
        _ => None,
    }
}

/// L'interruttore della scheda: la chiamata, e lo stato che ci si aspetta.
pub fn switch(e: &Entity) -> (Call, Option<&'static str>) {
    let d = e.domain();
    let (service, then) = if active(e) { ("turn_off", "off") } else { ("turn_on", "on") };
    // Un gruppo può contenere di tutto: lo sa accendere e spegnere solo il servizio generale. Un clima acceso non è "on".
    let domain = if d == "group" { "homeassistant" } else { d };
    (call(domain, service, String::new()), (d != "climate").then_some(then))
}

/// La chiamata che porta `dial` a `value`.
pub fn set(e: &Entity, dial: Dial, value: f32) -> Call {
    let d = e.domain();
    let whole = (value + if value < 0.0 { -0.5 } else { 0.5 }) as i32;
    let (service, data) = match dial {
        Dial::Brightness if whole <= 0 => ("turn_off", String::new()),
        Dial::Brightness => ("turn_on", format!(r#""brightness_pct":{whole}"#)),
        Dial::Kelvin => ("turn_on", format!(r#""color_temp_kelvin":{whole}"#)),
        // Su una luce bianca la tinta non si vedrebbe: diventa piena.
        Dial::Hue => ("turn_on", format!(r#""hs_color":[{whole},{}]"#, if color(e).1 < 10.0 { 100 } else { color(e).1 as i32 })),
        Dial::Saturation => ("turn_on", format!(r#""hs_color":[{},{whole}]"#, color(e).0 as i32)),
        Dial::Speed => ("set_percentage", format!(r#""percentage":{whole}"#)),
        Dial::Position if d == "valve" => ("set_valve_position", format!(r#""position":{whole}"#)),
        Dial::Position => ("set_cover_position", format!(r#""position":{whole}"#)),
        Dial::Tilt => ("set_cover_tilt_position", format!(r#""tilt_position":{whole}"#)),
        Dial::Volume => ("volume_set", format!(r#""volume_level":{:.2}"#, value / 100.0)),
        Dial::Temperature => ("set_temperature", format!(r#""temperature":{}"#, plain(value))),
        // Il servizio li vuole tutti e due.
        Dial::Low => ("set_temperature", format!(r#""target_temp_low":{},"target_temp_high":{}"#, plain(value), plain(e.number("target_temp_high").unwrap_or(value).max(value)))),
        Dial::High => ("set_temperature", format!(r#""target_temp_low":{},"target_temp_high":{}"#, plain(e.number("target_temp_low").unwrap_or(value).min(value)), plain(value))),
        Dial::Humidity => ("set_humidity", format!(r#""humidity":{whole}"#)),
        Dial::Number => ("set_value", format!(r#""value":{}"#, plain(value))),
    };
    call(d, service, data)
}

/// Un numero senza zeri di troppo né la coda dei `f32`: `21.5`, `3`.
pub fn plain(v: f32) -> String {
    let s = format!("{v:.3}");
    String::from(s.trim_end_matches('0').trim_end_matches('.'))
}

/// Tinta (gradi) e saturazione (per cento) di una luce.
pub fn color(e: &Entity) -> (f32, f32) {
    let c = |i: &str| e.attr("hs_color").and_then(|c| c.at(&[i])).and_then(|n| n.number()).unwrap_or(0.0) as f32;
    (c("0"), c("1"))
}

fn percent(what: Dial, value: f32) -> Control {
    Control::Slider { what, value, min: 0.0, max: 100.0, step: 1.0, unit: "%".into() }
}

/// I comandi della scheda, dall'alto in basso.
pub fn controls(e: &Entity) -> Vec<Control> {
    let mut out = Vec::new();
    if e.lost() {
        return out;
    }
    let d = e.domain();
    let commands = |names: &[&'static str]| Control::Buttons { what: Row::Commands, items: names.iter().map(|s| (String::from(*s), false, call(d, s, String::new()))).collect() };
    // Una scelta fra quelle che dà il server, col servizio e il campo che la cambiano.
    let choice = |what: Row, options: Vec<String>, now: Option<String>, service: &'static str, field: &str| {
        let items = options.into_iter().map(|o| (o.clone(), now.as_ref() == Some(&o), call(d, service, format!(r#""{field}":{}"#, quote(&o))))).collect();
        Control::Buttons { what, items }
    };
    if switches(e) {
        out.push(Control::Switch(active(e)));
    }
    match d {
        "light" => {
            let modes = e.texts("supported_color_modes");
            let on = e.state == "on";
            let has = |m: &[&str]| modes.iter().any(|x| m.contains(&x.as_str()));
            if has(&["brightness", "color_temp", "hs", "xy", "rgb", "rgbw", "rgbww", "white"]) {
                out.push(percent(Dial::Brightness, if on { e.number("brightness").unwrap_or(0.0) / 2.55 } else { 0.0 }));
            }
            if has(&["color_temp"]) {
                let (min, max) = (e.number("min_color_temp_kelvin").unwrap_or(2000.0), e.number("max_color_temp_kelvin").unwrap_or(6500.0));
                out.push(Control::Slider { what: Dial::Kelvin, value: e.number("color_temp_kelvin").unwrap_or(min), min, max, step: 50.0, unit: " K".into() });
            }
            if has(&["hs", "xy", "rgb", "rgbw", "rgbww"]) {
                let (h, s) = color(e);
                out.push(Control::Slider { what: Dial::Hue, value: h, min: 0.0, max: 360.0, step: 5.0, unit: "°".into() });
                out.push(percent(Dial::Saturation, s));
            }
            let effects = e.texts("effect_list");
            if !effects.is_empty() {
                out.push(choice(Row::Effect, effects, e.text("effect"), "turn_on", "effect"));
            }
        }
        "fan" => {
            if e.can(1) {
                let step = e.number("percentage_step").unwrap_or(1.0).max(1.0);
                out.push(Control::Slider { what: Dial::Speed, value: e.number("percentage").unwrap_or(0.0), min: 0.0, max: 100.0, step, unit: "%".into() });
            }
            let presets = e.texts("preset_modes");
            if !presets.is_empty() {
                out.push(choice(Row::Preset, presets, e.text("preset_mode"), "set_preset_mode", "preset_mode"));
            }
        }
        "climate" | "water_heater" => {
            let unit: String = "°".into();
            let (min, max) = (e.number("min_temp").unwrap_or(7.0), e.number("max_temp").unwrap_or(35.0));
            let step = e.number("target_temp_step").unwrap_or(0.5).max(0.1);
            for (what, name) in [(Dial::Temperature, "temperature"), (Dial::Low, "target_temp_low"), (Dial::High, "target_temp_high")] {
                if let Some(value) = e.number(name) {
                    out.push(Control::Slider { what, value, min, max, step, unit: unit.clone() });
                }
            }
            if d == "climate" {
                out.push(choice(Row::Mode, e.texts("hvac_modes"), Some(e.state.clone()), "set_hvac_mode", "hvac_mode"));
                for (what, list, now, service) in [(Row::Preset, "preset_modes", "preset_mode", "set_preset_mode"), (Row::Fan, "fan_modes", "fan_mode", "set_fan_mode")] {
                    let options = e.texts(list);
                    if !options.is_empty() {
                        out.push(choice(what, options, e.text(now), service, now));
                    }
                }
                if e.can(4) && let Some(h) = e.number("humidity") {
                    out.push(percent(Dial::Humidity, h));
                }
            } else {
                let options = e.texts("operation_list");
                if !options.is_empty() {
                    out.push(choice(Row::Mode, options, e.text("operation_mode"), "set_operation_mode", "operation_mode"));
                }
            }
        }
        "humidifier" => {
            let (min, max) = (e.number("min_humidity").unwrap_or(0.0), e.number("max_humidity").unwrap_or(100.0));
            out.push(Control::Slider { what: Dial::Humidity, value: e.number("humidity").unwrap_or(min), min, max, step: 1.0, unit: "%".into() });
            let modes = e.texts("available_modes");
            if !modes.is_empty() {
                out.push(choice(Row::Mode, modes, e.text("mode"), "set_mode", "mode"));
            }
        }
        "cover" => {
            let mut names = Vec::new();
            for (bit, name) in [(1, "open_cover"), (8, "stop_cover"), (2, "close_cover")] {
                if e.can(bit) {
                    names.push(name);
                }
            }
            if !names.is_empty() {
                out.push(commands(&names));
            }
            if e.can(4) {
                out.push(percent(Dial::Position, e.number("current_position").unwrap_or(0.0)));
            }
            if e.can(128) {
                out.push(percent(Dial::Tilt, e.number("current_tilt_position").unwrap_or(0.0)));
            }
        }
        "valve" => {
            out.push(commands(&["open_valve", "close_valve"]));
            if e.can(4) {
                out.push(percent(Dial::Position, e.number("current_position").unwrap_or(0.0)));
            }
        }
        "lock" => out.push(commands(&["lock", "unlock"])),
        "media_player" => {
            let mut names = Vec::new();
            for (bit, name) in [(16, "media_previous_track"), (1 | 16384, "media_play_pause"), (32, "media_next_track"), (4096, "media_stop")] {
                if e.number("supported_features").unwrap_or(0.0) as u32 & bit != 0 {
                    names.push(name);
                }
            }
            if e.can(128) && e.state == "off" {
                names.push("turn_on");
            }
            if e.can(256) && e.state != "off" {
                names.push("turn_off");
            }
            if !names.is_empty() {
                out.push(commands(&names));
            }
            if e.can(4) && let Some(v) = e.number("volume_level") {
                out.push(percent(Dial::Volume, v * 100.0));
            }
            let sources = e.texts("source_list");
            if e.can(2048) && !sources.is_empty() {
                out.push(choice(Row::Source, sources, e.text("source"), "select_source", "source"));
            }
        }
        "vacuum" => {
            let names: Vec<_> = [(8192, "start"), (4, "pause"), (8, "stop"), (16, "return_to_base"), (512, "locate")].iter().filter(|n| e.can(n.0)).map(|n| n.1).collect();
            if !names.is_empty() {
                out.push(commands(&names));
            }
        }
        "lawn_mower" => out.push(commands(&["start_mowing", "pause", "dock"])),
        "scene" => out.push(commands(&["turn_on"])),
        "script" => out.push(commands(if e.state == "on" { &["turn_on", "turn_off"] } else { &["turn_on"] })),
        "automation" => out.push(commands(&["trigger"])),
        "button" | "input_button" => out.push(commands(&["press"])),
        "number" | "input_number" => {
            let (min, max) = (e.number("min").unwrap_or(0.0), e.number("max").unwrap_or(100.0));
            let unit = e.text("unit_of_measurement").map(|u| format!(" {u}")).unwrap_or_default();
            out.push(Control::Slider { what: Dial::Number, value: e.state.parse().unwrap_or(min), min, max, step: e.number("step").unwrap_or(1.0), unit });
        }
        "select" | "input_select" => out.push(choice(Row::Options, e.texts("options"), Some(e.state.clone()), "select_option", "option")),
        _ => {}
    }
    out.retain(|c| !matches!(c, Control::Buttons { items, .. } if items.is_empty()));
    out
}

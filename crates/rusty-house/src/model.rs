//! La casa: aree, dispositivi ed entità, tenute aggiornate dai messaggi del server.

use crate::{Json, json::quote, link::Line};
use alloc::{format, string::String, vec::Vec};
use core::cmp::Ordering;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entity {
    /// `light.cucina`.
    pub id: String,
    pub name: String,
    pub state: String,
    /// L'oggetto JSON degli attributi, com'è arrivato.
    pub attributes: String,
    /// Quando ha cambiato stato, in secondi dal 1970.
    pub changed: Option<i64>,
    pub area: Option<usize>,
    pub device: Option<usize>,
    /// Nascosta dall'utente, o di servizio (configurazione e diagnostica): si vede solo dentro il suo dispositivo.
    pub hidden: bool,
    /// Decimali scelti dall'utente per un sensore.
    pub decimals: Option<u8>,
}

impl Entity {
    /// `light`, `sensor`…
    pub fn domain(&self) -> &str {
        self.id.split('.').next().unwrap_or("")
    }

    pub fn attr(&self, name: &str) -> Option<Json<'_>> {
        Json(&self.attributes).get(name).filter(|v| v.0 != "null")
    }

    pub fn number(&self, name: &str) -> Option<f32> {
        self.attr(name)?.number().map(|n| n as f32)
    }

    pub fn text(&self, name: &str) -> Option<String> {
        Some(self.attr(name)?.str()?.into_owned())
    }

    /// Un elenco di stringhe.
    pub fn texts(&self, name: &str) -> Vec<String> {
        self.attr(name).map(|l| l.items().filter_map(|i| Some(i.str()?.into_owned())).collect()).unwrap_or_default()
    }

    /// Ha tutti i bit di `flags` in `supported_features`.
    pub fn can(&self, flags: u32) -> bool {
        self.number("supported_features").unwrap_or(0.0) as u32 & flags == flags
    }

    /// Il server la conosce, ma non sa com'è.
    pub fn lost(&self) -> bool {
        self.state == "unavailable"
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub maker: String,
    pub model: String,
    pub area: Option<String>,
}

/// Una riga del registro delle entità.
#[derive(Clone, Debug, Default)]
struct Entry {
    id: String,
    area: Option<String>,
    device: Option<String>,
    /// Ha un nome suo (`en`). Senza, è l'entità principale del suo dispositivo.
    named: bool,
    hidden: bool,
    decimals: Option<u8>,
}

/// Che cosa ha cambiato un messaggio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Nothing,
    /// Gli elenchi: si ridisegna tutto.
    Everything,
    /// Un'entità sola, al suo posto in [`House::entities`].
    One(usize),
    /// Il comando con questo numero è riuscito, o no e perché.
    Answer(u32, Result<(), String>),
}

/// I numeri dei comandi in attesa degli elenchi.
#[derive(Clone, Copy, Debug, Default)]
struct Asked {
    areas: u32,
    devices: u32,
    entries: u32,
    states: u32,
}

#[derive(Default)]
pub struct House {
    /// La versione di Home Assistant.
    pub version: String,
    /// In ordine di `id`.
    pub entities: Vec<Entity>,
    /// In ordine di nome.
    pub areas: Vec<Area>,
    pub devices: Vec<Device>,
    /// Gli stati sono arrivati almeno una volta.
    pub ready: bool,
    entries: Vec<Entry>,
    asked: Asked,
}

/// L'ordine alfabetico come lo legge una persona: senza maiuscole.
pub fn alphabetical(a: &str, b: &str) -> Ordering {
    a.chars().flat_map(char::to_lowercase).cmp(b.chars().flat_map(char::to_lowercase))
}

fn string(j: Json, key: &str) -> Option<String> {
    j.get(key)?.str().map(|s| s.into_owned()).filter(|s| !s.is_empty())
}

/// `2026-12-21T06:32:03.123456+00:00` in secondi dal 1970, col suo fuso.
pub fn seconds(iso: &str) -> Option<i64> {
    let n = |from: usize, to: usize| iso.get(from..to)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || !matches!(iso.as_bytes().get(10), Some(b'T' | b' ')) {
        return None;
    }
    // Giorni dal 1970, col calendario che comincia a marzo (algoritmo di Howard Hinnant, `days_from_civil`).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let rest = iso.get(19..)?;
    let zone = match rest.rfind(['+', '-']) {
        Some(at) => {
            let (h, m) = (rest.get(at + 1..at + 3)?.parse::<i64>().ok()?, rest.get(at + 4..at + 6).and_then(|m| m.parse::<i64>().ok()).unwrap_or(0));
            (h * 3600 + m * 60) * if rest.as_bytes()[at] == b'-' { -1 } else { 1 }
        }
        None => 0,
    };
    Some(days * 86_400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)? - zone)
}

impl House {
    /// Chiede tutto, all'inizio di ogni collegamento. Prima i cambiamenti e poi gli stati: così non se ne perde nessuno.
    pub fn ask(&mut self, line: &Line) {
        line.ask(r#""type":"subscribe_events","event_type":"state_changed""#);
        self.asked = Asked {
            areas: line.ask(r#""type":"config/area_registry/list""#),
            devices: line.ask(r#""type":"config/device_registry/list""#),
            entries: line.ask(r#""type":"config/entity_registry/list_for_display""#),
            states: line.ask(r#""type":"get_states""#),
        };
    }

    /// Mette il dispositivo `device` nell'area `area`, o in nessuna (`config/device_registry/update`, solo per gli
    /// amministratori). Le sue entità con un'area loro restano dove sono, come nella pagina web. Torna il numero del comando.
    pub fn move_device(&self, line: &Line, device: &str, area: Option<&str>) -> u32 {
        line.ask(&format!(r#""type":"config/device_registry/update","device_id":{},"area_id":{}"#, quote(device), area.map_or_else(|| "null".into(), quote)))
    }

    /// Dà all'entità `entity` un'area sua, o nessuna: allora segue il suo dispositivo (`config/entity_registry/update`).
    pub fn move_entity(&self, line: &Line, entity: &str, area: Option<&str>) -> u32 {
        line.ask(&format!(r#""type":"config/entity_registry/update","entity_id":{},"area_id":{}"#, quote(entity), area.map_or_else(|| "null".into(), quote)))
    }

    /// Il server ha detto sì: il dispositivo `device` è nell'area `area`.
    pub fn device_moved(&mut self, device: &str, area: Option<String>) {
        if let Some(d) = self.devices.iter_mut().find(|d| d.id == device) {
            d.area = area;
            self.join();
        }
    }

    /// Il server ha detto sì: l'entità `entity` ha l'area `area` tutta sua, o segue il dispositivo.
    pub fn entity_moved(&mut self, entity: &str, area: Option<String>) {
        if let Ok(k) = self.entries.binary_search_by(|r| r.id.as_str().cmp(entity)) {
            self.entries[k].area = area;
            self.join();
        }
    }

    /// L'area tutta sua dell'entità `entity`. `None`: non è nel registro, e allora non le si può dare un'area.
    pub fn own_area(&self, entity: &str) -> Option<Option<&str>> {
        let k = self.entries.binary_search_by(|r| r.id.as_str().cmp(entity)).ok()?;
        Some(self.entries[k].area.as_deref())
    }

    /// L'area di `entity` è quella del suo dispositivo, e si cambia solo lì: un'entità senza nome suo è la principale del
    /// dispositivo, e il server non le dà un'area sua ("An entity without a name of its own cannot have an area of its
    /// own", `homeassistant/helpers/entity_registry.py`). La pagina web sposta il dispositivo.
    pub fn area_is_device(&self, entity: &str) -> bool {
        self.entries.binary_search_by(|r| r.id.as_str().cmp(entity)).is_ok_and(|k| self.entries[k].device.is_some() && !self.entries[k].named)
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.entities.binary_search_by(|e| e.id.as_str().cmp(id)).ok()
    }

    pub fn message(&mut self, text: &str) -> News {
        let Some(j) = Json::parse(text) else { return News::Nothing };
        match j.get("type").and_then(|t| t.str()).as_deref() {
            Some("auth_ok") => {
                self.version = string(j, "ha_version").unwrap_or_default();
                News::Everything
            }
            Some("event") => self.changed(j),
            Some("result") => {
                let id = j.get("id").and_then(|n| n.number()).unwrap_or(0.0) as u32;
                let good = j.get("success") == Some(Json("true"));
                let list = j.get("result").filter(|_| good);
                let a = self.asked;
                match id {
                    // Un elenco che non arriva (un utente senza permessi) lascia la casa senza quei nomi, e basta.
                    _ if id == a.areas => self.areas = list.map(areas).unwrap_or_default(),
                    _ if id == a.devices => self.devices = list.map(devices).unwrap_or_default(),
                    _ if id == a.entries => self.entries = list.map(entries).unwrap_or_default(),
                    _ if id == a.states => {
                        self.entities = list.map(|l| l.items().filter_map(entity).collect()).unwrap_or_default();
                        self.entities.sort_unstable_by(|a, b| a.id.cmp(&b.id));
                        self.entities.dedup_by(|a, b| a.id == b.id);
                        self.ready = true;
                    }
                    _ if good => return News::Answer(id, Ok(())),
                    _ => return News::Answer(id, Err(j.at(&["error", "message"]).and_then(|m| m.str()).map(|s| s.into_owned()).unwrap_or_default())),
                }
                self.join();
                News::Everything
            }
            _ => News::Nothing,
        }
    }

    /// `state_changed`: un'entità nuova, cambiata o tolta.
    fn changed(&mut self, j: Json) -> News {
        let Some(data) = j.at(&["event", "data"]) else { return News::Nothing };
        let Some(id) = string(data, "entity_id") else { return News::Nothing };
        let new = data.get("new_state").and_then(entity);
        match (self.entities.binary_search_by(|e| e.id.cmp(&id)), new) {
            (Ok(i), Some(mut e)) => {
                let old = &self.entities[i];
                (e.area, e.device, e.hidden, e.decimals) = (old.area, old.device, old.hidden, old.decimals);
                let renamed = e.name != old.name;
                self.entities[i] = e;
                if renamed { News::Everything } else { News::One(i) }
            }
            (Err(i), Some(e)) => {
                self.entities.insert(i, e);
                self.join();
                News::Everything
            }
            (Ok(i), None) => {
                self.entities.remove(i);
                News::Everything
            }
            (Err(_), None) => News::Nothing,
        }
    }

    /// Dà a ogni entità la sua area e il suo dispositivo, dai registri.
    fn join(&mut self) {
        let House { entities, entries, areas, devices, .. } = self;
        let area = |id: &Option<String>| id.as_ref().and_then(|id| areas.iter().position(|a| &a.id == id));
        // I dispositivi si cercano per numero, e sono centinaia: un indice ordinato.
        let mut by_id: Vec<usize> = (0..devices.len()).collect();
        by_id.sort_unstable_by(|&a, &b| devices[a].id.cmp(&devices[b].id));
        for e in entities {
            let Ok(k) = entries.binary_search_by(|r| r.id.cmp(&e.id)) else {
                (e.area, e.device, e.hidden, e.decimals) = (None, None, false, None);
                continue;
            };
            let r = &entries[k];
            e.device = r.device.as_ref().and_then(|d| by_id.binary_search_by(|&i| devices[i].id.cmp(d)).ok()).map(|k| by_id[k]);
            e.area = area(&r.area).or_else(|| e.device.and_then(|d| area(&devices[d].area)));
            (e.hidden, e.decimals) = (r.hidden, r.decimals);
        }
    }
}

fn entity(j: Json) -> Option<Entity> {
    let mut e = Entity { id: string(j, "entity_id")?, ..Entity::default() };
    for (k, v) in j.members() {
        match k {
            "state" => e.state = v.str().map(|s| s.into_owned()).unwrap_or_default(),
            "attributes" => {
                e.attributes = v.0.into();
                e.name = string(v, "friendly_name").unwrap_or_default();
            }
            "last_changed" => e.changed = v.str().and_then(|s| seconds(&s)),
            _ => {}
        }
    }
    if e.name.is_empty() {
        e.name = e.id.clone();
    }
    Some(e)
}

fn areas(l: Json) -> Vec<Area> {
    let mut v: Vec<Area> = l.items().filter_map(|j| Some(Area { id: string(j, "area_id")?, name: string(j, "name")? })).collect();
    v.sort_by(|a, b| alphabetical(&a.name, &b.name));
    v
}

fn devices(l: Json) -> Vec<Device> {
    let mut v: Vec<Device> = l
        .items()
        .filter(|j| string(*j, "disabled_by").is_none())
        .filter_map(|j| {
            Some(Device {
                id: string(j, "id")?,
                name: string(j, "name_by_user").or_else(|| string(j, "name")).unwrap_or_else(|| "—".into()),
                maker: string(j, "manufacturer").unwrap_or_default(),
                model: string(j, "model").unwrap_or_default(),
                area: string(j, "area_id"),
            })
        })
        .collect();
    v.sort_by(|a, b| alphabetical(&a.name, &b.name));
    v
}

/// `list_for_display`: nomi di due lettere, `ei` entità, `ai` area, `di` dispositivo, `ec` categoria, `hb` nascosta, `dp`
/// decimali (`RegistryEntry._as_display_dict` nel codice del server).
fn entries(l: Json) -> Vec<Entry> {
    let mut v: Vec<Entry> = l
        .get("entities")
        .into_iter()
        .flat_map(|l| l.items())
        .filter_map(|j| {
            Some(Entry {
                id: string(j, "ei")?,
                area: string(j, "ai"),
                device: string(j, "di"),
                named: j.get("en").is_some(),
                hidden: j.get("hb") == Some(Json("true")) || j.get("ec").is_some_and(|c| c.0 != "null"),
                decimals: j.get("dp").and_then(|n| n.number()).map(|n| n as u8),
            })
        })
        .collect();
    v.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    v
}

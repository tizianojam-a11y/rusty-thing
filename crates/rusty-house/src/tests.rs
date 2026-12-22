//! Contro un server finto, che risponde come quello vero (Home Assistant 2026.11): dati scritti a mano.

use crate::{
    Trouble,
    control::{self, Control, Dial},
    link::{self, Line},
    login::{self, Step},
    model::{House, News, seconds},
    words,
};
use alloc::{boxed::Box, format, rc::Rc, string::String, vec, vec::Vec};
use core::{
    cell::RefCell,
    future::Future,
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};
use rusty_web::{Connect, Error, Url, Wire, ws};

type Answer = Box<dyn Fn(&str) -> Vec<u8>>;

/// Un server che per ogni richiesta intera arrivata dà una risposta, e tiene l'elenco di ciò che gli hanno detto.
struct Fake {
    heard: Rc<RefCell<Vec<String>>>,
    answer: Rc<Answer>,
}

struct Pipe {
    heard: Rc<RefCell<Vec<String>>>,
    answer: Rc<Answer>,
    ready: Vec<u8>,
}

impl Wire for Pipe {
    async fn read(&mut self, to: &mut [u8]) -> Result<usize, Error> {
        // Un pezzo per volta, e quando non c'è niente si aspetta come farebbe la rete.
        core::future::poll_fn(|_| if self.ready.is_empty() { Poll::Pending } else { Poll::Ready(()) }).await;
        let n = to.len().min(7).min(self.ready.len());
        to[..n].copy_from_slice(&self.ready[..n]);
        self.ready.drain(..n);
        Ok(n)
    }

    async fn write(&mut self, from: &[u8]) -> Result<(), Error> {
        // Le cornici del client sono mascherate: si sciolgono, per leggerle.
        let text = if from[0] == 0x81 {
            let (len, at) = if from[1] & 0x7F == 126 { (u16::from_be_bytes([from[2], from[3]]) as usize, 4) } else { ((from[1] & 0x7F) as usize, 2) };
            let mask = &from[at..at + 4];
            let data: Vec<u8> = from[at + 4..at + 4 + len].iter().enumerate().map(|(i, b)| b ^ mask[i % 4]).collect();
            String::from_utf8(data).unwrap()
        } else {
            String::from_utf8(from.to_vec()).unwrap()
        };
        self.ready.extend((self.answer)(&text));
        self.heard.borrow_mut().push(text);
        Ok(())
    }
}

impl Connect for Fake {
    type Wire = Pipe;
    async fn open(&mut self, _: &Url) -> Result<Pipe, Error> {
        Ok(Pipe { heard: self.heard.clone(), answer: self.answer.clone(), ready: Vec::new() })
    }
    fn now(&self) -> u64 {
        0
    }
}

fn fake(answer: impl Fn(&str) -> Vec<u8> + 'static) -> Fake {
    Fake { heard: Rc::default(), answer: Rc::new(Box::new(answer)) }
}

fn wait<T>(f: impl Future<Output = T>) -> T {
    let mut f = pin!(f);
    for _ in 0..100_000 {
        if let Poll::Ready(r) = f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return r;
        }
    }
    panic!("non finisce mai");
}

fn http(status: u16, body: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}

fn frame(text: &str) -> Vec<u8> {
    let mut f = vec![0x81];
    if text.len() < 126 {
        f.push(text.len() as u8);
    } else {
        f.push(126);
        f.extend((text.len() as u16).to_be_bytes());
    }
    f.extend(text.as_bytes());
    f
}

const BASE: &str = "http://casa.local:8123";

/// Il server del login: la password giusta è `giu"sta`, il codice `123456`.
fn door(two_steps: bool) -> Fake {
    fake(move |ask| {
        let body = ask.split("\r\n\r\n").nth(1).unwrap();
        if ask.starts_with("POST /auth/login_flow HTTP") {
            assert!(body.contains(r#""client_id":"http://casa.local:8123/""#) && body.contains(r#""redirect_uri":"http://casa.local:8123/?auth_callback=1""#));
            http(200, r#"{"type":"form","flow_id":"f1","handler":["homeassistant",null],"data_schema":[],"errors":{},"step_id":"init"}"#)
        } else if ask.starts_with("POST /auth/login_flow/f1 HTTP") {
            let good = body.contains(r#""username":"mario","password":"giu\"sta""#);
            if good && two_steps {
                http(200, r#"{"type":"form","flow_id":"f1","errors":{},"step_id":"mfa"}"#)
            } else if good || body.contains(r#""code":"123456""#) {
                http(200, r#"{"type":"create_entry","flow_id":"f1","result":"c/1","version":1}"#)
            } else {
                http(200, r#"{"type":"form","flow_id":"f1","errors":{"base":"invalid_auth"},"step_id":"init"}"#)
            }
        } else if ask.starts_with("POST /auth/token HTTP") {
            assert!(ask.contains("Content-Type: application/x-www-form-urlencoded") && body.contains("client_id=http%3A%2F%2Fcasa.local%3A8123%2F"));
            if body.contains("grant_type=authorization_code&code=c%2F1&") {
                http(200, r#"{"access_token":"a1","expires_in":1800,"refresh_token":"r1","token_type":"Bearer"}"#)
            } else if body.contains("grant_type=refresh_token&refresh_token=r1&") {
                http(200, r#"{"access_token":"a2","expires_in":1800,"token_type":"Bearer"}"#)
            } else {
                http(400, r#"{"error":"invalid_grant"}"#)
            }
        } else {
            http(404, "")
        }
    })
}

#[test]
fn accesso() {
    let mut c = door(false);
    let flow = wait(login::begin(&mut c, BASE)).unwrap();
    assert_eq!(wait(login::password(&mut c, BASE, &flow, "mario", "no")), Err(Trouble::Wrong));
    let Step::In(t) = wait(login::password(&mut c, BASE, &flow, "mario", "giu\"sta")).unwrap() else { panic!() };
    assert_eq!((t.refresh.as_str(), t.access.as_str()), ("r1", "a1"));
    assert_eq!(wait(login::renew(&mut c, BASE, "r1")).unwrap(), "a2");
    assert_eq!(wait(login::renew(&mut c, BASE, "vecchio")), Err(Trouble::Denied));

    let mut c = door(true);
    let Step::Code(flow) = wait(login::password(&mut c, BASE, "f1", "mario", "giu\"sta")).unwrap() else { panic!() };
    assert_eq!(wait(login::code(&mut c, BASE, &flow, "1")), Err(Trouble::Wrong));
    assert!(matches!(wait(login::code(&mut c, BASE, &flow, " 123456 ")), Ok(Step::In(_))));
}

#[test]
fn indirizzi() {
    let a = login::addresses;
    assert_eq!(a(" casa.local "), ["http://casa.local:8123", "http://casa.local"]);
    assert_eq!(a("http://casa.local:80/lovelace/0"), ["http://casa.local:80"]);
    assert_eq!(a("https://casa.example"), ["https://casa.example", "https://casa.example:8123"]);
    assert_eq!(a("casa.local:"), ["http://casa.local:8123", "http://casa.local"]);
    for bad in ["", "http://", "ftp://casa", "due parole", "casa:porta", "casa\"x"] {
        assert!(a(bad).is_empty(), "{bad}");
    }
}

const STATES: &str = r#"[
{"entity_id":"light.cucina","state":"on","attributes":{"friendly_name":"Luce cucina","brightness":178,"supported_color_modes":["color_temp","hs"],"min_color_temp_kelvin":2200,"max_color_temp_kelvin":6500,"color_temp_kelvin":2700,"hs_color":[28.4,65.0],"supported_features":44},"last_changed":"2026-12-21T06:00:00.5+00:00"},
{"entity_id":"sensor.salotto","state":"21.4567","attributes":{"friendly_name":"Temperatura","unit_of_measurement":"°C","device_class":"temperature"},"last_changed":"2026-12-21T06:00:00+00:00"},
{"entity_id":"climate.casa","state":"heat","attributes":{"friendly_name":"Termostato","hvac_modes":["off","heat"],"min_temp":7,"max_temp":30,"target_temp_step":0.5,"temperature":20.5,"current_temperature":19.8,"target_temp_high":null,"supported_features":385},"last_changed":"x"},
{"entity_id":"lock.porta","state":"locked","attributes":{"friendly_name":"Porta"}},
{"entity_id":"binary_sensor.finestra","state":"off","attributes":{"device_class":"window"}}]"#;

/// Il server dal vivo: dà gli elenchi, e a una luce spenta risponde anche col suo stato nuovo.
fn live() -> Fake {
    fake(|ask| {
        if ask.starts_with("GET /api/websocket HTTP") {
            let key = ask.lines().find_map(|l| l.strip_prefix("Sec-WebSocket-Key: ")).unwrap().trim();
            let mut b = format!("HTTP/1.1 101 X\r\nUpgrade: websocket\r\nConnection: upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n", ws::accept(key)).into_bytes();
            b.extend(frame(r#"{"type":"auth_required","ha_version":"2026.11.3"}"#));
            return b;
        }
        if ask == r#"{"type":"auth","access_token":"a1"}"# {
            return frame(r#"{"type":"auth_ok","ha_version":"2026.11.3"}"#);
        }
        if ask.contains(r#""type":"auth""#) {
            return frame(r#"{"type":"auth_invalid","message":"no"}"#);
        }
        let id = crate::Json(ask).get("id").unwrap().0;
        let good = |r: &str| frame(&format!(r#"{{"id":{id},"type":"result","success":true,"result":{r}}}"#));
        if ask.contains("area_registry") {
            good(r#"[{"area_id":"sala","name":"Salotto"},{"area_id":"cucina","name":"cucina"}]"#)
        } else if ask.contains("device_registry") {
            good(r#"[{"id":"d2","name":"Sonda","name_by_user":null,"area_id":"sala","manufacturer":"Acme","model":"S1","disabled_by":null},{"id":"d1","name":"Lampada","name_by_user":"Faretto","area_id":null,"disabled_by":null}]"#)
        } else if ask.contains("entity_registry") {
            good(r#"{"entity_categories":{"0":"config"},"entities":[{"ei":"sensor.salotto","di":"d2","pl":"x","dp":1},{"ei":"light.cucina","di":"d1","ai":"cucina","pl":"x"},{"ei":"lock.porta","pl":"x","ec":0}]}"#)
        } else if ask.contains("get_states") {
            good(STATES)
        } else if ask.contains(r#""service":"turn_off""#) {
            let mut b = good("{}");
            b.extend(frame(r#"{"id":1,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"light.cucina","old_state":null,"new_state":{"entity_id":"light.cucina","state":"off","attributes":{"friendly_name":"Luce cucina"}}}}}"#));
            b
        } else if ask.contains("call_service") {
            frame(&format!(r#"{{"id":{id},"type":"result","success":false,"error":{{"code":"x","message":"Non si può"}}}}"#))
        } else {
            good("null")
        }
    })
}

/// Fa girare il collegamento per un po', e passa alla casa ciò che arriva.
fn turn(task: &mut Pin<Box<dyn Future<Output = Trouble>>>, line: &Line, house: &mut House) -> Vec<News> {
    let mut news = Vec::new();
    for _ in 0..2000 {
        assert!(task.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending());
        while let Some(m) = line.take() {
            news.push(house.message(&m));
        }
    }
    news
}

#[test]
fn dal_vivo() {
    let mut c = live();
    let heard = c.heard.clone();
    let (line, mut h) = (Rc::new(Line::default()), House::default());
    let l = line.clone();
    let mut task: Pin<Box<dyn Future<Output = Trouble>>> = Box::pin(async move { link::run(&mut c, BASE, "a1", 5, &l).await });
    assert_eq!(turn(&mut task, &line, &mut h), [News::Everything]);
    assert_eq!(h.version, "2026.11.3");
    h.ask(&line);
    turn(&mut task, &line, &mut h);
    assert!(h.ready);
    assert_eq!(h.areas.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["cucina", "Salotto"]);
    assert_eq!(h.devices.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Faretto", "Sonda"]);
    let (light, probe, lock) = (h.find("light.cucina").unwrap(), h.find("sensor.salotto").unwrap(), h.find("lock.porta").unwrap());
    assert_eq!((h.entities[light].area, h.entities[light].device), (Some(0), Some(0)));
    // L'area del sensore è quella del suo dispositivo.
    assert_eq!((h.entities[probe].area, h.entities[probe].device), (Some(1), Some(1)));
    assert!(h.entities[lock].hidden && !h.entities[light].hidden);
    let said = |h: &House, id: &str, english| words::state(&h.entities[h.find(id).unwrap()], english, 0);
    assert_eq!(said(&h, "sensor.salotto", false), "21,5 °C");
    assert_eq!(said(&h, "light.cucina", true), "On · 70%");
    assert_eq!(said(&h, "climate.casa", false), "Riscalda · 19,8°");
    assert_eq!(said(&h, "binary_sensor.finestra", false), "Chiusa");
    assert_eq!(h.entities[light].changed, seconds("2026-12-21T07:00:00+01:00"));

    // Si spegne la luce: il comando arriva, e lo stato nuovo pure.
    let (off, then) = control::tap(&h.entities[light]).unwrap();
    assert_eq!(then, Some("off"));
    let id = off.send(&line, "light.cucina");
    assert_eq!(turn(&mut task, &line, &mut h), [News::Answer(id, Ok(())), News::One(light)]);
    assert_eq!(h.entities[light].state, "off");
    assert_eq!(h.entities[light].area, Some(0));
    assert_eq!(*heard.borrow().last().unwrap(), format!(r#"{{"id":{id},"type":"call_service","domain":"light","service":"turn_off","service_data":{{}},"target":{{"entity_id":"light.cucina"}}}}"#));
    // Un comando rifiutato dice perché.
    let id = control::set(&h.entities[light], Dial::Brightness, 40.4).send(&line, "light.cucina");
    assert_eq!(turn(&mut task, &line, &mut h), [News::Answer(id, Err("Non si può".into()))]);
    assert!(heard.borrow().last().unwrap().contains(r#""service_data":{"brightness_pct":40}"#));
}

#[test]
fn respinti() {
    let mut c = live();
    let line = Rc::new(Line::default());
    assert_eq!(wait(link::run(&mut c, BASE, "scaduto", 5, &line)), Trouble::Denied);
    assert!(line.take().is_none());
}

fn house() -> House {
    let (mut h, line) = (House::default(), Line::default());
    h.ask(&line);
    h.message(&format!(r#"{{"id":5,"type":"result","success":true,"result":{STATES}}}"#));
    assert!(h.ready);
    h
}

#[test]
fn comandi() {
    let h = house();
    let e = |id: &str| &h.entities[h.find(id).unwrap()];
    let dials = |id: &str| control::controls(e(id)).iter().filter_map(|c| if let Control::Slider { what, .. } = c { Some(*what) } else { None }).collect::<Vec<_>>();
    assert_eq!(dials("light.cucina"), [Dial::Brightness, Dial::Kelvin, Dial::Hue, Dial::Saturation]);
    assert_eq!(dials("climate.casa"), [Dial::Temperature]);
    assert_eq!(control::set(e("climate.casa"), Dial::Temperature, 21.5).data, r#""temperature":21.5"#);
    let Some(Control::Buttons { items, .. }) = control::controls(e("climate.casa")).pop() else { panic!() };
    assert_eq!(items.iter().map(|i| (i.0.as_str(), i.1, i.2.data.as_str())).collect::<Vec<_>>(), [("off", false, r#""hvac_mode":"off""#), ("heat", true, r#""hvac_mode":"heat""#)]);
    // Il tocco non apre una serratura; la sua scheda sì.
    assert_eq!(control::tap(e("lock.porta")), None);
    assert_eq!(control::controls(e("lock.porta")).len(), 1);
    assert!(control::controls(e("sensor.salotto")).is_empty());
}

#[test]
fn spostare_fra_le_aree() {
    let (mut h, line) = (House::default(), Line::default());
    h.ask(&line);
    let result = |id: u32, r: &str| format!(r#"{{"id":{id},"type":"result","success":true,"result":{r}}}"#);
    h.message(&result(2, r#"[{"area_id":"sala","name":"Salotto"},{"area_id":"cucina","name":"Cucina"}]"#));
    h.message(&result(3, r#"[{"id":"d1","name":"Lampada","area_id":"cucina","disabled_by":null}]"#));
    h.message(&result(4, r#"{"entities":[{"ei":"light.cucina","di":"d1","en":"Luce"},{"ei":"sensor.salotto","ai":"sala"},{"ei":"switch.presa","di":"d1"}]}"#));
    h.message(&result(5, STATES));
    // Senza nome suo è l'entità principale del dispositivo: la sua area è quella del dispositivo.
    assert!(h.area_is_device("switch.presa"));
    assert!(!h.area_is_device("light.cucina") && !h.area_is_device("sensor.salotto") && !h.area_is_device("climate.casa"));
    let area = |h: &House, id: &str| h.entities[h.find(id).unwrap()].area.map(|a| h.areas[a].name.clone());
    assert_eq!(area(&h, "light.cucina").as_deref(), Some("Cucina"));
    // I comandi come li vuole il server: un'area, o nessuna.
    while line.take_out().is_some() {}
    let n = h.move_device(&line, "d1", Some("sala"));
    assert_eq!(line.take_out().unwrap(), format!(r#"{{"id":{n},"type":"config/device_registry/update","device_id":"d1","area_id":"sala"}}"#));
    h.move_entity(&line, "light.cucina", None);
    assert!(line.take_out().unwrap().ends_with(r#""entity_id":"light.cucina","area_id":null}"#));
    // Il dispositivo si sposta e l'entità lo segue; poi l'entità prende un'area sua.
    h.device_moved("d1", Some("sala".into()));
    assert_eq!(area(&h, "light.cucina").as_deref(), Some("Salotto"));
    assert_eq!(h.own_area("light.cucina"), Some(None));
    h.entity_moved("light.cucina", Some("cucina".into()));
    assert_eq!((area(&h, "light.cucina").as_deref(), h.own_area("light.cucina")), (Some("Cucina"), Some(Some("cucina"))));
    // Senza area: né sua né del dispositivo.
    h.device_moved("d1", None);
    h.entity_moved("light.cucina", None);
    assert_eq!(area(&h, "light.cucina"), None);
    // Chi non è nel registro non si sposta.
    assert_eq!(h.own_area("climate.casa"), None);
}

#[test]
fn messaggi_rotti() {
    let mut h = house();
    for m in ["", "{", "[]", r#"{"type":"event"}"#, r#"{"type":"event","event":{"data":{"entity_id":"light.x","new_state":null}}}"#, r#"{"type":"event","event":{"data":{"entity_id":3}}}"#] {
        assert_eq!(h.message(m), News::Nothing, "{m}");
    }
    let n = h.entities.len();
    h.message(r#"{"type":"event","event":{"data":{"entity_id":"light.a","new_state":{"entity_id":"light.a","state":"on"}}}}"#);
    assert_eq!((h.entities.len(), h.entities[h.find("light.a").unwrap()].name.as_str()), (n + 1, "light.a"));
    h.message(r#"{"type":"event","event":{"data":{"entity_id":"light.a","new_state":null}}}"#);
    assert_eq!(h.entities.len(), n);
    assert_eq!((seconds("1970-01-02T00:00:00Z"), seconds("2026-13-01T00:00:00"), seconds("ciao")), (Some(86_400), None, None));
    assert_eq!((words::ago(0, 7200, false).as_str(), words::ago(7201, 1, true).as_str()), ("2 ore fa", "in 2 hours"));
}

//! L'app intera, dal modulo "Collega" a una luce accesa, su prese vere: un Home Assistant finto su questo PC, e un dito
//! finto che scrive sulla tastiera. Dati scritti a mano.

use house::face::{self, Face};
use rusty_house::{Json, words};
use rusty_sdk::{abi::Input, pc};
use rusty_ui::{Bands, Rect, input::Gesture, keyboard::{Key, Keyboard, Page}};
use std::{
    collections::VecDeque,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
};

/// Ciò che è successo, visto dal server.
type Heard = Arc<Mutex<Vec<String>>>;

fn frame(text: &str) -> Vec<u8> {
    let mut f = vec![0x81];
    match text.len() {
        n @ 0..=125 => f.push(n as u8),
        n => {
            f.push(126);
            f.extend((n as u16).to_be_bytes());
        }
    }
    f.extend(text.as_bytes());
    f
}

/// Un messaggio del client, tolta la maschera.
fn message(s: &mut TcpStream) -> Option<String> {
    let mut h = [0; 2];
    s.read_exact(&mut h).ok()?;
    let mut len = (h[1] & 0x7F) as usize;
    if len == 126 {
        let mut l = [0; 2];
        s.read_exact(&mut l).ok()?;
        len = u16::from_be_bytes(l) as usize;
    }
    let mut mask = [0; 4];
    s.read_exact(&mut mask).ok()?;
    let mut data = vec![0; len];
    s.read_exact(&mut data).ok()?;
    data.iter_mut().enumerate().for_each(|(i, b)| *b ^= mask[i % 4]);
    (h[0] == 0x81).then(|| String::from_utf8(data).unwrap())
}

fn serve(mut s: TcpStream, heard: Heard) {
    let mut ask = Vec::new();
    let mut b = [0];
    while !ask.ends_with(b"\r\n\r\n") {
        if s.read(&mut b).unwrap_or(0) == 0 {
            return;
        }
        ask.push(b[0]);
    }
    let head = String::from_utf8(ask).unwrap();
    let field = |name: &str| head.lines().find_map(|l| l.strip_prefix(name)).map(|v| v.trim().to_string());
    let first = head.lines().next().unwrap().to_string();
    heard.lock().unwrap().push(first.clone());
    if first.starts_with("GET /api/websocket") {
        let key = field("Sec-WebSocket-Key:").unwrap();
        s.write_all(format!("HTTP/1.1 101 X\r\nUpgrade: websocket\r\nConnection: upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n", rusty_web::ws::accept(&key)).as_bytes()).unwrap();
        s.write_all(&frame(r#"{"type":"auth_required","ha_version":"2026.11.3"}"#)).unwrap();
        while let Some(m) = message(&mut s) {
            heard.lock().unwrap().push(m.clone());
            if m.contains(r#""type":"auth""#) {
                assert!(m.contains(r#""access_token":"breve""#));
                s.write_all(&frame(r#"{"type":"auth_ok","ha_version":"2026.11.3"}"#)).unwrap();
                continue;
            }
            let id = Json(&m).get("id").unwrap().0.to_string();
            let result = if m.contains("area_registry") {
                r#"[{"area_id":"sala","name":"Salotto"},{"area_id":"cucina","name":"Cucina"}]"#
            } else if m.contains("device_registry/list") {
                r#"[{"id":"d1","name":"Faretto","area_id":"sala","disabled_by":null}]"#
            } else if m.contains("entity_registry/list") {
                r#"{"entities":[{"ei":"light.sala","di":"d1","en":"Lampada"}]}"#
            } else if m.contains("get_states") {
                r#"[{"entity_id":"light.sala","state":"off","attributes":{"friendly_name":"Lampada"}},{"entity_id":"sun.sun","state":"above_horizon","attributes":{"friendly_name":"Sole"}}]"#
            } else {
                "null"
            };
            s.write_all(&frame(&format!(r#"{{"id":{id},"type":"result","success":true,"result":{result}}}"#))).unwrap();
            if m.contains("call_service") {
                s.write_all(&frame(r#"{"id":1,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"light.sala","new_state":{"entity_id":"light.sala","state":"on","attributes":{"friendly_name":"Lampada"}}}}}"#)).unwrap();
            }
        }
        return;
    }
    let mut body = vec![0; field("Content-Length:").map_or(0, |n| n.parse().unwrap())];
    s.read_exact(&mut body).unwrap();
    let body = String::from_utf8(body).unwrap();
    let answer = if first.starts_with("POST /auth/login_flow HTTP") {
        r#"{"type":"form","flow_id":"f1","errors":{},"step_id":"init"}"#
    } else if first.starts_with("POST /auth/login_flow/f1") {
        if body.contains(r#""username":"Mario","password":"a:1""#) { r#"{"type":"create_entry","result":"codice"}"# } else { r#"{"type":"form","errors":{"base":"invalid_auth"},"step_id":"init"}"# }
    } else {
        assert!(body.contains("code=codice"));
        r#"{"access_token":"breve","refresh_token":"lungo","expires_in":1800}"#
    };
    s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{answer}", answer.len()).as_bytes()).unwrap();
}

enum Act {
    Tap(i32, i32),
    /// Aspetta che il server abbia sentito questo, e poi ancora qualche giro perché l'app lo mostri.
    Until(&'static str),
    Photo(&'static str),
}

struct Finger {
    acts: VecDeque<Act>,
    down: bool,
    calm: u32,
    heard: Heard,
    last: Vec<u16>,
    turns: u32,
}

impl pc::Board for Finger {
    fn show(&mut self, frame: &[u16]) -> bool {
        self.last = frame.to_vec();
        true
    }

    fn input(&mut self) -> Input {
        self.turns += 1;
        assert!(self.turns < 1500, "l'app si è fermata: {:?}", self.heard.lock().unwrap());
        let mut i = Input::default();
        if self.calm > 0 {
            self.calm -= 1;
            return i;
        }
        match self.acts.front() {
            Some(Act::Tap(x, y)) => {
                if !self.down {
                    (i.count, i.fingers[0].x, i.fingers[0].y) = (1, *x as _, *y as _);
                } else {
                    self.acts.pop_front();
                }
                self.down = !self.down;
            }
            Some(Act::Until(what)) => {
                if self.heard.lock().unwrap().iter().any(|h| h.contains(what)) {
                    self.acts.pop_front();
                    self.calm = 20;
                }
            }
            Some(Act::Photo(name)) => {
                if let Ok(dir) = std::env::var("RUSTY_FOTO") {
                    let mut out = b"P6\n1024 600\n255\n".to_vec();
                    self.last.iter().for_each(|p| out.extend([((p >> 11) << 3) as u8, (((p >> 5) & 63) << 2) as u8, ((p & 31) << 3) as u8]));
                    std::fs::write(std::path::Path::new(&dir).join(name), out).unwrap();
                }
                self.acts.pop_front();
            }
            None => {}
        }
        i
    }
}

fn middle(r: Rect) -> Act {
    Act::Tap(r.x + r.w / 2, r.y + r.h / 2)
}

/// I tocchi che scrivono `text`: una tastiera gemella sa in che pagina si trova quella dell'app.
fn write(k: &mut Keyboard, acts: &mut VecDeque<Act>, text: &str) {
    let mut press = |k: &mut Keyboard, key: Key| {
        let r = k.find(key)?;
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        let mut d = Bands::NONE;
        k.touch(Gesture::Down { x, y }, 0, &mut d);
        k.touch(Gesture::Up, 0, &mut d);
        acts.push_back(Act::Tap(x, y));
        Some(())
    };
    for c in text.chars() {
        let low = c.to_ascii_lowercase();
        if k.find(Key::Char(low)).is_none() {
            let to = if k.find(Key::Go(Page::Symbols)).is_some() { Page::Symbols } else { Page::Letters };
            press(k, Key::Go(to)).unwrap();
        }
        if low != c {
            press(k, Key::Shift).unwrap();
        }
        press(k, Key::Char(low)).unwrap();
    }
}

#[test]
fn dalla_password_alla_luce() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let heard = Heard::default();
    let there = heard.clone();
    thread::spawn(move || {
        for s in listener.incoming() {
            let h = there.clone();
            thread::spawn(move || serve(s.unwrap(), h));
        }
    });
    let mut acts = VecDeque::new();
    let mut k = Keyboard::new(face::H - Keyboard::HEIGHT);
    write(&mut k, &mut acts, &format!("127.0.0.1:{port}"));
    acts.push_back(middle(face::field(1)));
    write(&mut k, &mut acts, "Mario");
    acts.push_back(middle(face::field(2)));
    write(&mut k, &mut acts, "a:1");
    acts.push_back(Act::Photo("vera-collega.ppm"));
    acts.push_back(middle(face::CONNECT));
    acts.push_back(Act::Until("get_states"));
    acts.push_back(Act::Photo("vera-aree.ppm"));
    // Il primo gruppo è il salotto, e dentro c'è solo la lampada: si tocca la sua icona.
    let first = Face::new(rusty_ui::strings::Lang::It).cell(0);
    acts.push_back(Act::Tap(first.x + 150, first.y + 40));
    acts.push_back(middle(Face::knob(first)));
    acts.push_back(Act::Until("call_service"));
    acts.push_back(Act::Photo("vera-luce.ppm"));
    // Il faretto in cucina: dal suo dispositivo, primo riquadro l'area; nella scelta, Cucina, Salotto.
    let f = Face::new(rusty_ui::strings::Lang::It);
    acts.push_back(middle(face::rail_item(1)));
    acts.push_back(middle(f.cell(0)));
    acts.push_back(Act::Photo("vera-dispositivo.ppm"));
    acts.push_back(middle(f.cell(0)));
    acts.push_back(Act::Photo("vera-scelta.ppm"));
    acts.push_back(middle(f.cell(0)));
    acts.push_back(Act::Until("device_registry/update"));
    acts.push_back(Act::Photo("vera-spostato.ppm"));
    // La lampada sola torna in salotto: dalla sua scheda. Nella scelta: come il dispositivo, Cucina, Salotto.
    acts.push_back(middle(f.cell(1)));
    let sheet = face::Open { controls: house_controls(), area: Some("Cucina".into()), ..face::Open::default() };
    let (r, _) = sheet.lay(false).0.into_iter().find(|p| p.1 == face::What::Area).unwrap();
    acts.push_back(middle(face::area_button(r, "Cucina")));
    acts.push_back(Act::Photo("vera-scelta-luce.ppm"));
    acts.push_back(middle(f.cell(2)));
    acts.push_back(Act::Until("entity_registry/update"));
    acts.push_back(Act::Photo("vera-luce-spostata.ppm"));
    acts.push_back(middle(face::EXIT));
    let board = Finger { acts, down: false, calm: 5, heard: heard.clone(), last: Vec::new(), turns: 0 };
    assert_eq!(pc::run(house::main, 0, Box::new(board)), 0);
    let heard = heard.lock().unwrap();
    assert!(heard.iter().any(|h| h.contains(r#""domain":"light","service":"turn_on""#) && h.contains(r#""entity_id":"light.sala""#)), "{heard:?}");
    assert!(heard.iter().any(|h| h.ends_with(r#""type":"config/device_registry/update","device_id":"d1","area_id":"cucina"}"#)), "{heard:?}");
    assert!(heard.iter().any(|h| h.ends_with(r#""type":"config/entity_registry/update","entity_id":"light.sala","area_id":"sala"}"#)), "{heard:?}");
    // Il sistema tiene l'indirizzo e il refresh token, mai la password.
    let mut room = [0; 200];
    let n = pc::kept(&mut room).unwrap();
    assert_eq!(std::str::from_utf8(&room[..n]).unwrap(), format!("http://127.0.0.1:{port}\nlungo"));
    assert_eq!(words::domain("light", false), "Luci");
}

/// I comandi della scheda della lampada, accesa: per sapere dove sta la riga dell'area.
fn house_controls() -> Vec<rusty_house::control::Control> {
    vec![rusty_house::control::Control::Switch(true)]
}

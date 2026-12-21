//! L'app senza rete: una casa finta, il dito e il controller. Dati scritti a mano.

use super::*;
use alloc::vec;
use rusty_ui::theme::DARK;

const STATES: &str = r#"[
{"entity_id":"light.cucina","state":"on","attributes":{"friendly_name":"Faretti cucina","brightness":178,"supported_color_modes":["color_temp","hs"],"min_color_temp_kelvin":2200,"max_color_temp_kelvin":6500,"color_temp_kelvin":2700,"hs_color":[28.4,65.0],"supported_features":44},"last_changed":"2026-12-21T06:00:00+00:00"},
{"entity_id":"light.sala","state":"off","attributes":{"friendly_name":"Lampada del divano","supported_color_modes":["onoff"]},"last_changed":"2026-12-21T06:00:00+00:00"},
{"entity_id":"switch.forno","state":"unavailable","attributes":{"friendly_name":"Presa forno"}},
{"entity_id":"sensor.sala","state":"21.4567","attributes":{"friendly_name":"Temperatura sala","unit_of_measurement":"°C","device_class":"temperature"},"last_changed":"2026-12-21T06:00:00+00:00"},
{"entity_id":"climate.casa","state":"heat","attributes":{"friendly_name":"Termostato","hvac_modes":["off","heat","auto"],"preset_modes":["home","away","sleep"],"preset_mode":"home","min_temp":7,"max_temp":30,"target_temp_step":0.5,"temperature":20.5,"current_temperature":19.8,"supported_features":401}},
{"entity_id":"cover.sala","state":"open","attributes":{"friendly_name":"Tapparella sala","current_position":60,"supported_features":15}},
{"entity_id":"lock.porta","state":"locked","attributes":{"friendly_name":"Porta di casa"}},
{"entity_id":"binary_sensor.finestra","state":"off","attributes":{"friendly_name":"Finestra bagno","device_class":"window"}},
{"entity_id":"scene.film","state":"unknown","attributes":{"friendly_name":"Film"}},
{"entity_id":"automation.notte","state":"on","attributes":{"friendly_name":"Buonanotte","last_triggered":"2026-12-20T22:30:00+00:00"}}]"#;

fn home() -> Home {
    let mut h = Home::new(0);
    h.face = Face::new(Lang::It);
    h.pass = Some(("http://casa.local:8123".into(), "r".into()));
    h.now = rusty_house::model::seconds("2026-12-21T09:00:00+00:00").unwrap();
    // Niente rete: si fa finta di essere già collegati.
    h.retry = u64::MAX;
    h.hear(r#"{"type":"auth_ok","ha_version":"2026.11.3"}"#, now());
    h.hear(r#"{"id":2,"type":"result","success":true,"result":[{"area_id":"sala","name":"Salotto"},{"area_id":"cucina","name":"Cucina"}]}"#, now());
    h.hear(r#"{"id":3,"type":"result","success":true,"result":[{"id":"d1","name":"Faretti","manufacturer":"Acme","model":"L1","area_id":"cucina"}]}"#, now());
    h.hear(r#"{"id":4,"type":"result","success":true,"result":{"entities":[{"ei":"light.cucina","di":"d1"},{"ei":"light.sala","ai":"sala"},{"ei":"sensor.sala","ai":"sala","dp":1},{"ei":"cover.sala","ai":"sala"},{"ei":"climate.casa","ai":"sala"}]}}"#, now());
    h.hear(&alloc::format!(r#"{{"id":5,"type":"result","success":true,"result":{STATES}}}"#), now());
    h
}

fn touch(h: &mut Home, r: Rect) {
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    assert!(h.gesture(Gesture::Down { x, y }, now()) && h.gesture(Gesture::Up, now()));
}

fn place(h: &Home, title: &str) -> usize {
    h.face.cells.iter().position(|c| c.title == title).unwrap_or_else(|| panic!("{title} non c'è"))
}

fn part(h: &Home, what: What) -> Rect {
    h.face.open.as_ref().unwrap().lay(false).0.into_iter().find(|p| p.1 == what).unwrap().0
}

fn dai_gruppi_alla_luce() {
    let mut h = home();
    assert_eq!(h.face.cells.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Cucina", "Salotto", "Senza area"]);
    assert_eq!(h.face.cells[0].detail, "1 cosa · 1 attiva");
    let r = h.face.cell(place(&h, "Salotto"));
    touch(&mut h, r);
    assert_eq!(h.face.inside.as_deref(), Some("Salotto"));
    // Il cerchio accende subito, e il server deve ancora rispondere.
    let i = place(&h, "Lampada del divano");
    let r = Face::knob(h.face.cell(i));
    touch(&mut h, r);
    assert!(h.face.cells[i].on && h.face.open.is_none());
    let call = h.hopes[0].call;
    // Il server rifiuta: torna spenta, e lo dice.
    h.hear(&alloc::format!(r#"{{"id":{call},"type":"result","success":false,"error":{{"message":"no"}}}}"#), now());
    assert!(!h.face.cells[i].on && h.face.toast.is_some() && h.hopes.is_empty());
    // Di nuovo, e stavolta conferma.
    touch(&mut h, r);
    h.hear(r#"{"id":1,"type":"event","event":{"data":{"entity_id":"light.sala","new_state":{"entity_id":"light.sala","state":"on","attributes":{"friendly_name":"Lampada del divano"}}}}}"#, now());
    assert!(h.face.cells[i].on && h.hopes.is_empty());
    // Il resto del riquadro apre la scheda; la freccia torna indietro.
    let r = h.face.cell(i);
    touch(&mut h, Rect::new(r.x + 100, r.y, 100, r.h));
    assert_eq!(h.face.open.as_ref().unwrap().name, "Lampada del divano");
    touch(&mut h, face::BACK);
    assert!(h.face.open.is_none() && h.face.inside.is_some());
    touch(&mut h, face::BACK);
    assert!(h.face.inside.is_none());
    assert!(!h.tap(face::EXIT.x + 5, face::EXIT.y + 5));
}

fn regolare() {
    let mut h = home();
    h.go(Page::Types);
    let i = place(&h, "Luci");
    h.open(i);
    let i = place(&h, "Faretti cucina");
    h.open(i);
    // La luminosità sta al 70%: si trascina in fondo, e parte una sola chiamata.
    let t = face::track(part(&h, What::Dial(1)));
    let y = t.y + 20;
    h.gesture(Gesture::Down { x: t.x + 100, y }, now());
    h.gesture(Gesture::Move { x: t.right() + 40, y }, now());
    assert_eq!(h.face.open.as_ref().unwrap().wanted, Some((Dial::Brightness, 100.0)));
    assert!(h.send_at.is_none());
    h.gesture(Gesture::Up, now());
    assert!(h.send_at.is_none() && h.forget_at != u64::MAX);
    // La conferma del server prende il posto di ciò che si voleva.
    h.hear(r#"{"id":1,"type":"event","event":{"data":{"entity_id":"light.cucina","new_state":{"entity_id":"light.cucina","state":"on","attributes":{"brightness":255,"supported_color_modes":["brightness"],"friendly_name":"Faretti cucina"}}}}}"#, now());
    let o = h.face.open.as_ref().unwrap();
    assert_eq!((o.wanted, o.state.as_str()), (None, "Acceso · 100%"));

    // Il termostato: due tocchi su più, mezzo grado l'uno, raccolti in una chiamata sola.
    h.go(Page::Types);
    let i = place(&h, "Clima");
    h.open(i);
    h.open(0);
    let i = h.face.open.as_ref().unwrap().controls.iter().position(|c| matches!(c, Control::Slider { what: Dial::Temperature, .. })).unwrap();
    let more = face::plus(part(&h, What::Dial(i)));
    touch(&mut h, more);
    touch(&mut h, more);
    assert_eq!(h.face.open.as_ref().unwrap().wanted, Some((Dial::Temperature, 21.5)));
    assert!(h.send_at.is_some());
    h.settle();
    assert!(h.send_at.is_none());
}

fn collegarsi() {
    let mut h = home();
    h.show_form(None);
    let f = h.face.form.as_ref().unwrap();
    // L'indirizzo di prima resta, e si scrive il nome.
    assert_eq!((f.text[0].as_str(), f.which, f.full()), ("http://casa.local:8123", 1, false));
    for c in "mario".chars() {
        h.type_key(KeyEvent::Char(c));
    }
    h.type_key(KeyEvent::Enter);
    assert_eq!(h.face.form.as_ref().unwrap().which, 2);
    h.type_key(KeyEvent::Char('x'));
    h.face.form.as_mut().unwrap().text[0] = "due parole".into();
    h.submit();
    assert_eq!(h.face.form.as_ref().unwrap().note, Some(h.face.words.bad_address));
    h.entered(Err(Trouble::Wrong));
    assert_eq!(h.face.form.as_ref().unwrap().note, Some(h.face.words.wrong));
    h.entered(Ok(("http://casa.local".into(), Door::Code("f".into()))));
    let f = h.face.form.as_ref().unwrap();
    assert!(f.code && f.fields() == 1 && f.text.iter().all(|t| t.is_empty()));
}

fn col_controller() {
    use rusty_hal::button as b;
    let mut h = home();
    for s in [Step::Across(1), Step::Across(1), Step::Press(b::A), Step::Press(b::A)] {
        assert!(h.step(s));
    }
    assert!(h.face.open.is_some());
    assert!(h.step(Step::Press(b::B)) && h.face.open.is_none());
    assert!(h.step(Step::Press(b::B)) && h.face.inside.is_none());
    assert!(h.step(Step::Press(b::B)));
    assert!(!h.step(Step::Press(b::B)));
    // Ogni pagina, ogni riquadro, ogni verso: mai un panico.
    for page in Page::ALL {
        h.go(page);
        for s in [Step::Across(1), Step::Left(1), Step::Press(b::A), Step::Across(1), Step::Left(1), Step::Left(1), Step::Right(1), Step::Across(-1), Step::Left(-1), Step::Press(b::B)] {
            h.step(s);
        }
        h.face.sure = false;
    }
}

/// Le scritte ci stanno, nelle due lingue.
#[test]
fn scritte() {
    use rusty_ui::font::{BODY, SMALL};
    for w in &face::WORDS {
        for t in w.pages {
            assert!(BODY.width(t.chars()) <= 160, "{t}: {}", BODY.width(t.chars()));
        }
        for t in w.fields {
            assert!(SMALL.width(t.chars()) <= 320, "{t}");
        }
        for t in [w.bad_address, w.no_server, w.not_house, w.wrong, w.wrong_code, w.denied] {
            assert!(BODY.width(t.chars()) <= 730, "{t}: {}", BODY.width(t.chars()));
        }
        assert!(SMALL.width(w.intro.chars()) <= 730 && SMALL.width(w.again.chars()) <= 166);
        assert!(BODY.width(w.connecting.chars()) <= 224 && BODY.width(w.forget_sure.chars()) <= 400 && BODY.width(w.forget.chars()) <= 400);
    }
}

/// Un'app per processo: le prove che toccano il sistema finto girano una dopo l'altra, dentro la stessa.
#[test]
fn tutte() {
    struct Blank;
    impl rusty_sdk::pc::Board for Blank {
        fn show(&mut self, _: &[u16]) -> bool {
            true
        }
        fn input(&mut self) -> rusty_sdk::abi::Input {
            Default::default()
        }
    }
    fn all(_: App) {
        dai_gruppi_alla_luce();
        regolare();
        collegarsi();
        col_controller();
        foto();
    }
    assert_eq!(rusty_sdk::pc::run(all, 0, Box::new(Blank)), 0);
}

/// `RUSTY_FOTO=<cartella>` scrive le schermate in PPM, per guardarle.
fn foto() {
    let Ok(dir) = std::env::var("RUSTY_FOTO") else { return };
    let shot = |h: &Home, name: &str| {
        let (w, t) = (face::W, face::H);
        let mut buf = vec![0u16; (w * t) as usize];
        h.face.paint(&mut Painter::new(&mut buf, w as usize, 0, &DARK));
        let mut out = alloc::format!("P6\n{w} {t}\n255\n").into_bytes();
        for p in buf {
            out.extend([((p >> 11) << 3) as u8, (((p >> 5) & 63) << 2) as u8, ((p & 31) << 3) as u8]);
        }
        std::fs::write(std::path::Path::new(&dir).join(name), out).unwrap();
    };
    let mut h = home();
    h.face.focus = Some(Focus::Cell(1));
    shot(&h, "casa-aree.ppm");
    h.face.focus = None;
    h.open(1);
    shot(&h, "casa-salotto.ppm");
    h.go(Page::Types);
    shot(&h, "casa-tipi.ppm");
    let i = place(&h, "Luci");
    h.open(i);
    let i = place(&h, "Faretti cucina");
    h.open(i);
    shot(&h, "casa-luce.ppm");
    h.go(Page::Types);
    let i = place(&h, "Clima");
    h.open(i);
    h.open(0);
    shot(&h, "casa-clima.ppm");
    h.go(Page::Server);
    shot(&h, "casa-server.ppm");
    h.show_form(Some(h.face.words.not_house));
    let f = h.face.form.as_mut().unwrap();
    f.text = ["casa.local".into(), "mario".into(), "segreta".into()];
    f.which = 2;
    shot(&h, "casa-collega.ppm");
}

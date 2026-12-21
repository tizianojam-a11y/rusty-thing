//! Un film troppo grande per il tablet: lo dice, e si torna indietro.

mod robot;

use robot::{Robot, put, ready};
use rusty_sdk::{App, files, pc::Reader};

fn main(app: App) {
    files::wait(put("1/grande.mp4", include_bytes!("films/grande.mp4"))).unwrap();
    ready();
    foto::video(app);
}

#[test]
fn grande() {
    let (r, app) = Robot::open(Reader::blank(64), main, "1/grande.mp4");
    r.still();
    r.save("film-grande");
    // La scritta sotto il tasto.
    let s = r.0.lock().unwrap();
    let bright = s.frame[380 * 1024..420 * 1024].iter().filter(|&&p| p >> 11 > 16).count();
    drop(s);
    assert!(bright > 200, "{bright} punti chiari");
    r.finger(Some((52, 52)), 60);
    r.finger(None, 60);
    assert_eq!(app.join().unwrap(), 0);
}

//! Video sul PC: un video MJPEG fatto qui, come quelli della camera; la galleria, la vista, il lettore che va.

mod robot;

use robot::{Robot, put, ready};
use rusty_sdk::{App, files, pc::Reader};
use std::{thread, time::Duration};

/// Un quadro 644 × 364: una palla che attraversa lo schermo.
fn frame(i: u32) -> Vec<u8> {
    let (w, h) = (644u32, 364u32);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    let (bx, by) = (40.0 + i as f32 * 20.0, 180.0);
    for y in 0..h {
        for x in 0..w {
            let d = (x as f32 - bx).hypot(y as f32 - by);
            let c = if d < 40.0 { [250.0, 140.0, 40.0] } else { [20.0 + y as f32 * 0.2, 40.0, 90.0 + x as f32 * 0.1] };
            rgb.extend(c.map(|c| c as u8));
        }
    }
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 80).encode(&rgb, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

/// Un AVI come lo scrive l'app.
fn movie(frames: u32) -> Vec<u8> {
    let mut ix = foto::avi::Index::default();
    let mut movi = Vec::new();
    for i in 0..frames {
        let j = frame(i);
        let (c, pad) = foto::avi::chunk(j.len() as u32);
        ix.add(j.len() as u32, i as u64 * foto::avi::FRAME_US);
        movi.extend(c);
        movi.extend(&j);
        movi.extend(std::iter::repeat_n(0, pad));
    }
    let mut file = foto::avi::head(644, 364, ix.frames(), ix.movi, ix.biggest).to_vec();
    file.extend(movi);
    file.extend(ix.tail());
    file
}

fn main(app: App) {
    files::wait(async {
        files::make_folder("1/Video").await.unwrap();
        put("1/Video/2026-12-17 22.04.29.avi", &movie(30)).await.unwrap();
    });
    ready();
    foto::video(app);
}

#[test]
fn videos() {
    let (robot, app) = Robot::start(Reader::blank(64), false, main);
    let r = &robot;
    r.save("video-camera");
    r.tap(95, 294);
    thread::sleep(Duration::from_millis(1000));
    r.still();
    r.save("video-galleria");
    r.tap(140, 170);
    thread::sleep(Duration::from_millis(800));
    r.still();
    r.save("video-vista");
    // Il tasto al centro: parte.
    r.finger(Some((512, 300)), 60);
    r.finger(None, 60);
    thread::sleep(Duration::from_millis(450));
    r.save("video-va");
    // Un secondo di video: finisce e si ferma col tasto per rivederlo.
    thread::sleep(Duration::from_millis(1500));
    r.still();
    r.save("video-fine");
    r.tap(52, 52);
    r.tap(52, 52);
    assert_eq!(app.join().unwrap(), 0);
}

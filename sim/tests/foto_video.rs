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

/// Il campione del suono finto.
const TONE: i16 = 1234;

/// Un AVI come lo scrive l'app, col suono del microfono.
/// Il riempitivo che l'app mette dopo ogni pezzo, perché il prossimo cominci a un blocco della microSD.
fn pad_to_block(movi: &mut Vec<u8>) {
    let mut z = vec![0; foto::avi::junk(movi.len())];
    if !z.is_empty() {
        foto::avi::fill_junk(&mut z);
    }
    movi.extend(z);
}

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
        pad_to_block(&mut movi);
        // Il suono di un quadro, come lo scrive la camera: 1600 campioni, qui tutti uguali per riconoscerli.
        let pcm: Vec<u8> = std::iter::repeat_n(TONE.to_le_bytes(), 1600).flatten().collect();
        ix.add_sound(pcm.len() as u32);
        movi.extend(foto::avi::sound_chunk(pcm.len() as u32));
        movi.extend(pcm);
        pad_to_block(&mut movi);
    }
    let mut file = foto::avi::head(644, 364, &ix).to_vec();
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
    // Il suono del video è passato al nastro.
    let tape = rusty_sdk::pc::TAPE.lock().unwrap();
    assert!(tape.len() >= 24_000, "sul nastro {} campioni", tape.len());
    assert!(tape.iter().all(|&s| s == TONE));
    drop(tape);
    r.tap(52, 52);
    r.tap(52, 52);
    assert_eq!(app.join().unwrap(), 0);
}

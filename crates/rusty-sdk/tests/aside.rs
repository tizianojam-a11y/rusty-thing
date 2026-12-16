//! Un lavoro lungo sul secondo filo mentre il primo disegna: nessuno dei due aspetta l'altro, e nessun quadro si perde.
#![cfg(feature = "alloc")]

use rusty_sdk::{
    App, Picture,
    abi::Input,
    aside::{self, Shared},
    now, pc, wait_until,
};

struct Screen;

impl pc::Board for Screen {
    fn show(&mut self, frame: &[u16]) -> bool {
        let first = frame[0];
        assert!(frame.iter().enumerate().all(|(i, p)| *p == first.wrapping_add((i / 1024) as u16)), "un quadro a metà");
        true
    }
    fn input(&mut self) -> Input {
        Input::default()
    }
}

struct Rows(u16);

impl Picture for Rows {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        for (i, row) in rows.chunks_exact_mut(width).enumerate() {
            row.fill(self.0.wrapping_add((y + i) as u16));
        }
    }
}

#[derive(Default)]
struct Talk {
    asked: Vec<u64>,
    answers: Vec<(u64, u64)>,
}

static TALK: Shared<Talk> = Shared::new(Talk { asked: Vec::new(), answers: Vec::new() });

fn sum(n: u64) -> u64 {
    (0..n * 1_000_000).fold(0, |a, b| std::hint::black_box(a ^ b))
}

fn main(mut app: App) {
    aside::start(|side| {
        loop {
            match TALK.with(|t| t.asked.pop()) {
                Some(n) => {
                    let answer = side.work(|| sum(n));
                    TALK.with(|t| t.answers.push((n, answer)));
                    side.ring();
                }
                None => side.rest(),
            }
        }
    });
    let (mut frame, mut during) = (0u16, 0);
    for round in 0..20 {
        TALK.with(|t| t.asked = vec![30, 20, 1]);
        aside::ring();
        while TALK.with(|t| t.answers.len()) < 3 {
            app.screen.draw(&Rows(frame), 0..app.screen.bands());
            app.screen.show();
            (frame, during) = (frame.wrapping_add(1), during + 1);
        }
        for (n, answer) in TALK.with(|t| std::mem::take(&mut t.answers)) {
            assert_eq!(answer, sum(n));
        }
        // E senza lavoro il secondo filo torna ad aiutare.
        for _ in 0..round {
            app.screen.draw(&Rows(frame), 0..app.screen.bands());
            app.screen.show();
            frame = frame.wrapping_add(1);
        }
    }
    assert!(during > 20, "solo {during} quadri durante i conti");
    // Una risposta sveglia chi dorme.
    TALK.with(|t| t.asked.push(1));
    aside::ring();
    let start = now();
    while TALK.with(|t| t.answers.is_empty()) {
        wait_until(start + 5_000_000);
        assert!(now() < start + 5_000_000, "nessuno ha chiamato");
    }
}

#[test]
fn long_work_and_drawing_go_together() {
    assert_eq!(pc::run(main, false, Box::new(Screen)), 0);
}

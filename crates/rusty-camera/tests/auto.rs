//! Una stanza finta davanti a un sensore finto: si prova che esposizione e bianco arrivino, e si fermino.

use rusty_camera::*;

const SENSOR: Sensor = Sensor { line_ns: 28_502, lines_min: 4, lines_max: 1156, lines_slow: 2320, analog_max: 248, digital_max: 4096 };

/// Che cosa misurerebbe l'hardware: `lux` è la luce media con una riga e guadagno 1, in milionesimi.
fn look_at(lux: u64, light: &Light, p: &Plan) -> Reading {
    let amount = p.lines as u64 * p.analog as u64 * p.digital as u64 / (16 * 1024);
    let mean = (lux * amount / 1_000_000).min(255) as u8;
    let n = 100_000;
    Reading { light: [mean; 25], white: n, sums: [n * light.white.0 as u32 / 32, n * 32, n * light.white.1 as u32 / 32] }
}

fn first() -> Plan {
    Auto::new(SENSOR).step(&Reading::default(), &Look::default())
}

#[test]
fn every_room_is_reached_and_then_nothing_moves() {
    // Dal sole diretto a una stanza in penombra.
    for lux in [2_000_000u64, 500_000, 60_000, 8_000, 3_500, 1_700] {
        for light in &LIGHTS {
            let mut auto = Auto::new(SENSOR);
            let mut plan = first();
            for _ in 0..30 {
                plan = auto.step(&look_at(lux, light, &plan), &Look::default());
            }
            let seen = look_at(lux, light, &plan).light[0] as i32;
            assert!((40..=53).contains(&seen), "luce {lux}: {seen} con {plan:?}");
            let still = plan;
            for _ in 0..20 {
                plan = auto.step(&look_at(lux, light, &plan), &Look::default());
                assert_eq!(plan, still, "a scena ferma non si deve muovere niente");
            }
            // Il bianco di questa luce torna bianco, entro il 3%.
            for (gain, seen) in [(plan.gains[0], light.white.0), (plan.gains[2], light.white.1)] {
                let out = gain as i32 * seen / 1024;
                assert!((248..=264).contains(&out) || gain == 256, "{} K: {out}", light.temperature);
            }
            assert!((plan.temperature as i32 - light.temperature as i32).abs() < 120, "{} K visti come {}", light.temperature, plan.temperature);
        }
    }
}

#[test]
fn lamps_do_not_draw_bands() {
    let mut auto = Auto::new(SENSOR);
    let mut plan = first();
    for _ in 0..30 {
        plan = auto.step(&look_at(20_000, &LIGHTS[1], &plan), &Look::default());
        let ns = plan.lines as u32 * SENSOR.line_ns;
        // Un multiplo di 10 ms, entro una riga; oppure meno di 10 ms, quando c'è troppa luce.
        assert!(ns < 10_000_000 || ns % 10_000_000 < SENSOR.line_ns || ns % 10_000_000 > 10_000_000 - SENSOR.line_ns, "{plan:?}");
    }
}

#[test]
fn gain_comes_only_when_time_is_over() {
    for lux in [500_000u64, 60_000, 20_000, 8_000, 3_500, 1_500, 300] {
        let mut auto = Auto::new(SENSOR);
        let mut plan = first();
        for _ in 0..30 {
            plan = auto.step(&look_at(lux, &LIGHTS[4], &plan), &Look::default());
        }
        // In ordine: 30 ms di luce, guadagno fino a 8x, 60 ms di luce, il resto del guadagno.
        assert!(plan.analog < 33 || plan.lines >= 1052, "{plan:?}");
        assert!(plan.lines <= 1052 || plan.analog > 64, "{plan:?}");
        assert!(plan.analog <= 128 || plan.lines >= 2105, "{plan:?}");
        assert!(plan.digital <= 1100 || plan.analog == 248, "{plan:?}");
    }
}

#[test]
fn grey_stays_grey_and_noise_is_not_multiplied_in_the_dark() {
    for light in &LIGHTS {
        let settle = |lux| {
            let mut auto = Auto::new(SENSOR);
            let mut plan = first();
            (0..30).for_each(|_| plan = auto.step(&look_at(lux, light, &plan), &Look::default()));
            plan
        };
        let (day, dusk) = (settle(60_000), settle(1_700));
        for p in [&day, &dusk] {
            for row in p.matrix {
                assert!((253..=259).contains(&row.iter().sum::<i16>()), "{row:?}");
            }
        }
        assert!(dusk.matrix[2][2] < day.matrix[2][2]);
    }
}

#[test]
fn the_sliders_do_what_they_say() {
    let settle = |look: Look| {
        let mut auto = Auto::new(SENSOR);
        let mut plan = first();
        (0..30).for_each(|_| plan = auto.step(&look_at(30_000, &LIGHTS[4], &plan), &look));
        (look_at(30_000, &LIGHTS[4], &plan).light[0] as i32, plan)
    };
    let (normal, plain) = settle(Look::default());
    let (bright, _) = settle(Look { light: 5, ..Look::default() });
    let (dark, _) = settle(Look { light: -5, ..Look::default() });
    assert!((bright - 2 * normal).abs() <= 12 && (normal - 2 * dark).abs() <= 8, "{dark} {normal} {bright}");
    let (_, warm) = settle(Look { warmth: 10, ..Look::default() });
    assert!(warm.gains[0] > plain.gains[0] && warm.gains[2] < plain.gains[2]);
    assert_eq!(Look::default().strength(), (128, 128));
}

#[test]
fn any_reading_and_any_saved_look_are_safe() {
    let mut seed = 7u64;
    let mut next = || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        seed >> 32
    };
    let mut auto = Auto::new(SENSOR);
    for _ in 0..200_000 {
        let shift = next() % 32;
        let r = Reading { light: core::array::from_fn(|_| next() as u8), white: (next() >> shift) as u32, sums: core::array::from_fn(|_| (next() >> shift) as u32) };
        let look = Look::from_bytes(core::array::from_fn(|_| next() as u8));
        assert_eq!(Look::from_bytes(look.to_bytes()), look);
        let p = auto.step(&r, &look);
        assert!((4..=2320).contains(&p.lines) && (16..=248).contains(&p.analog) && (1024..=4096).contains(&p.digital));
        look.strength();
    }
}

#[test]
fn the_curve_is_one_the_hardware_accepts() {
    assert_eq!(CURVE.iter().map(|&(p, _)| 1 << p).sum::<u32>(), 256);
    assert!(CURVE.windows(2).all(|w| w[0].1 < w[1].1) && CURVE[15].1 == 255);
}

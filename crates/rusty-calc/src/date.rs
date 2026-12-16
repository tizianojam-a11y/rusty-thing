//! Le date come le contano i fogli di calcolo: giorni dal 1900, con un 29 febbraio che non è mai esistito.

/// Giorni dal 1970 di una data del calendario gregoriano.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let (yoe, mp) = (y - era * 400, (m + 9) % 12);
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * mp + 2) / 5 + d - 1 - 719_468
}

/// Dal 1970 a una data.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m as u32, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

/// Il primo gennaio 1970 in questo conto.
const EPOCH: i64 = 25_569;
/// Il 31 dicembre 9999.
pub const LAST: f64 = 2_958_465.0;

/// Il numero di una data. Mesi e giorni di troppo, o di meno, passano ai mesi vicini.
pub fn serial(year: i64, month: i64, day: i64) -> Option<f64> {
    let m = month - 1;
    let n = days(year + m.div_euclid(12), m.rem_euclid(12) + 1, 1) + day - 1 + EPOCH;
    // Prima di marzo 1900 il giorno inventato non c'è ancora.
    let n = if n < 61 { n - 1 } else { n };
    (0..=LAST as i64).contains(&n).then_some(n as f64)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Moment {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// Da lunedì, zero.
    pub weekday: u32,
}

/// Una data dal suo numero, al secondo più vicino.
pub fn moment(serial: f64) -> Option<Moment> {
    if !(0.0..LAST + 1.0).contains(&serial) {
        return None;
    }
    let seconds = libm::round(serial * 86_400.0) as i64;
    let (n, s) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400) as u32);
    let (year, month, day) = match n {
        60 => (1900, 2, 29),
        0 => (1900, 1, 0),
        _ => civil(if n < 60 { n + 1 } else { n } - EPOCH),
    };
    Some(Moment { year, month, day, hour: s / 3600, minute: s / 60 % 60, second: s % 60, weekday: (n + 5).rem_euclid(7) as u32 })
}

/// Quanti giorni ha un mese.
pub fn length(year: i64, month: u32) -> u32 {
    (days(year + i64::from(month == 12), i64::from(month % 12) + 1, 1) - days(year, i64::from(month), 1)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_the_ones_everybody_uses() {
        for (n, (y, m, d)) in [(1, (1900, 1, 1)), (59, (1900, 2, 28)), (61, (1900, 3, 1)), (25_569, (1970, 1, 1)), (36_526, (2000, 1, 1)), (45_351, (2024, 2, 29)), (2_958_465, (9999, 12, 31))] {
            assert_eq!(serial(y, m, d), Some(n as f64));
            let t = moment(n as f64).unwrap();
            assert_eq!((t.year, t.month as i64, t.day as i64), (y, m, d));
        }
        assert_eq!(serial(2024, 14, 31), serial(2025, 3, 3));
        assert_eq!(serial(2024, 1, 0), serial(2023, 12, 31));
        // Il 16 dicembre 2026 è un mercoledì.
        let t = moment(serial(2026, 12, 16).unwrap() + 0.75).unwrap();
        assert_eq!((t.weekday, t.hour, t.minute), (2, 18, 0));
        assert_eq!((length(2024, 2), length(2023, 2), length(2026, 12)), (29, 28, 31));
        assert_eq!((moment(-1.0), moment(f64::NAN), moment(3e9)), (None, None, None));
    }
}

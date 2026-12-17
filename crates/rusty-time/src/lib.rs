//! Data e ora: dal conteggio dei microsecondi al calendario, e l'ora esatta da internet.
//!
//! Un istante è il numero di microsecondi dal 1º gennaio 1970, ora universale (UTC).

#![cfg_attr(not(test), no_std)]

pub mod sntp;

pub type UnixMicros = i64;

const SECOND: i64 = 1_000_000;
const DAY: i64 = 86_400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    /// 0 = lunedì.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// Giorni dal 1970 alla data, calendario gregoriano. Gli anni partono da marzo, così il giorno
/// bisestile sta in fondo; metodo noto come "days_from_civil" di Howard Hinnant.
pub fn days(year: i32, month: u8, day: u8) -> i64 {
    let (y, m) = (year as i64 - (month <= 2) as i64, month as i64);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + day as i64 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

impl DateTime {
    pub fn utc(at: UnixMicros) -> Self {
        let seconds = at.div_euclid(SECOND);
        let (days, rest) = (seconds.div_euclid(DAY), seconds.rem_euclid(DAY));
        let z = days + 719_468;
        let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = (mp + 2) % 12 + 1;
        Self {
            year: (yoe + era * 400 + (month <= 2) as i64) as i32,
            month: month as u8,
            day: (doy - (153 * mp + 2) / 5 + 1) as u8,
            weekday: (days + 3).rem_euclid(7) as u8,
            hour: (rest / 3600) as u8,
            minute: (rest / 60 % 60) as u8,
            second: (rest % 60) as u8,
        }
    }

    /// L'ora di Italia ed Europa centrale: [`Zone::Central`].
    pub fn central_europe(at: UnixMicros) -> Self {
        Zone::Central.local(at)
    }
}

/// Un fuso orario, con l'ora legale dove c'è.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Zone {
    /// Italia ed Europa centrale: UTC+1, d'estate +2.
    Central = 0,
    /// Regno Unito, Irlanda e Portogallo: UTC, d'estate +1.
    Western = 1,
    /// Grecia, Romania, Finlandia e l'Europa orientale dell'Unione: UTC+2, d'estate +3.
    Eastern = 2,
    /// Il tempo universale, senza ora legale.
    Utc = 3,
}

impl Zone {
    pub const ALL: [Zone; 4] = [Zone::Central, Zone::Western, Zone::Eastern, Zone::Utc];

    /// Dal numero salvato. Uno che non si conosce è l'Europa centrale, come prima che si potesse scegliere.
    pub const fn from_number(n: u8) -> Self {
        match n {
            1 => Zone::Western,
            2 => Zone::Eastern,
            3 => Zone::Utc,
            _ => Zone::Central,
        }
    }

    /// Ore avanti rispetto a UTC in quell'istante, ora legale compresa.
    pub fn offset(self, at: UnixMicros) -> i64 {
        let base = match self {
            Zone::Western | Zone::Utc => 0,
            Zone::Central => 1,
            Zone::Eastern => 2,
        };
        base + (self != Zone::Utc && summer(at)) as i64
    }

    pub fn local(self, at: UnixMicros) -> DateTime {
        DateTime::utc(at + self.offset(at) * 3600 * SECOND)
    }
}

/// L'ora legale dell'Unione: dall'ultima domenica di marzo all'ultima di ottobre, col cambio all'una UTC ovunque, nello
/// stesso istante (direttiva 2000/84/CE).
fn summer(at: UnixMicros) -> bool {
    let year = DateTime::utc(at).year;
    let change = |month| {
        let last = days(year, month, 31);
        let sunday = last - (last + 4).rem_euclid(7);
        (sunday * DAY + 3600) * SECOND
    };
    (change(3)..change(10)).contains(&at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, mo: u8, d: u8, h: i64, mi: i64) -> UnixMicros {
        (days(y, mo, d) * DAY + h * 3600 + mi * 60) * SECOND
    }

    #[test]
    fn known_dates() {
        assert_eq!(DateTime::utc(0), DateTime { year: 1970, month: 1, day: 1, weekday: 3, hour: 0, minute: 0, second: 0 });
        // 1.000.000.000 secondi: domenica 9 settembre 2001, 01:46:40.
        let d = DateTime::utc(1_000_000_000 * SECOND);
        assert_eq!((d.year, d.month, d.day, d.weekday, d.hour, d.minute, d.second), (2001, 9, 9, 6, 1, 46, 40));
    }

    #[test]
    fn every_day_of_four_centuries_round_trips() {
        for n in -60_000..150_000 {
            let d = DateTime::utc(n * DAY * SECOND);
            assert_eq!(days(d.year, d.month, d.day), n);
            assert_eq!(d.weekday as i64, (n + 3).rem_euclid(7));
        }
    }

    #[test]
    fn daylight_saving_changes_at_one_utc() {
        let hour = |t| DateTime::central_europe(t).hour;
        // 2026: 29 marzo e 25 ottobre.
        assert_eq!((hour(at(2026, 3, 29, 0, 59)), hour(at(2026, 3, 29, 1, 0))), (1, 3));
        assert_eq!((hour(at(2026, 10, 25, 0, 59)), hour(at(2026, 10, 25, 1, 0))), (2, 2));
        assert_eq!(hour(at(2026, 10, 25, 2, 0)), 3);
        assert_eq!(DateTime::central_europe(at(2026, 12, 31, 23, 30)).year, 2027);
    }

    #[test]
    fn every_zone_changes_in_the_same_instant() {
        let hours = |t| Zone::ALL.map(|z| z.local(t).hour);
        // Centrale, occidentale, orientale, UTC.
        assert_eq!(hours(at(2026, 1, 15, 12, 0)), [13, 12, 14, 12]);
        assert_eq!(hours(at(2026, 7, 15, 12, 0)), [14, 13, 15, 12]);
        assert_eq!(hours(at(2026, 3, 29, 0, 59)), [1, 0, 2, 0]);
        assert_eq!(hours(at(2026, 3, 29, 1, 0)), [3, 2, 4, 1]);
        assert_eq!(Zone::ALL.map(|z| Zone::from_number(z as u8)), Zone::ALL);
        assert_eq!(Zone::from_number(200), Zone::Central);
    }
}

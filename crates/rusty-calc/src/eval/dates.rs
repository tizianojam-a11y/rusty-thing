//! Date e ore.

use super::{Eval, Got, Num};
use crate::{
    date::{Moment, length, moment, serial},
    func::Func,
    value::{Fault, Value, instant},
};
use alloc::vec::Vec;

fn when(n: f64) -> Result<Moment, Fault> {
    moment(n).ok_or(Fault::Num)
}

fn day(y: i64, m: i64, d: i64) -> Num {
    serial(y, m, d).ok_or(Fault::Num)
}

/// Lo stesso giorno `months` mesi dopo, o l'ultimo del mese se non c'è.
fn later(n: f64, months: f64) -> Num {
    let t = when(n)?;
    let k = t.year * 12 + t.month as i64 - 1 + libm::trunc(months) as i64;
    let (y, m) = (k.div_euclid(12), k.rem_euclid(12) + 1);
    day(y, m, (t.day.min(length(y, m as u32))) as i64)
}

/// Giorni fra due date contando mesi di trenta.
fn days360(a: f64, b: f64, europe: bool) -> Num {
    let (a, b) = (when(a)?, when(b)?);
    let last = |t: &Moment| t.day == length(t.year, t.month);
    let (mut d1, mut d2) = (a.day as i64, b.day as i64);
    if europe {
        (d1, d2) = (d1.min(30), d2.min(30));
    } else {
        if a.month == 2 && last(&a) || d1 == 31 {
            d1 = 30;
        }
        if d2 == 31 && d1 == 30 {
            d2 = 30;
        } else if d2 == 31 {
            // Il 31 diventa il primo del mese dopo.
            return Ok(((b.year - a.year) * 360 + (b.month as i64 + 1 - a.month as i64) * 30 + 1 - d1) as f64);
        }
    }
    Ok(((b.year - a.year) * 360 + (b.month as i64 - a.month as i64) * 30 + d2 - d1) as f64)
}

fn weekday(n: f64) -> i64 {
    // Da lunedì, zero.
    (libm::floor(n) as i64 + 5).rem_euclid(7)
}

/// Che giorno comincia la settimana, secondo il numero che si dà a WEEKDAY e WEEKNUM. Da lunedì, zero.
fn start(kind: i64) -> Result<i64, Fault> {
    match kind {
        1 | 17 => Ok(6),
        2 | 11 => Ok(0),
        12..=16 => Ok(kind - 11),
        _ => Err(Fault::Num),
    }
}

impl Eval<'_> {
    /// Una data: un numero, o un testo che le somiglia.
    fn stamp(&self, v: &[Value], i: usize) -> Num {
        let n = self.arg(v, i, 0.0)?;
        if n < 0.0 { Err(Fault::Num) } else { Ok(n) }
    }

    #[inline(never)]
    pub(super) fn dates(&self, f: Func, v: &[Value]) -> Num {
        use Func::*;
        let whole = |i: usize| self.stamp(v, i).map(libm::floor);
        Ok(match f {
            Today => libm::floor(self.book.now),
            Now => self.book.now,
            Date => {
                let y = libm::trunc(self.arg(v, 0, 0.0)?);
                let (m, d) = (libm::floor(self.arg(v, 1, 0.0)?), libm::floor(self.arg(v, 2, 0.0)?));
                if !(0.0..10_000.0).contains(&y) || libm::fabs(m) > 1e6 || libm::fabs(d) > 1e7 {
                    return Err(Fault::Num);
                }
                day(if y < 1900.0 { y as i64 + 1900 } else { y as i64 }, m as i64, d as i64)?
            }
            Time => {
                let s = libm::trunc(self.arg(v, 0, 0.0)?) * 3600.0 + libm::trunc(self.arg(v, 1, 0.0)?) * 60.0 + libm::trunc(self.arg(v, 2, 0.0)?);
                if s < 0.0 {
                    return Err(Fault::Num);
                }
                libm::fmod(s, 86_400.0) / 86_400.0
            }
            Year => when(whole(0)?)?.year as f64,
            Month => when(whole(0)?)?.month as f64,
            Day => when(whole(0)?)?.day as f64,
            Hour => when(self.stamp(v, 0)?)?.hour as f64,
            Minute => when(self.stamp(v, 0)?)?.minute as f64,
            Second => when(self.stamp(v, 0)?)?.second as f64,
            Weekday => {
                let kind = self.arg(v, 1, 1.0)? as i64;
                let d = weekday(whole(0)?);
                if kind == 3 { d as f64 } else { ((d - start(kind)?).rem_euclid(7) + 1) as f64 }
            }
            WeekNum if self.arg(v, 1, 1.0)? != 21.0 => {
                let n = whole(0)?;
                let first = day(when(n)?.year, 1, 1)?;
                let begin = (weekday(first) - start(self.arg(v, 1, 1.0)? as i64)?).rem_euclid(7);
                libm::floor((n - first + begin as f64) / 7.0) + 1.0
            }
            WeekNum | IsoWeekNum => {
                // La settimana è dell'anno in cui cade il suo giovedì.
                let n = whole(0)?;
                let thursday = n - weekday(n) as f64 + 3.0;
                libm::floor((thursday - day(when(thursday)?.year, 1, 1)?) / 7.0) + 1.0
            }
            EDate => later(whole(0)?, self.arg(v, 1, 0.0)?)?,
            EoMonth => {
                let t = when(whole(0)?)?;
                day(t.year, t.month as i64 + libm::trunc(self.arg(v, 1, 0.0)?) as i64 + 1, 0).and_then(|n| if n < 1.0 { Err(Fault::Num) } else { Ok(n) })?
            }
            Days => whole(0)? - whole(1)?,
            Days360 => days360(whole(0)?, whole(1)?, v.get(2).map_or(Ok(false), |v| self.truth(v))?)?,
            DateDif => {
                let (a, b) = (whole(0)?, whole(1)?);
                if a > b {
                    return Err(Fault::Num);
                }
                let (x, y) = (when(a)?, when(b)?);
                let months = (y.year - x.year) * 12 + y.month as i64 - x.month as i64 - (y.day < x.day) as i64;
                let unit = self.text(&v[2])?;
                // Dal giorno `x` nell'anno o nel mese di `y`, o in quello prima.
                let since = |m: i64| day(y.year, m, x.day as i64).map(|d| b - d);
                match unit.to_ascii_lowercase().as_str() {
                    "d" | "g" => b - a,
                    "m" => months as f64,
                    "y" | "a" => months.div_euclid(12) as f64,
                    "ym" => months.rem_euclid(12) as f64,
                    "md" => since(y.month as i64 - (y.day < x.day) as i64)?,
                    "yd" => {
                        // Come se il secondo giorno cadesse nell'anno del primo, o in quello dopo.
                        let here = day(x.year, y.month as i64, y.day as i64)?;
                        if here >= a { here - a } else { day(x.year + 1, y.month as i64, y.day as i64)? - a }
                    }
                    _ => return Err(Fault::Num),
                }
            }
            YearFrac => {
                let (a, b) = (whole(0)?, whole(1)?);
                let (a, b) = (a.min(b), a.max(b));
                match self.arg(v, 2, 0.0)? as i64 {
                    0 => {
                        let (x, y) = (when(a)?, when(b)?);
                        let feb = |t: &Moment| t.month == 2 && t.day == length(t.year, 2);
                        let d2 = if y.day == 31 && x.day >= 30 || feb(&x) && feb(&y) { 30 } else { y.day };
                        let d1 = if x.day == 31 || feb(&x) { 30 } else { x.day };
                        ((y.year - x.year) * 360 + (y.month as i64 - x.month as i64) * 30 + d2 as i64 - d1 as i64) as f64 / 360.0
                    }
                    1 => {
                        let (x, y) = (when(a)?, when(b)?);
                        let year = |y: i64| day(y + 1, 1, 1).and_then(|n| day(y, 1, 1).map(|f| n - f));
                        let near = y.year == x.year || y.year == x.year + 1 && (y.month, y.day) <= (x.month, x.day);
                        let long = if !near {
                            (day(y.year + 1, 1, 1)? - day(x.year, 1, 1)?) / (y.year - x.year + 1) as f64
                        } else if y.year == x.year {
                            year(x.year)?
                        } else {
                            // Un 29 febbraio in mezzo allunga l'anno.
                            let leap = |y: i64| day(y, 2, 29).ok().filter(|_| length(y, 2) == 29).is_some_and(|d| d >= a && d <= b);
                            if leap(x.year) || leap(y.year) { 366.0 } else { 365.0 }
                        };
                        (b - a) / long
                    }
                    2 => (b - a) / 360.0,
                    3 => (b - a) / 365.0,
                    4 => days360(a, b, true)? / 360.0,
                    _ => return Err(Fault::Num),
                }
            }
            _ => {
                let s = self.text(&v[0])?;
                let n = instant(s.trim(), self.tongue(), self.book.now).ok_or(Fault::Value)?.0;
                if f == DateValue { libm::floor(n) } else { n - libm::floor(n) }
            }
        })
    }

    /// I giorni da lunedì a venerdì, meno le feste.
    pub(super) fn working(&self, f: Func, a: &[Got]) -> Num {
        let n = |i: usize| self.num(&self.value(a[i].clone()));
        let (from, b) = (libm::floor(n(0)?), libm::trunc(n(1)?));
        let mut feasts: Vec<f64> = Vec::new();
        if let Some(g) = a.get(2) {
            self.every(g, &mut |v| {
                if *v != Value::Empty {
                    feasts.push(libm::floor(self.num(v)?));
                }
                Ok(())
            })?;
        }
        if from < 0.0 || from > crate::date::LAST {
            return Err(Fault::Num);
        }
        let works = |d: f64| weekday(d) < 5 && !feasts.contains(&d);
        if f == Func::NetworkDays {
            let (lo, hi, sign) = if from <= b { (from, b, 1.0) } else { (b, from, -1.0) };
            if lo < 0.0 || hi > crate::date::LAST {
                return Err(Fault::Num);
            }
            // Le settimane intere si contano, il resto si guarda.
            let weeks = libm::floor((hi - lo + 1.0) / 7.0);
            let mut count = weeks * 5.0;
            let mut d = lo + weeks * 7.0;
            while d <= hi {
                count += (weekday(d) < 5) as u8 as f64;
                d += 1.0;
            }
            feasts.sort_by(f64::total_cmp);
            feasts.dedup();
            count -= feasts.iter().filter(|d| **d >= lo && **d <= hi && weekday(**d) < 5).count() as f64;
            return Ok(sign * count);
        }
        let step = if b < 0.0 { -1.0 } else { 1.0 };
        let (mut d, mut left) = (from, libm::fabs(b));
        if left > 2_000_000.0 {
            return Err(Fault::Num);
        }
        while left > 0.0 {
            d += step;
            if !(0.0..=crate::date::LAST).contains(&d) {
                return Err(Fault::Num);
            }
            left -= works(d) as u8 as f64;
        }
        Ok(d)
    }
}

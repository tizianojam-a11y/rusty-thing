//! Le date dei feed in secondi dal 1970 (UTC): RFC 822 per RSS 2.0 (con gli anni a quattro cifre di RFC 1123), RFC 3339
//! per Atom e RSS 1.0 (`dc:date`).

/// Giorni dal 1970-01-01 (algoritmo di Howard Hinnant, `days_from_civil`).
pub fn days(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn stamp(y: i64, mo: u32, d: u32, h: u32, mi: u32, s: u32, offset: i64) -> Option<i64> {
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    Some(days(y, mo, d) * 86_400 + (h * 3600 + mi * 60 + s) as i64 - offset)
}

/// `2026-12-19T10:00:00+01:00`, `2026-12-19T09:00:00.123Z`, o solo `2026-12-19`.
pub fn rfc3339(text: &str) -> Option<i64> {
    let t = text.trim();
    let n = |a: usize, b: usize| t.get(a..b)?.parse::<u32>().ok();
    let (y, mo, d) = (n(0, 4)? as i64, n(5, 7)?, n(8, 10)?);
    if t.len() == 10 {
        return stamp(y, mo, d, 0, 0, 0, 0);
    }
    if !matches!(t.as_bytes().get(10), Some(b'T' | b't' | b' ')) {
        return None;
    }
    let (h, mi, s) = (n(11, 13)?, n(14, 16)?, n(17, 19)?);
    let mut rest = &t[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        rest = frac.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    stamp(y, mo, d, h, mi, s, zone(rest)?)
}

/// La zona: `Z`, `+01:00`, `+0100`, o i nomi di RFC 822.
fn zone(z: &str) -> Option<i64> {
    let z = z.trim();
    let named = match z.to_ascii_uppercase().as_str() {
        "" | "Z" | "UT" | "UTC" | "GMT" => Some(0),
        "EST" => Some(-5),
        "EDT" | "CST" => Some(if z.eq_ignore_ascii_case("EDT") { -4 } else { -6 }),
        "CDT" | "MST" => Some(if z.eq_ignore_ascii_case("CDT") { -5 } else { -7 }),
        "MDT" | "PST" => Some(if z.eq_ignore_ascii_case("MDT") { -6 } else { -8 }),
        "PDT" => Some(-7),
        _ => None,
    };
    if let Some(h) = named {
        return Some(h * 3600);
    }
    let sign = match z.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let digits: alloc::string::String = z[1..].chars().filter(|c| *c != ':').collect();
    if digits.len() != 4 {
        return None;
    }
    let h: i64 = digits[..2].parse().ok()?;
    let m: i64 = digits[2..].parse().ok()?;
    Some(sign * (h * 3600 + m * 60))
}

/// `Sat, 19 Dec 2026 10:00:00 +0100`: il giorno della settimana e i secondi si possono omettere, l'anno può avere due
/// cifre (RFC 822: dal 1900; qui sotto il 70 vale 2000+).
pub fn rfc822(text: &str) -> Option<i64> {
    let t = text.trim();
    let t = t.split_once(',').map_or(t, |(_, r)| r).trim();
    let mut w = t.split_ascii_whitespace();
    let d: u32 = w.next()?.parse().ok()?;
    let month = w.next()?;
    let mo = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"]
        .iter()
        .position(|m| month.get(..3).is_some_and(|x| x.eq_ignore_ascii_case(m)))? as u32
        + 1;
    let y: i64 = w.next()?.parse().ok()?;
    let y = match y {
        0..70 => 2000 + y,
        70..100 => 1900 + y,
        y => y,
    };
    let time = w.next().unwrap_or("00:00:00");
    let mut hms = time.split(':').map(|p| p.parse::<u32>().ok());
    let (h, mi) = (hms.next()??, hms.next()??);
    let s = hms.next().flatten().unwrap_or(0);
    stamp(y, mo, d, h, mi, s, zone(w.next().unwrap_or("GMT"))?)
}

/// Una data in uno dei due formati.
pub fn any(text: &str) -> Option<i64> {
    rfc3339(text).or_else(|| rfc822(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date() {
        // 2026-12-19T09:00:00Z = 1797670800 (calcolato con `calendar.timegm` di Python).
        let t = 1_797_670_800;
        assert_eq!(rfc3339("2026-12-19T09:00:00Z"), Some(t));
        assert_eq!(rfc3339("2026-12-19T10:00:00+01:00"), Some(t));
        assert_eq!(rfc3339("2026-12-19T09:00:00.123456-00:00"), Some(t));
        assert_eq!(rfc3339("2026-12-19"), Some(t - 9 * 3600));
        assert_eq!(rfc822("Sat, 19 Dec 2026 10:00:00 +0100"), Some(t));
        assert_eq!(rfc822("19 dec 26 04:00 EST"), Some(t));
        assert_eq!(rfc822("Sat, 19 Dec 2026 09:00:00 GMT"), Some(t));
        assert_eq!(any("Sat, 19 Dec 2026 01:00:00 PST"), Some(t));
        assert_eq!(rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(rfc3339("2000-02-29T00:00:00Z"), Some(951_782_400));
        for bad in ["ieri", "2026-13-01T00:00:00Z", "2026-12-19T25:00:00Z", "Sat, 19 Foo 2026 10:00:00 GMT", "2026-12-19T09:00:00+1"] {
            assert_eq!(any(bad), None, "{bad}");
        }
    }
}

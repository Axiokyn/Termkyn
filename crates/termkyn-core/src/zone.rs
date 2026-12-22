//! The clock time of whoever uses the terminal, without going through the system library. It
//! comes from Filekyn.

/// Days since 1970 of a date.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// How far local time is from universal time, depending on the date (it changes in summer).
#[derive(Clone, Debug, Default)]
pub struct Zone {
    /// From this second on, this many seconds.
    list: Vec<(i64, i64)>,
    first: i64,
}

impl Zone {
    /// The system's.
    pub fn system() -> Zone {
        let named = std::env::var("TZ").ok().map(|z| z.trim_start_matches(':').to_string()).filter(|z| !z.is_empty());
        let path = match named {
            Some(z) if z.starts_with('/') => z,
            Some(z) if !z.contains("..") => format!("/usr/share/zoneinfo/{z}"),
            _ => "/etc/localtime".into(),
        };
        std::fs::read(path).ok().and_then(|d| Zone::parse(&d)).unwrap_or_default()
    }

    /// The time zone format (RFC 8536): the second half has the 64-bit dates.
    fn parse(d: &[u8]) -> Option<Zone> {
        let num = |at: usize| Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize);
        let head = |at: usize| -> Option<[usize; 6]> {
            (d.get(at..at + 4)? == b"TZif").then_some(())?;
            let mut n = [0; 6];
            for (i, n) in n.iter_mut().enumerate() {
                *n = num(at + 20 + i * 4)?;
            }
            Some(n)
        };
        let [ut, std, leap, times, types, chars] = head(0)?;
        let wide = *d.get(4)? >= b'2';
        let (at, [_, _, _, times, types, _], w) = if wide {
            let at = 44 + times * 5 + types * 6 + chars + leap * 8 + std + ut;
            (at + 44, head(at)?, 8)
        } else {
            (44, [ut, std, leap, times, types, chars], 4)
        };
        let table = at + times * (w + 1);
        let offset = |t: usize| -> Option<i64> {
            if t >= types {
                return None;
            }
            Some(i64::from(i32::from_be_bytes(d.get(table + t * 6..table + t * 6 + 4)?.try_into().ok()?)))
        };
        let mut list = Vec::with_capacity(times);
        for i in 0..times {
            let b = d.get(at + i * w..at + (i + 1) * w)?;
            let when = if w == 8 {
                i64::from_be_bytes(b.try_into().ok()?)
            } else {
                i64::from(i32::from_be_bytes(b.try_into().ok()?))
            };
            list.push((when, offset(usize::from(*d.get(at + times * w + i)?))?));
        }
        let first = offset(0)?;
        // The rule for the years after the last date.
        let tail =
            std::str::from_utf8(d.get(table + types * 6..)?).ok().and_then(|s| s.rsplit('\n').nth(1)).map(String::from);
        let mut z = Zone { list, first };
        if wide && let Some(rule) = tail.as_deref().and_then(|t| Rule::parse(t.rsplit('\0').next()?)) {
            let from = z.list.last().map_or(0, |l| l.0);
            for year in 1970..2100 {
                z.list.extend(rule.year(year).into_iter().filter(|(t, _)| *t > from));
            }
            z.list.sort_unstable();
        }
        Some(z)
    }

    fn offset(&self, utc: i64) -> i64 {
        let i = self.list.partition_point(|l| l.0 <= utc);
        i.checked_sub(1).map_or(self.first, |i| self.list[i].1)
    }

    /// What hour it is (0 to 23) at that moment.
    pub fn hour(&self, utc: i64) -> u32 {
        ((utc + self.offset(utc)).rem_euclid(86400) / 3600) as u32
    }
}

/// `CET-1CEST,M3.5.0,M10.5.0/3`: when daylight saving time starts and ends.
struct Rule {
    std: i64,
    dst: Option<(i64, Day, Day)>,
}

/// Month, week and day of the week, and the second of that day.
type Day = (i64, i64, i64, i64);

impl Rule {
    fn parse(s: &str) -> Option<Rule> {
        fn name(s: &str) -> Option<&str> {
            if let Some(r) = s.strip_prefix('<') {
                return Some(&r[r.find('>')? + 1..]);
            }
            let n = s.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(s.len());
            (n >= 3).then(|| &s[n..])
        }
        fn hms(s: &str) -> Option<(i64, &str)> {
            let n = s.find(|c: char| !matches!(c, '0'..='9' | ':' | '+' | '-')).unwrap_or(s.len());
            let (t, rest) = s.split_at(n);
            let (sign, t) = t.strip_prefix('-').map_or((1, t.trim_start_matches('+')), |t| (-1, t));
            let mut total = 0;
            for (p, k) in t.split(':').zip([3600, 60, 1]) {
                total += p.parse::<i64>().ok()? * k;
            }
            Some((sign * total, rest))
        }
        let (std, rest) = hms(name(s)?)?;
        if rest.is_empty() {
            return Some(Rule { std: -std, dst: None });
        }
        let rest = name(rest)?;
        let (dst, rest) = if rest.starts_with(',') { (std - 3600, rest) } else { hms(rest)? };
        let mut it = rest.trim_start_matches(',').split(',');
        let mut day = || -> Option<Day> {
            let (d, t) = it.next().map(|d| d.split_once('/').unwrap_or((d, "2")))?;
            let mut n = d.strip_prefix('M')?.split('.').map(|n| n.parse::<i64>().ok());
            Some((n.next()??, n.next()??, n.next()??, hms(t)?.0))
        };
        Some(Rule { std: -std, dst: Some((-dst, day()?, day()?)) })
    }

    fn year(&self, y: i64) -> Vec<(i64, i64)> {
        let Some((dst, from, to)) = &self.dst else { return Vec::new() };
        let when = |d: &Day, offset: i64| {
            let (m, week, wday, secs) = *d;
            let first = days(y, m, 1);
            // 1/1/1970 was a Thursday.
            let mut day = first + (wday - (first + 4)).rem_euclid(7) + (week - 1) * 7;
            let next = if m == 12 { days(y + 1, 1, 1) } else { days(y, m + 1, 1) };
            while day >= next {
                day -= 7;
            }
            day * 86400 + secs - offset
        };
        vec![(when(from, self.std), *dst), (when(to, *dst), self.std)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours() {
        assert_eq!((days(1970, 1, 1), days(2026, 12, 21)), (0, 20_808));
        // 21/12/2026 12:00 and 21/7/2026 12:00, universal.
        let (winter, summer) = (20_808 * 86400 + 43200, days(2026, 7, 21) * 86400 + 43200);
        let zone = |n: &str| std::fs::read(format!("/usr/share/zoneinfo/{n}")).ok().and_then(|d| Zone::parse(&d));
        if let (Some(a), Some(m)) = (zone("America/Argentina/Buenos_Aires"), zone("Europe/Madrid")) {
            assert_eq!((a.hour(winter), a.hour(summer)), (9, 9));
            assert_eq!((m.hour(winter), m.hour(summer)), (13, 14));
        }
        assert!(Zone::parse(b"TZif2").is_none() && Zone::parse(b"").is_none());
        assert_eq!(Zone::default().hour(winter), 12);
    }
}

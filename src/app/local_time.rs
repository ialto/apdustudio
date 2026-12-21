// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The local date and time of day of the exchanges, in the system's time zone: Windows'
//! `SystemTimeToTzSpecificLocalTime`, `localtime_r` elsewhere; UTC when the system can't say.

use std::time::{SystemTime, UNIX_EPOCH};

/// A moment as the clock on the wall reads it, to the millisecond.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    pub(super) year: i32,
    pub(super) month: u8,
    pub(super) day: u8,
    pub(super) hour: u8,
    pub(super) minute: u8,
    pub(super) second: u8,
    pub(super) milli: u16,
}

const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

impl Stamp {
    pub(super) fn now() -> Stamp {
        Stamp::of(SystemTime::now())
    }

    /// `t` in the local time zone, or in UTC when the system can't convert it.
    pub(super) fn of(t: SystemTime) -> Stamp {
        local(t).unwrap_or_else(|| utc(t))
    }

    /// The time of day: "11:13:05.123".
    pub(super) fn time(&self) -> String {
        format!(
            "{:02}:{:02}:{:02}.{:03}",
            self.hour, self.minute, self.second, self.milli
        )
    }

    /// The day, to tell when it changes.
    pub(super) fn date(&self) -> (i32, u8, u8) {
        (self.year, self.month, self.day)
    }

    /// The day, written out: "Sunday 20 December 2026".
    pub(super) fn day_line(&self) -> String {
        let days = days_from_civil(self.year, self.month, self.day);
        let weekday = WEEKDAYS[usize::try_from((days + 4).rem_euclid(7)).unwrap_or(0)];
        let month = MONTHS[usize::from(self.month.clamp(1, 12)) - 1];
        format!("{weekday} {} {month} {}", self.day, self.year)
    }
}

/// A day the settings keep ("2026-12-20"), written as the exchanges write theirs: "20 December
/// 2026", or "Sunday 20 December 2026" with `weekday`. One that doesn't read as a day stays as
/// it is.
pub(super) fn written_day(day: &str, weekday: bool) -> String {
    let mut parts = day.trim().splitn(3, '-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else {
        return day.to_string();
    };
    let (Ok(year), Ok(month), Ok(day_of)) = (y.parse::<i32>(), m.parse::<u8>(), d.parse::<u8>())
    else {
        return day.to_string();
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day_of) {
        return day.to_string();
    }
    let s = Stamp {
        year,
        month,
        day: day_of,
        hour: 0,
        minute: 0,
        second: 0,
        milli: 0,
    };
    let line = s.day_line();
    if weekday {
        line
    } else {
        line.split_once(' ')
            .map(|(_, rest)| rest.to_string())
            .unwrap_or(line)
    }
}

/// `t` in UTC.
fn utc(t: SystemTime) -> Stamp {
    let since = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs();
    let (year, month, day) = civil_from_days(i64::try_from(secs / 86_400).unwrap_or(0));
    let of_day = secs % 86_400;
    Stamp {
        year,
        month,
        day,
        // Below 24, 60 and 60.
        hour: (of_day / 3600) as u8,
        minute: (of_day / 60 % 60) as u8,
        second: (of_day % 60) as u8,
        milli: since.subsec_millis() as u16,
    }
}

#[cfg(windows)]
fn local(t: SystemTime) -> Option<Stamp> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let since = t.duration_since(UNIX_EPOCH).ok()?;
    // A FILETIME counts 100 ns from 1601-01-01, 11 644 473 600 s before 1970.
    let ticks = u64::try_from(since.as_nanos() / 100).ok()? + 116_444_736_000_000_000;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    // SAFETY: plain C structures, zero a valid value of each.
    let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
    let mut local: SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: valid pointers to structures of the right types; no time zone given means the
    // system's, with its daylight saving rules for that date.
    let ok = unsafe {
        FileTimeToSystemTime(&ft, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0
    };
    ok.then(|| Stamp {
        year: i32::from(local.wYear),
        month: local.wMonth as u8,
        day: local.wDay as u8,
        hour: local.wHour as u8,
        minute: local.wMinute as u8,
        second: local.wSecond as u8,
        milli: local.wMilliseconds,
    })
}

#[cfg(unix)]
fn local(t: SystemTime) -> Option<Stamp> {
    let since = t.duration_since(UNIX_EPOCH).ok()?;
    let secs = libc::time_t::try_from(since.as_secs()).ok()?;
    // SAFETY: a plain C structure, zero a valid value of it.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: valid pointers; localtime_r is the reentrant one.
    if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
        return None;
    }
    Some(Stamp {
        year: tm.tm_year + 1900,
        month: u8::try_from(tm.tm_mon + 1).ok()?,
        day: u8::try_from(tm.tm_mday).ok()?,
        hour: u8::try_from(tm.tm_hour).ok()?,
        minute: u8::try_from(tm.tm_min).ok()?,
        // 60 in a leap second.
        second: u8::try_from(tm.tm_sec).ok()?,
        milli: since.subsec_millis() as u16,
    })
}

#[cfg(not(any(windows, unix)))]
fn local(_: SystemTime) -> Option<Stamp> {
    None
}

/// The days from 1970-01-01 to a civil date (Howard Hinnant's algorithm).
fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let (m, d) = (i64::from(month), i64::from(day));
    let y = i64::from(year) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a count of days since 1970-01-01 (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i32, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (i32::try_from(year).unwrap_or(i32::MAX), month, day)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::time::Duration;

    /// A made-up moment: Sunday 20 December 2026, 11:13:05.123.
    pub(in crate::app) fn sunday() -> Stamp {
        Stamp {
            year: 2026,
            month: 12,
            day: 20,
            hour: 11,
            minute: 13,
            second: 5,
            milli: 123,
        }
    }

    #[test]
    fn a_kept_day_is_written_as_the_exchanges_write_theirs() {
        assert_eq!(written_day("2026-12-20", false), "20 December 2026");
        assert_eq!(written_day("2026-12-20", true), "Sunday 20 December 2026");
        assert_eq!(written_day("2026-02-31x", false), "2026-02-31x");
        assert_eq!(written_day("", true), "");
    }

    #[test]
    fn a_stamp_reads_as_the_time_of_day_and_its_day() {
        let s = sunday();
        assert_eq!(s.time(), "11:13:05.123");
        assert_eq!(s.day_line(), "Sunday 20 December 2026");
        let early = Stamp {
            hour: 9,
            minute: 5,
            second: 7,
            milli: 4,
            ..s
        };
        assert_eq!(early.time(), "09:05:07.004");
        for ((y, m, d), line) in [
            ((1970, 1, 1), "Thursday 1 January 1970"),
            ((2000, 2, 29), "Tuesday 29 February 2000"),
            ((2026, 12, 21), "Monday 21 December 2026"),
            ((2027, 1, 1), "Friday 1 January 2027"),
        ] {
            let s = Stamp {
                year: y,
                month: m,
                day: d,
                ..s
            };
            assert_eq!(s.day_line(), line);
            assert_eq!(civil_from_days(days_from_civil(y, m, d)), (y, m, d));
        }
    }

    #[test]
    fn utc_counts_from_1970() {
        let t = UNIX_EPOCH + Duration::from_millis(1_797_766_385_123);
        assert_eq!(
            utc(t),
            Stamp {
                year: 2026,
                month: 12,
                day: 20,
                hour: 11,
                minute: 33,
                second: 5,
                milli: 123,
            }
        );
    }

    /// The local time is UTC moved by the zone's offset: at most 14 h, seconds and
    /// milliseconds unchanged.
    #[test]
    fn the_local_time_is_utc_moved_by_the_time_zone() {
        let t = UNIX_EPOCH + Duration::from_millis(1_797_766_385_123);
        let (l, u) = (Stamp::of(t), utc(t));
        assert_eq!((l.second, l.milli), (u.second, u.milli));
        let minutes = |s: Stamp| {
            days_from_civil(s.year, s.month, s.day) * 1440
                + i64::from(s.hour) * 60
                + i64::from(s.minute)
        };
        assert!((minutes(l) - minutes(u)).abs() <= 14 * 60, "{l:?} {u:?}");
    }
}

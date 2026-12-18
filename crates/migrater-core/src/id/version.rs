use std::fmt;

use crate::{Error, Result};

/// A UTC timestamp, always 14 digits: `YYYYMMDDHHMMSS`.
/// A fixed width makes numeric, lexical and chronological order agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(u64);

impl Version {
    /// The earliest valid version, 1970-01-01 00:00:00 UTC.
    pub const MIN: Self = Self(19_700_101_000_000);

    pub const fn new(raw: u64) -> Result<Self> {
        if Self::is_valid(raw) {
            Ok(Self(raw))
        } else {
            Err(Error::InvalidVersion(raw))
        }
    }

    pub const fn is_valid(raw: u64) -> bool {
        let (year, month, day) = (
            raw / 10_000_000_000,
            raw / 100_000_000 % 100,
            raw / 1_000_000 % 100,
        );
        let (hour, minute, second) = (raw / 10_000 % 100, raw / 100 % 100, raw % 100);
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => 0,
        };
        year >= 1970
            && year <= 9999
            && day >= 1
            && day <= days
            && hour < 24
            && minute < 60
            && second < 60
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    /// The version for a UTC instant given in seconds since the epoch.
    pub fn from_unix(seconds: i64) -> Result<Self> {
        let (year, month, day) = civil_from_unix(seconds);
        let second_of_day = seconds.rem_euclid(86_400);
        let raw = (year * 10_000 + month * 100 + day) * 1_000_000
            + (second_of_day / 3600) * 10_000
            + (second_of_day / 60 % 60) * 100
            + second_of_day % 60;
        Self::new(u64::try_from(raw).map_err(|_| Error::InvalidVersion(0))?)
    }

    /// The version one second later, for generators that must not collide.
    pub fn next_second(self) -> Result<Self> {
        let raw = self.0;
        let (date, time) = (raw / 1_000_000, raw % 1_000_000);
        let seconds = (time / 10_000) * 3600 + (time / 100 % 100) * 60 + time % 100;
        let (year, month, day) = (date / 10_000, date / 100 % 100, date % 100);
        let days = days_from_civil(year as i64, month as i64, day as i64);
        Self::from_unix(days * 86_400 + seconds as i64 + 1)
    }
}

/// Days since 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's
/// algorithm), so no date library is needed for UTC versions.
pub fn civil_from_unix(seconds: i64) -> (i64, i64, i64) {
    let days = seconds.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:014}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_real_14_digit_timestamps() {
        assert!(Version::is_valid(20_261_217_000_100));
        assert!(Version::is_valid(20_280_229_235_959));
        assert!(
            !Version::is_valid(202_612_170_001),
            "12 digits sort before every 14 digit version"
        );
        assert!(
            !Version::is_valid(20_260_229_000_000),
            "2026 is not a leap year"
        );
        assert!(!Version::is_valid(20_261_317_000_000));
        assert!(!Version::is_valid(20_261_217_240_000));
    }

    #[test]
    fn versions_come_from_utc_time() {
        assert_eq!(Version::from_unix(0).unwrap().get(), 19_700_101_000_000);
        // 2026-12-18 11:00:00 UTC.
        assert_eq!(
            Version::from_unix(1_797_591_600).unwrap().get(),
            20_261_218_110_000
        );
        let last = Version::new(20_281_231_235_959).unwrap();
        assert_eq!(last.next_second().unwrap().get(), 20_290_101_000_000);
        let leap = Version::new(20_280_228_235_959).unwrap();
        assert_eq!(leap.next_second().unwrap().get(), 20_280_229_000_000);
    }
}

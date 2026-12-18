use std::fmt;

use crate::{Error, Result};

/// A UTC timestamp, always 14 digits: `YYYYMMDDHHMMSS`.
/// A fixed width makes numeric, lexical and chronological order agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(u64);

impl Version {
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
}

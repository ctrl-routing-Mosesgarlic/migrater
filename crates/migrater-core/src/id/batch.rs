use std::fmt;

/// One `migrate` run that applied something. The rollback unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Batch(i64);

impl Batch {
    /// `None` unless the value is positive.
    pub const fn new(raw: i64) -> Option<Self> {
        if raw > 0 { Some(Self(raw)) } else { None }
    }

    /// The batch after the highest recorded one.
    pub fn next_after(highest: Option<i64>) -> Self {
        Self(highest.unwrap_or(0).max(0) + 1)
    }

    pub const fn get(self) -> i64 {
        self.0
    }
}

impl fmt::Display for Batch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

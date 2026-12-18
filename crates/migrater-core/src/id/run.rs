use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A time-ordered unique id that ties journal and history rows to one run.
/// Milliseconds since the epoch, then the process id, then a counter, all
/// fixed-width hexadecimal, so ids sort by start time.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RunId(String);

impl RunId {
    pub fn generate() -> Self {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis());
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        Self(format!(
            "{millis:012x}-{:08x}-{count:08x}",
            std::process::id()
        ))
    }

    /// A stored id, read back from the journal.
    pub fn from_stored(raw: String) -> Self {
        Self(raw)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RunId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_ordered() {
        let (a, b) = (RunId::generate(), RunId::generate());
        assert!(a < b);
        assert_eq!(a.as_str().len(), b.as_str().len());
    }
}

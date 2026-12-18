//! Maintains the runner's module list and registry between marker comments.
//! Code outside the markers is preserved byte for byte.
use migrater::{Error, Result};

pub const MODULES_START: &str = "// migrater:modules:start";
pub const MODULES_END: &str = "// migrater:modules:end";
pub const REGISTRY_START: &str = "// migrater:registry:start";
pub const REGISTRY_END: &str = "// migrater:registry:end";

/// Inserts `line` just before the end marker, indented like the marker,
/// keeping the lines between the markers sorted. Everything outside the
/// markers is returned unchanged.
pub fn insert(text: &str, start: &str, end: &str, line: &str) -> Result<String> {
    let begin = text
        .find(start)
        .ok_or_else(|| Error::Configuration(format!("marker `{start}` is missing")))?;
    let after_start = text[begin..]
        .find('\n')
        .map(|n| begin + n + 1)
        .ok_or_else(|| Error::Configuration(format!("nothing follows `{start}`")))?;
    let stop = text[after_start..]
        .find(end)
        .map(|n| after_start + n)
        .ok_or_else(|| {
            Error::Configuration(format!("marker `{end}` is missing after `{start}`"))
        })?;
    let indent_at = text[..stop].rfind('\n').map_or(0, |n| n + 1);
    let indent = &text[indent_at..stop];
    let mut entries: Vec<String> = text[after_start..indent_at]
        .lines()
        .map(str::to_owned)
        .filter(|l| !l.trim().is_empty())
        .collect();
    let new = format!("{indent}{line}");
    if entries.iter().any(|e| e.trim() == line.trim()) {
        return Err(Error::Refused(format!("`{line}` is already listed")));
    }
    entries.push(new);
    entries.sort();
    let mut out = String::with_capacity(text.len() + line.len() + 8);
    out.push_str(&text[..after_start]);
    for entry in entries {
        out.push_str(&entry);
        out.push('\n');
    }
    out.push_str(&text[indent_at..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hand_written_code_outside_the_markers_survives_byte_for_byte() {
        let before = "// hand-written\r\nuse x;  \n    // migrater:registry:start\n    // migrater:registry:end\n]\nfn keep() {}\n";
        let after = insert(before, REGISTRY_START, REGISTRY_END, "super::b::B,").unwrap();
        let after = insert(&after, REGISTRY_START, REGISTRY_END, "super::a::A,").unwrap();
        assert!(after.starts_with("// hand-written\r\nuse x;  \n    // migrater:registry:start\n"));
        assert!(after.ends_with("    // migrater:registry:end\n]\nfn keep() {}\n"));
        assert!(after.contains("    super::a::A,\n    super::b::B,\n"));
        assert!(insert(&after, REGISTRY_START, REGISTRY_END, "super::a::A,").is_err());
        assert!(insert("no markers", REGISTRY_START, REGISTRY_END, "x").is_err());
    }
}

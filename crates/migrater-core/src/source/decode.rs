use crate::{Error, Result};

/// Turns file bytes into text before anything is parsed or hashed. One
/// leading UTF-8 byte-order mark is removed; other encodings are refused,
/// never guessed (M10).
///
/// ```
/// use migrater_core::decode_source;
/// assert_eq!(decode_source(b"\xEF\xBB\xBFformat = 1").unwrap(), "format = 1");
/// assert!(decode_source(b"\xFF\xFEf\x00").is_err());
/// ```
pub fn decode_source(bytes: &[u8]) -> Result<&str> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if bytes.starts_with(b"\xFF\xFE") || bytes.starts_with(b"\xFE\xFF") {
        return Err(Error::Encoding(
            "UTF-16 is not supported; save the file as UTF-8".into(),
        ));
    }
    std::str::from_utf8(bytes)
        .map_err(|error| Error::Encoding(format!("invalid byte at offset {}", error.valid_up_to())))
}

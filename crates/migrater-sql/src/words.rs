//! The first words of a SQL statement, to tell what kind it is.

/// The first words of a statement, without comments. A quoted name is part
/// of its word, and `(`, `;` and `,` end one.
pub(crate) fn words(statement: &str, limit: usize) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut rest = statement.chars().peekable();
    let mut quote = None;
    while let Some(c) = rest.next() {
        if let Some(end) = quote {
            word.push(c);
            if c == end {
                quote = None;
            }
            continue;
        }
        let comment = match (c, rest.peek()) {
            ('-', Some('-')) => Some("\n"),
            ('/', Some('*')) => Some("*/"),
            _ => None,
        };
        if comment.is_some() || c.is_whitespace() || matches!(c, '(' | ')' | ';' | ',') {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
                if words.len() == limit {
                    return words;
                }
            }
            if let Some(end) = comment {
                let mut last = ' ';
                for next in rest.by_ref() {
                    if (end == "\n" && next == '\n') || (last == '*' && next == '/') {
                        break;
                    }
                    last = next;
                }
            }
            continue;
        }
        if matches!(c, '"' | '`') {
            quote = Some(c);
        }
        word.push(c);
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

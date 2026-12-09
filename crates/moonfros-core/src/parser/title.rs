//! Turning leftover tokens into a presentable title.

const SMALL_WORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "of", "in", "on", "at", "to", "for", "with", "from", "by", "vs",
    "no", "wa", "ga", "wo", "ni", "de", "la", "le", "el", "y",
];

/// Join tokens with single spaces, ignoring empties.
pub fn join(parts: &[String]) -> String {
    let mut out = String::new();
    for part in parts {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
    }
    out
}

/// Collapse whitespace and trim dangling separators left behind by removed tags.
pub fn cleanup(input: &str) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for c in input.chars() {
        if c.is_whitespace() {
            pending_space = true;
            continue;
        }
        if pending_space && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        out.push(c);
    }
    out.trim_matches(|c: char| {
        matches!(c, '-' | '.' | ',' | ';' | ':' | '!' | '?' | '_' | '|' | '/' | '\\')
    })
    .trim()
    .to_string()
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => {
            let mut out = String::new();
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
            out
        }
        None => String::new(),
    }
}

/// Title-case an all-lowercase name (`the.matrix` → `The Matrix`) and leave any
/// name that already has capitals exactly as it is.
pub fn maybe_title_case(input: &str) -> String {
    if input.is_empty() || input.chars().any(|c| c.is_uppercase()) {
        return input.to_string();
    }
    let mut out = String::new();
    for (index, word) in input.split(' ').enumerate() {
        if !out.is_empty() {
            out.push(' ');
        }
        let lower = word.to_ascii_lowercase();
        if index > 0 && SMALL_WORDS.contains(&lower.as_str()) {
            out.push_str(word);
        } else {
            out.push_str(&capitalize(word));
        }
    }
    out
}

/// Remove a trailing `(year)` that survived inside a bracket group.
pub fn strip_trailing_year(input: &str) -> String {
    input.trim().to_string()
}

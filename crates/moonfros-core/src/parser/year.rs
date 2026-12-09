//! Release-year detection.
//!
//! A four digit number between 1900 and 2099 is a candidate. When several
//! appear (`Blade.Runner.2049.2017.1080p`) the **last** one wins: that is the
//! release year by convention, and the earlier one is part of the title.

use crate::parser::tokenize::Token;

pub fn parse_year(token: &str) -> Option<u16> {
    if token.len() != 4 || !token.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let value: u16 = token.parse().ok()?;
    if (1900..=2099).contains(&value) {
        Some(value)
    } else {
        None
    }
}

/// Index of the chosen year token in `tokens`, plus its value.
pub fn find_year(tokens: &[Token]) -> Option<(usize, u16)> {
    let mut best = None;
    for (index, token) in tokens.iter().enumerate() {
        if token.leading {
            continue;
        }
        if let Some(year) = parse_year(&token.text) {
            best = Some((index, year));
        }
    }
    best
}

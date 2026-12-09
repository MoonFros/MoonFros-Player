//! Splits a file name into tokens.
//!
//! The tokenizer keeps three facts that the rest of the parser needs:
//!
//! * `bracketed` — the token came from `[...]`, `(...)` or `{...}`,
//! * `leading` — the token is part of a bracket group at the very start of the
//!   name (`[SubsPlease] ...`), which is where fansub release groups live,
//! * `dash_before` — a `-` separated this token from the previous one, which is
//!   how `x264-GROUP` and anime `Title - 01` are written.
//!
//! Dots and underscores are separators, except inside short numeric versions
//! such as `2.0` or `5.1`, so `Movie.Name.2.0.2012` keeps `2.0` together.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub text: String,
    pub bracketed: bool,
    pub leading: bool,
    pub dash_before: bool,
}

impl Token {
    pub fn lower(&self) -> String {
        self.text.to_ascii_lowercase()
    }

    pub fn is(&self, other: &str) -> bool {
        self.text.eq_ignore_ascii_case(other)
    }
}

fn flush(out: &mut Vec<Token>, cur: &mut String, depth: u32, pending_dash: &mut bool) {
    if !cur.is_empty() {
        out.push(Token {
            text: std::mem::take(cur),
            bracketed: depth > 0,
            leading: false,
            dash_before: *pending_dash,
        });
        *pending_dash = false;
    }
}

fn digit_run_before(chars: &[char], i: usize) -> usize {
    let mut run = 0;
    let mut j = i;
    while j > 0 && chars[j - 1].is_ascii_digit() {
        run += 1;
        j -= 1;
    }
    run
}

fn digit_run_after(chars: &[char], i: usize) -> usize {
    let mut run = 0;
    let mut j = i + 1;
    while j < chars.len() && chars[j].is_ascii_digit() {
        run += 1;
        j += 1;
    }
    run
}

/// Split `input` into tokens. Never returns empty tokens.
pub fn tokenize(input: &str) -> Vec<Token> {
    let chars: Vec<char> = input.chars().collect();
    let mut out: Vec<Token> = Vec::new();
    let mut cur = String::new();
    let mut depth: u32 = 0;
    let mut pending_dash = false;
    let mut leading_range: Option<(usize, usize)> = None;
    let mut group_start: Option<(usize, bool)> = None;

    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let prev = if i > 0 { Some(chars[i - 1]) } else { None };
        let next = chars.get(i + 1).copied();

        match c {
            '[' | '(' | '{' => {
                flush(&mut out, &mut cur, depth, &mut pending_dash);
                if depth == 0 {
                    group_start = Some((out.len(), i == 0));
                }
                depth += 1;
            }
            ']' | ')' | '}' => {
                flush(&mut out, &mut cur, depth, &mut pending_dash);
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    if let Some((start, at_start)) = group_start.take() {
                        if at_start {
                            leading_range = Some((start, out.len()));
                        }
                    }
                }
            }
            c if c.is_whitespace() => {
                flush(&mut out, &mut cur, depth, &mut pending_dash);
            }
            '.' | '_' => {
                let keep = c == '.'
                    && matches!(prev, Some(p) if p.is_ascii_digit())
                    && matches!(next, Some(n) if n.is_ascii_digit())
                    && digit_run_before(&chars, i) <= 2
                    && digit_run_after(&chars, i) <= 2;
                if keep {
                    cur.push('.');
                } else {
                    flush(&mut out, &mut cur, depth, &mut pending_dash);
                }
            }
            '-' | '+' | '|' => {
                let keep = c == '-'
                    && matches!(prev, Some(p) if p.is_alphabetic())
                    && matches!(next, Some(n) if n.is_alphabetic());
                if keep {
                    cur.push('-');
                } else {
                    flush(&mut out, &mut cur, depth, &mut pending_dash);
                    pending_dash = true;
                }
            }
            ':' => {
                let keep = matches!(prev, Some(p) if p.is_alphanumeric())
                    && matches!(next, Some(n) if n.is_alphabetic());
                if keep {
                    cur.push(':');
                } else {
                    flush(&mut out, &mut cur, depth, &mut pending_dash);
                }
            }
            '\'' | '"' => {
                // Keep apostrophes inside words ("Ocean's"), drop quote marks.
                if matches!(prev, Some(p) if p.is_alphanumeric())
                    && matches!(next, Some(n) if n.is_alphanumeric())
                {
                    cur.push(c);
                }
            }
            ',' | ';' | '/' | '\\' | '~' | '&' | '=' | '*' | '?' | '!' => {
                flush(&mut out, &mut cur, depth, &mut pending_dash);
            }
            _ => cur.push(c),
        }
        i += 1;
    }
    flush(&mut out, &mut cur, depth, &mut pending_dash);

    if let Some((start, end)) = leading_range {
        if end < out.len() {
            for token in &mut out[start..end] {
                token.leading = true;
            }
        }
    }

    out
}

/// Convenience for callers that only want the token text.
pub fn words(input: &str) -> Vec<String> {
    tokenize(input).into_iter().map(|t| t.text).collect()
}

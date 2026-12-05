//! The PHP casts `OpenSpout` applies to the text of a file.

/// PHP `trim()` with its default characters.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\0', '\u{0B}'])
}

const WHITESPACE: [char; 6] = [' ', '\t', '\n', '\r', '\u{0B}', '\u{0C}'];

/// A number PHP reads from text: an int when it has no fraction or exponent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Number {
    Int(i64),
    Float(f64),
}

/// The length of the numeric prefix of `text`: sign, digits, fraction and exponent.
fn numeric_length(text: &str) -> Option<(usize, bool)> {
    let bytes = text.as_bytes();
    let mut position = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let digits_start = position;
    while bytes.get(position).is_some_and(u8::is_ascii_digit) {
        position += 1;
    }
    let mut integer = true;
    let mut digits = position - digits_start;
    if bytes.get(position) == Some(&b'.') {
        let fraction_start = position + 1;
        let mut end = fraction_start;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        if digits > 0 || end > fraction_start {
            digits += end - fraction_start;
            position = end;
            integer = false;
        }
    }
    if digits == 0 {
        return None;
    }
    if matches!(bytes.get(position), Some(b'e' | b'E')) {
        let mut end = position + 1;
        if matches!(bytes.get(end), Some(b'+' | b'-')) {
            end += 1;
        }
        let exponent_start = end;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        if end > exponent_start {
            position = end;
            integer = false;
        }
    }
    Some((position, integer))
}

fn parse(text: &str, integer: bool) -> Number {
    if integer && let Ok(value) = text.parse::<i64>() {
        return Number::Int(value);
    }
    Number::Float(text.parse::<f64>().unwrap_or_default())
}

/// The number of a PHP numeric string, surrounding whitespace allowed; `None` when it isn't one.
pub(crate) fn numeric(text: &str) -> Option<Number> {
    let trimmed = text
        .trim_start_matches(WHITESPACE)
        .trim_end_matches(WHITESPACE);
    let (length, integer) = numeric_length(trimmed)?;
    (length == trimmed.len()).then(|| parse(trimmed, integer))
}

fn prefix(text: &str) -> Option<Number> {
    let text = text.trim_start_matches(WHITESPACE);
    let (length, integer) = numeric_length(text)?;
    Some(parse(&text[..length], integer))
}

/// PHP `(float) $text`.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn float(text: &str) -> f64 {
    match prefix(text) {
        Some(Number::Int(value)) => value as f64,
        Some(Number::Float(value)) => value,
        None => 0.0,
    }
}

/// PHP `(int) $text`.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn int(text: &str) -> i64 {
    match prefix(text) {
        Some(Number::Int(value)) => value,
        Some(Number::Float(value)) if value.is_finite() => value as i64,
        _ => 0,
    }
}

/// PHP `(bool) $text`.
pub(crate) fn bool(text: &str) -> bool {
    !text.is_empty() && text != "0"
}

/// PHP `(string) $float` with `precision = 14`.
pub(crate) fn float_to_string(value: f64) -> String {
    if value.is_nan() {
        return "NAN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "INF" } else { "-INF" }.to_owned();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_owned();
    }
    let scientific = format!("{:.13e}", value.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or_default();
    let digits: String = mantissa.replace('.', "");
    let digits = digits.trim_end_matches('0');
    let sign = if value < 0.0 { "-" } else { "" };
    if !(-4..14).contains(&exponent) {
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() { "0" } else { rest };
        let exponent_sign = if exponent < 0 { '-' } else { '+' };
        return format!("{sign}{first}.{rest}E{exponent_sign}{}", exponent.abs());
    }
    let point = exponent + 1;
    if point <= 0 {
        let zeros = "0".repeat(usize::try_from(-point).unwrap_or_default());
        return format!("{sign}0.{zeros}{digits}");
    }
    let point = usize::try_from(point).unwrap_or_default();
    if digits.len() <= point {
        format!("{sign}{digits}{}", "0".repeat(point - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..point], &digits[point..])
    }
}

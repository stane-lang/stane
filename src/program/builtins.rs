//! Closed set of pure calls. No host handle, dynamic dispatch or mutation.
use super::{compiler::Check, Type, Value};
use crate::Diagnostic;
use std::sync::Arc;

pub(super) fn known(name: &str) -> bool {
    matches!(
        name,
        "bytes" | "nonempty" | "contains" | "starts_with" | "ends_with" | "trim" | "join"
            | "is_ascii_digits" | "is_valid_date" | "is_valid_time" | "is_valid_timestamp"
            | "timestamp_before"
            | "len" | "at" | "min" | "max" | "abs" | "parse_int" | "recover"
    )
}

pub(super) fn signature(name: &str, args: &[Type]) -> Option<Type> {
    use Type::{Bool, Int, List, Optional, Text};
    Some(match (name, args) {
        ("bytes", [Text]) | ("len", [List(_)]) => Int,
        ("nonempty" | "is_ascii_digits" | "is_valid_date" | "is_valid_time"
            | "is_valid_timestamp", [Text]) => Bool,
        ("contains" | "starts_with" | "ends_with", [Text, Text]) => Bool,
        ("timestamp_before", [Text, Text]) => Optional(Arc::new(Bool)),
        ("trim", [Text]) | ("join", [Text, Text]) => Text,
        ("at", [List(element), Int]) => Optional(element.clone()),
        ("min" | "max", [Int, Int]) | ("abs", [Int]) => Int,
        ("parse_int", [Text]) => Optional(Arc::new(Int)),
        _ => return None,
    })
}

fn trimmed(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\r', '\n'])
}

fn optional(element: Type, value: Option<Value>) -> Value {
    let tag = if value.is_some() { "Some" } else { "None" };
    Value::Tagged(Type::Optional(Arc::new(element)), tag.into(), value.map(Arc::new))
}

fn ascii_digits(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.iter().all(u8::is_ascii_digit)
}

// Calendar fields have exactly two or four digits. Work on bytes so that even
// malformed input with a multi-byte character at a separator is safe to read.
fn decimal(field: &[u8]) -> Option<u16> {
    if !ascii_digits(field) {
        return None;
    }
    std::str::from_utf8(field).ok()?.parse().ok()
}

fn valid_date(date: &[u8]) -> bool {
    if date.len() != 10 || date[4] != b'-' || date[7] != b'-' {
        return false;
    }
    let (Some(year), Some(month), Some(day)) = (
        decimal(&date[..4]), decimal(&date[5..7]), decimal(&date[8..]),
    ) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last_day = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return false,
    };
    year != 0 && (1..=last_day).contains(&day)
}

fn valid_time(time: &[u8]) -> bool {
    time.len() == 8 && time[2] == b':' && time[5] == b':'
        && matches!(decimal(&time[..2]), Some(0..=23))
        && matches!(decimal(&time[3..5]), Some(0..=59))
        && matches!(decimal(&time[6..]), Some(0..=59))
}

fn valid_timestamp(text: &str) -> bool {
    let stamp = text.as_bytes();
    stamp.len() == 20 && stamp[10] == b'T' && stamp[19] == b'Z'
        && valid_date(&stamp[..10]) && valid_time(&stamp[11..19])
}

fn parse_int(text: &str) -> Option<i64> {
    // Match integer literals, without accepting a leading '+' or whitespace.
    let digits = text.strip_prefix('-').unwrap_or(text);
    if (digits.len() > 1 && digits.starts_with('0')) || !ascii_digits(digits.as_bytes()) {
        return None;
    }
    text.parse().ok()
}

pub(super) fn apply(name: &str, args: &[Value], at: usize) -> Check<Value> {
    use Value::{Bool, Int, List, Text};
    let fault = |code, message: &'static str| Diagnostic::new(code, at, at + name.len(), message);
    Ok(match (name, args) {
        ("bytes", [Text(s)]) => Int(s.len() as i64),
        ("nonempty", [Text(s)]) => Bool(!trimmed(s).is_empty()),
        ("contains", [Text(s), Text(part)]) => Bool(s.contains(part.as_str())),
        ("starts_with", [Text(s), Text(prefix)]) => Bool(s.starts_with(prefix.as_str())),
        ("ends_with", [Text(s), Text(suffix)]) => Bool(s.ends_with(suffix.as_str())),
        ("is_ascii_digits", [Text(s)]) => Bool(ascii_digits(s.as_bytes())),
        ("is_valid_date", [Text(s)]) => Bool(valid_date(s.as_bytes())),
        ("is_valid_time", [Text(s)]) => Bool(valid_time(s.as_bytes())),
        ("is_valid_timestamp", [Text(s)]) => Bool(valid_timestamp(s)),
        ("timestamp_before", [Text(left), Text(right)]) => {
            // Fixed-width UTC instants sort in chronological order only after validation.
            let valid = valid_timestamp(left) && valid_timestamp(right);
            optional(Type::Bool, valid.then(|| Bool(left < right)))
        }
        ("trim", [Text(s)]) => Text(trimmed(s).to_owned()),
        ("join", [Text(left), Text(right)]) => {
            if left.len() + right.len() > 1024 {
                return Err(fault("ST130", "text exceeds 1,024 UTF-8 bytes"));
            }
            Text(format!("{left}{right}"))
        }
        ("len", [List(_, items)]) => Int(items.len() as i64),
        ("at", [List(element, items), Int(index)]) => {
            let value = usize::try_from(*index).ok().and_then(|i| items.get(i));
            optional(element.clone(), value.cloned())
        }
        ("min", [Int(a), Int(b)]) => Int((*a).min(*b)),
        ("max", [Int(a), Int(b)]) => Int((*a).max(*b)),
        ("abs", [Int(n)]) => Int(n.checked_abs().ok_or_else(|| fault("ST202", "integer overflow"))?),
        ("parse_int", [Text(s)]) => optional(Type::Int, parse_int(s).map(Int)),
        _ => return Err(fault("ST200", "invalid built-in call")),
    })
}

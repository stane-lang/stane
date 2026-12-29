//! Side-effect-free editor operations. Diagnostics and symbols may read dependencies.
mod symbols;
pub use symbols::{identifier, symbols, Symbol};
use crate::lexer::{Kind, Token};
use crate::{check_source, program, source_tokens, MAX_SOURCE_BYTES};
use std::fmt::Write;
use std::fs::File;
use std::io::Read;
use std::path::Path;

fn quoted(text: &str) -> String {
    let mut s = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            '\0'..='\x1f' | '\u{2028}' | '\u{2029}' => {
                write!(s, "\\u{:04x}", ch as u32).unwrap();
            }
            _ => s.push(ch),
        }
    }
    s.push('"');
    s
}

fn issue(path: &str, line: usize, column: usize, code: &str, message: &str) -> String {
    format!(
        "{{\"path\":{},\"line\":{line},\"column\":{column},\"code\":{},\"message\":{}}}",
        quoted(path), quoted(code), quoted(message)
    )
}

// A link error can refer to the whole application and start with the code.
// Prefer an explicit location and split its numeric suffix from the right
// so Windows drive names survive.
fn module_issue(path: &str, report: &str) -> String {
    let (location, body) = match report.split_once(": ST") {
        Some((file, rest)) => (Some(file), rest),
        None => (None, report.strip_prefix("ST").unwrap_or_default()),
    };
    let Some((number, message)) = body.split_once(' ').filter(|(number, _)| {
        number.len() == 3 && number.bytes().all(|b| b.is_ascii_digit())
    }) else {
        return issue(path, 1, 1, "ST140", report);
    };
    let code = format!("ST{number}");
    let Some(location) = location else { return issue(path, 1, 1, &code, message) };
    if let Some((prefix, col)) = location.rsplit_once(':') {
        if let Some((file, row)) = prefix.rsplit_once(':') {
            if let (Ok(line), Ok(column)) = (row.parse(), col.parse()) {
                return issue(file, line, column, &code, message);
            }
        }
    }
    issue(location, 1, 1, &code, message)
}

/// Check one source file without executing its entry, native tests or agents.
/// On failure return one JSON line with one-based Unicode scalar coordinates.
pub fn diagnostics(path: &Path) -> Result<(), String> {
    let name = path.to_string_lossy();
    let mut bytes = Vec::new();
    let read = || -> std::io::Result<File> {
        if !std::fs::metadata(path)?.is_file() {
            return Err(std::io::Error::other("expected a regular source file"));
        }
        File::open(path)
    };
    read().and_then(|f| f.take(MAX_SOURCE_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| issue(&name, 1, 1, "ST100", &e.to_string()))?;
    buffer_diagnostics(path, &bytes)
}

/// Check a replacement entry in memory. Keep the CLI diagnostic format and
/// read dependencies and locks through the same compiler loaders.
pub fn buffer_diagnostics(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let name = path.to_string_lossy();
    if crate::application::is_entry(bytes) {
        return crate::application::load_buffer(path, bytes).map(|_| ()).map_err(|e| module_issue(&name, &e));
    }
    if crate::tasks::is_task(bytes) {
        return crate::tasks::load_buffer(path, bytes).map(|_| ()).map_err(|e| module_issue(&name, &e));
    }
    match check_source(bytes) {
        Ok(_) => Ok(()),
        Err(d) if d.code == "ST140" =>
            program::load_buffer(path, bytes).map(|_| ()).map_err(|e| module_issue(&name, &e)),
        Err(d) => {
            let (line, col) = d.line_column(bytes);
            Err(issue(&name, line, col, d.code, &d.message))
        }
    }
}

/// Check a library in the context of a saved, locked application already
/// open in the editor. A library need not have a separate entry lock.
/// Only the active buffer is overlaid. Never discover other entries on disk.
pub fn project_diagnostics(
    path: &Path, text: &str, entries: impl Iterator<Item = std::path::PathBuf>,
) -> Result<(), String> {
    let library = source_tokens(text.as_bytes(), true)
        .is_ok_and(|ts| ts.get(2).is_some_and(|t| t.text == "module"));
    if library {
        for entry in entries.take(32) {
            if entry == path { continue; }
            if program::load(&entry).is_ok_and(|p| p.source_files().skip(1).any(|f| f == path)) {
                let buffers = std::collections::BTreeMap::from([(path.to_owned(), text.to_owned())]);
                return program::preview_buffers(&entry, &buffers)
                    .map(|_| ()).map_err(|e| module_issue(&path.to_string_lossy(), &e));
            }
        }
    }
    buffer_diagnostics(path, text.as_bytes())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Block,
    Arguments,
    List,
    Import,
    Generic,
}

impl Group {
    fn close(self) -> &'static str {
        match self {
            Self::Block | Self::Import => "}",
            Self::Arguments => ")",
            Self::List => "]",
            Self::Generic => ">",
        }
    }
}

// A type application and an integer comparison both begin with '<'. Only
// close up the former if its arguments really are a delimited list of types.
// Restrict lookahead even for incomplete buffers supplied by an editor.
fn type_arguments(tokens: &[Token<'_>]) -> bool {
    let mut depth = 1;
    let mut need_type = true;
    for t in tokens.iter().take(512) {
        if need_type {
            if t.kind != Kind::Ident && t.text != "Text" { return false; }
            need_type = false;
            continue;
        }
        match t.text {
            "<" => {
                depth += 1;
                need_type = true;
            }
            "," => need_type = true,
            ">" => {
                depth -= 1;
                if depth == 0 { return true; }
            }
            _ => return false,
        }
    }
    false
}

/// Decide the space before the token, then update the open delimiter stack.
/// Lexemes come from the shared scanner. Braces inside text never reach here.
fn spacing(tokens: &[Token<'_>], i: usize, stack: &mut Vec<Group>) -> Result<bool, String> {
    let word = tokens[i].text;
    let prev = |n| i.checked_sub(n).map_or("", |k| tokens[k].text);
    let (a, b) = (prev(1), prev(2));
    let top = stack.last().copied();
    let open = match word {
        "{" if a == ":" && b == ":" => Some(Group::Import),
        "{" => Some(Group::Block),
        "(" => Some(Group::Arguments),
        "[" => Some(Group::List),
        "<" if i > 0 && tokens[i - 1].kind == Kind::Ident
            && type_arguments(&tokens[i + 1..]) => Some(Group::Generic),
        _ => None,
    };
    let closes = top.is_some_and(|g| g.close() == word);
    let call = word == "(" && i > 0 && (
        a == ">" || (matches!(tokens[i - 1].kind, Kind::Ident | Kind::Keyword)
            && !matches!(a, "if" | "return" | "assert" | "requires" | "ensures"
                | "and" | "or" | "not" | "in" | "match"))
    );
    let unary = a == "-" && matches!(b,
        "" | "(" | "[" | "," | ":" | "=" | "return" | "+" | "-" | "*" | "/" | "%"
        | "<" | ">" | "==" | "!=" | "<=" | ">=" | "=>" | "assert" | "if"
    );
    let tight = call || unary || matches!(word, "," | ":" | "." | ")" | "]")
        || matches!(a, "." | "!" | "(" | "[")
        || (a == ":" && b == ":")
        || (a == "{" && (word == "}" || top == Some(Group::Import)))
        || (a == "<" && top == Some(Group::Generic))
        || open == Some(Group::Generic)
        || (closes && matches!(top, Some(Group::Import | Group::Generic)));
    if let Some(group) = open {
        stack.push(group);
    } else if closes {
        stack.pop();
    } else if matches!(word, "}" | ")" | "]") {
        return Err(format!("unmatched {word} at byte {}", tokens[i].start));
    }
    Ok(!tight)
}

/// Normalise spaces and indentation while retaining line breaks, comments
/// and exact literal spelling. No path or execution context is required.
pub fn format(source: &[u8]) -> Result<String, String> {
    let scanned = source_tokens(source, true).map_err(|d| {
        let (line, col) = d.line_column(source);
        format!("{line}:{col}: {} {}", d.code, d.message)
    })?;
    let tokens = &scanned[..scanned.len() - 1]; // exclude EOF
    let text = std::str::from_utf8(source).map_err(|_| "invalid UTF-8")?;
    // Interior whitespace in recorded replies counts towards the output
    // budget. Keep the complete mock section byte-for-byte up to its end.
    let end = tokens.windows(2)
        .find(|pair| pair[0].text == "}" && pair[1].text == "mock")
        .map_or(text.len(), |pair| pair[1].start);
    let mut result = String::new();
    let mut stack: Vec<Group> = Vec::new();
    let (mut offset, mut i) = (0, 0);
    let mut blank = false;
    for line in text[..end].split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let first = i;
        let mut body = String::new();
        let mut tail = start;
        let mut depth = stack.len();
        let mut leading = true;
        while i < tokens.len() && tokens[i].start < offset {
            if leading && stack.last().is_some_and(|g| g.close() == tokens[i].text) {
                depth -= 1;
            } else {
                leading = false;
            }
            if spacing(tokens, i, &mut stack)? && i != first { body.push(' '); }
            body.push_str(tokens[i].text);
            tail = tokens[i].end;
            i += 1;
        }
        let comment = text[tail..offset].trim_matches([' ', '\t', '\n', '\r']);
        if !comment.is_empty() {
            if !body.is_empty() { body.push(' '); }
            body.push_str(comment);
        }
        if body.is_empty() {
            blank = !result.is_empty();
            continue;
        }
        if blank { result.push('\n'); }
        blank = false;
        if result.len() + depth * 4 + body.len() + 1 > MAX_SOURCE_BYTES {
            return Err("formatted source exceeds 65,536 bytes".into());
        }
        result.push_str(&"    ".repeat(depth));
        result.push_str(&body);
        result.push('\n');
    }
    if !stack.is_empty() { return Err("unclosed delimiter".into()); }
    if end != text.len() {
        if blank { result.push('\n'); }
        result.push_str(text[end..].trim_end_matches([' ', '\t', '\r', '\n']));
        result.push('\n');
    }
    // Prevent adjacent punctuation from accidentally forming a new token.
    let after = source_tokens(result.as_bytes(), true).map_err(|d| d.message)?;
    if !after.iter().map(|t| t.text).eq(scanned.iter().map(|t| t.text)) {
        return Err("formatting would change the program's tokens".into());
    }
    Ok(result)
}

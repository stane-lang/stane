//! Borrow raw lexemes so diagnostics refer to the original UTF-8 byte offsets.
use crate::Diagnostic;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Ident,
    Keyword,
    Str,
    Uint,
    Dur,
    Symbol,
    Eof,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Token<'a> {
    pub(crate) kind: Kind,
    pub(crate) text: &'a str,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

const KEYWORDS: &[&str] = &[
    "stane", "agent", "model", "local", "skill", "allow", "deny", "infer", "create", "budget",
    "calls", "time", "input", "output", "task", "Text", "delegate", "requires", "ensures",
    "publish", "to", "return", "let", "ask", "true", "false", "bytes", "nonempty", "contains",
    "join",
];

fn error(start: usize, end: usize, message: &'static str) -> Diagnostic {
    Diagnostic::new("ST100", start, end, message)
}

fn string_len(text: &str, start: usize) -> Result<usize, Diagnostic> {
    let mut chars = text.char_indices().skip(1);
    while let Some((i, ch)) = chars.next() {
        let pos = start + i;
        match ch {
            '"' => return Ok(i + 1),
            '\\' => match chars.next() {
                Some((_, '"' | '\\' | 'n' | 't' | 'r')) => {}
                Some((_, bad)) => {
                    return Err(error(pos, pos + 1 + bad.len_utf8(), "invalid string escape"));
                }
                None => return Err(error(pos, pos + 1, "incomplete string escape")),
            },
            '\0'..='\x1f' | '\x7f' => {
                return Err(error(pos, pos + 1, "unescaped control character in string"));
            }
            _ => {}
        }
    }
    Err(error(start, start + text.len(), "unterminated string"))
}

fn word_kind(word: &str, start: usize, program: bool) -> Result<Kind, Diagnostic> {
    let end = start + word.len();
    if word.as_bytes()[0].is_ascii_digit() {
        let digits = word.strip_suffix('s').unwrap_or(word);
        if digits.len() > 1 && digits.starts_with('0') {
            return Err(error(start, end, "leading zero in numeric literal"));
        }
        if digits.parse::<u32>().is_err() && (!program || digits.parse::<u64>().is_err()) {
            return Err(error(start, end, "invalid or out-of-range numeric literal"));
        }
        return Ok(if digits == word { Kind::Uint } else { Kind::Dur });
    }
    if word.len() > 64 {
        return Err(error(start, end, "identifier exceeds 64 bytes"));
    }
    Ok(if KEYWORDS.contains(&word) {
        Kind::Keyword
    } else {
        Kind::Ident
    })
}

pub(crate) fn lex(source: &str, mut program: bool) -> Result<Vec<Token<'_>>, Diagnostic> {
    let mut tokens = Vec::new();
    let mut start = 0;
    while let Some(ch) = source[start..].chars().next() {
        let rest = &source[start..];
        let (kind, len) = match ch {
            '\u{feff}' if start == 0 => return Err(error(0, 3, "unexpected UTF-8 byte order mark")),
            '\0' => return Err(error(start, start + 1, "unexpected NUL byte")),
            '\r' if !rest.starts_with("\r\n") => {
                return Err(error(start, start + 1, "bare carriage return"));
            }
            ' ' | '\t' | '\r' | '\n' => {
                start += 1;
                continue;
            }
            '/' if rest.starts_with("//") => {
                // Leave line endings and forbidden NULs for the checks above.
                start += rest.find(['\r', '\n', '\0']).unwrap_or(rest.len());
                continue;
            }
            '"' => (Kind::Str, string_len(rest, start)?),
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' => {
                // Consume the entire word so "2sfoo" cannot become two tokens.
                let len = rest
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count();
                let word = &rest[..len];
                // Keep punctuation and numeric limits of the earlier profiles intact.
                if tokens.len() == 2 && matches!(word, "unit" | "type" | "enum" | "fn" | "test" | "import" | "module" | "constraint" | "application") {
                    program = true;
                }
                (word_kind(word, start, program)?, len)
            }
            _ if matches!(
                rest.get(..2),
                Some("->" | "&&" | "||" | "==" | "!=" | "<=" | ">=")
            ) => (Kind::Symbol, 2),
            '=' if program && rest.starts_with("=>") => (Kind::Symbol, 2),
            '.' | '-' | '+' | '*' | '/' | '%' | '[' | ']' if program => (Kind::Symbol, 1),
            '(' | ')' | '{' | '}' | ':' | ',' | '=' | '!' | '<' | '>' => (Kind::Symbol, 1),
            _ => return Err(error(start, start + ch.len_utf8(), "unexpected character")),
        };
        let end = start + len;
        tokens.push(Token {
            kind,
            text: &source[start..end],
            start,
            end,
        });
        start = end;
    }
    tokens.push(Token {
        kind: Kind::Eof,
        text: "",
        start,
        end: start,
    });
    Ok(tokens)
}

//! Stane language profiles and the local enforcement runtime.
//! Parsing a programme never grants permission or invokes the broker.
#![forbid(unsafe_code)]

pub mod boundary;
pub mod editor;
pub mod policy;
pub mod program;
pub mod restricted;
pub use program::{application, tasks};
pub mod workflow;
mod lexer;
mod parser;

use lexer::{Kind, Token};

pub const MAX_SOURCE_BYTES: usize = 65_536;

/// A half-open byte range in the original input. EOF errors have an empty range.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub start: usize,
    pub end: usize,
    pub message: String,
}

impl Diagnostic {
    fn new(code: &'static str, start: usize, end: usize, message: impl Into<String>) -> Self {
        Self {
            code,
            start,
            end,
            message: message.into(),
        }
    }

    /// One-based line and Unicode scalar column, even for malformed input.
    pub fn line_column(&self, source: &[u8]) -> (usize, usize) {
        let prefix = &source[..self.start.min(source.len())];
        let line = 1 + prefix.iter().filter(|&&b| b == b'\n').count();
        let start = prefix.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        let column = 1 + String::from_utf8_lossy(&prefix[start..]).chars().count();
        (line, column)
    }
}

fn tokens(source: &[u8]) -> Result<Vec<Token<'_>>, Diagnostic> {
    source_tokens(source, false)
}

fn source_tokens(source: &[u8], program: bool) -> Result<Vec<Token<'_>>, Diagnostic> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(Diagnostic::new(
            "ST100",
            MAX_SOURCE_BYTES,
            MAX_SOURCE_BYTES + 1,
            "source exceeds 65,536 bytes",
        ));
    }
    let text = std::str::from_utf8(source).map_err(|error| {
        let start = error.valid_up_to();
        let end = error.error_len().map_or(source.len(), |n| start + n);
        Diagnostic::new("ST100", start, end, "expected UTF-8 source")
    })?;
    lexer::lex(text, program)
}

/// A checked input is a recognised contract, policy or bounded workflow.
#[derive(Debug)]
pub enum Source {
    Contract,
    Policy(policy::Policy),
    Workflow(workflow::Workflow),
    Program(program::Program),
    Task(tasks::Task),
    Application(Box<application::Application>),
}

fn parse(source: &[u8], enforce_edition: bool) -> Result<Source, Diagnostic> {
    let tokens = tokens(source)?;
    if tokens.get(2).is_some_and(|token| token.text == "application") {
        application::check_entry(source)?;
        return Err(Diagnostic::new("ST140", tokens[2].start, tokens[2].end,
            "use application::load to resolve a task and guard"));
    }
    if tokens.get(2).is_some_and(|token| matches!(token.text, "unit" | "type" | "enum" | "fn" | "test" | "import" | "module" | "constraint")) {
        if tokens.iter().any(|token| token.text == "task") {
            return tasks::compile(source).map(Source::Task);
        }
        return program::compile_source_tokens(&tokens, source).map(Source::Program);
    }
    if tokens.get(2).is_some_and(|token| token.text == "policy") {
        return policy::compile_tokens(&tokens).map(Source::Policy);
    }
    if tokens.get(2).is_some_and(|token| token.text == "workflow") {
        return workflow::compile_tokens(&tokens).map(Source::Workflow);
    }
    parser::parse(&tokens)?;
    // A complete legacy contract always starts with the keyword and quoted edition.
    let edition = tokens[1];
    if enforce_edition && edition.text != "\"0.1\"" {
        return Err(Diagnostic::new(
            "ST102",
            edition.start,
            edition.end,
            "unsupported edition, expected \"0.1\"",
        ));
    }
    Ok(Source::Contract)
}

/// Recognise the earlier contract grammar without checking its version.
/// Standalone policies and workflows must pass their own complete compiler checks.
pub fn parse_syntax(source: &[u8]) -> Result<(), Diagnostic> {
    parse(source, false).map(|_| ())
}

/// Check without issuing any permission or invoking the broker.
pub fn check_source(source: &[u8]) -> Result<Source, Diagnostic> {
    parse(source, true)
}

pub fn check_syntax(source: &[u8]) -> Result<(), Diagnostic> {
    check_source(source).map(|_| ())
}

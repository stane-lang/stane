//! Task declarations can import reviewed pure helpers using the same lock as
//! a decision module. Compile the entire plan before updating the lock.
use super::super::{modules, typed, Data};
use super::{parser, Program, Schema, Task};
use std::path::{Path, PathBuf};

pub fn is_task(bytes: &[u8]) -> bool {
    crate::source_tokens(bytes, true).is_ok_and(|tokens| {
        tokens.get(2).is_some_and(|t| matches!(t.text, "unit" | "import" | "type" | "enum" | "fn" | "constraint"))
            && tokens.iter().any(|t| t.text == "task")
    })
}

fn build(path: &Path, verify: bool) -> Result<(Task, Option<Vec<u8>>), String> {
    let source = modules::regular(path, crate::MAX_SOURCE_BYTES)?;
    compile_entry(path, &source, verify)
}

/// Check an editor buffer without updating any dependency locks.
pub fn load_buffer(path: &Path, source: &[u8]) -> Result<Task, String> {
    compile_entry(path, source, true).map(|(task, _)| task)
}

fn compile_entry(path: &Path, source: &[u8], verify: bool) -> Result<(Task, Option<Vec<u8>>), String> {
    let at = |d: crate::Diagnostic| {
        let (line, col) = d.line_column(source);
        format!("{}:{line}:{col}: {} {}", path.display(), d.code, d.message)
    };
    let tokens = crate::source_tokens(source, true).map_err(&at)?;
    if !tokens.get(2).is_some_and(|t| t.text == "import") {
        return Ok((parser::compile(source).map_err(at)?, None));
    }
    let first = tokens.iter().position(|t| t.text == "agent")
        .ok_or_else(|| format!("{}: ST101 expected an agent", path.display()))?;
    let (p, snapshot) = modules::task_prefix(path, &source[..tokens[first].start], source.len(), verify)?;
    let task = parser::compile_tail(source, &tokens, first, p).map_err(at)?;
    Ok((task, snapshot))
}

/// The checked task owns a frozen program and ordered mock transcript.
pub fn load(path: &Path) -> Result<Task, String> {
    build(path, true).map(|(task, _)| task)
}

pub fn lock(path: &Path) -> Result<PathBuf, String> {
    let (_, snapshot) = build(path, false)?;
    modules::replace_lock(path, &snapshot.ok_or("no task imports to lock")?)
}

impl Task {
    pub fn program(&self) -> &Program { &self.program }

    pub fn output_schema(&self) -> Schema {
        self.program.schema(&self.root.output)
    }

    pub fn has_mock(&self) -> bool { self.fixture.is_some() }

    // Decode only the checked root result, never feed it back to a compiler
    // as executable source. The shared host conversion budget still applies.
    pub(in crate::program) fn result_data(&self, output: &str) -> Result<Data, String> {
        let value = self.decode(output.as_bytes(), &self.root.output)
            .map_err(|_| "ST320 invalid task result")?;
        typed::export_data(&self.program, &value).map_err(|d| d.code.to_string())
    }
}

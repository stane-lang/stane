//! Lexical navigation for declarations in an entry and its explicit imports.
//! A partial edit may prevent compilation. In that case only use dependency
//! bytes from a verified saved graph, filtered by imports still in the buffer.
use super::{program, source_tokens, Kind, Path, Token};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Symbol {
    pub name: String,
    pub kind: String,
    pub path: PathBuf,
    /// Zero-based row and UTF-16 column of this declaration's name.
    pub line: usize,
    pub character: usize,
}

/// A token under the cursor, excluding comments, strings and member accesses.
pub fn identifier(source: &[u8], offset: usize) -> Option<&str> {
    let tokens = source_tokens(source, true).ok()?;
    let i = tokens
        .iter()
        .position(|t| t.start <= offset && offset < t.end)?;
    let token = tokens[i];
    (token.kind == Kind::Ident && (i == 0 || tokens[i - 1].text != ".")).then_some(token.text)
}

fn declarations(
    found: &mut BTreeMap<String, Symbol>,
    path: &Path,
    source: &[u8],
    tokens: &[Token<'_>],
    imported: Option<&BTreeSet<&str>>,
) {
    let mut depth = 0usize;
    for (i, pair) in tokens.windows(2).enumerate() {
        let (kind, name) = (pair[0].text, pair[1]);
        match kind {
            "{" => depth += 1,
            "}" => depth = depth.saturating_sub(1),
            "fn" | "workflow" | "type" | "enum" | "unit" | "guard" | "constraint" | "tool"
            | "agent" | "task"
                if depth == 0 && name.kind == Kind::Ident =>
            {
                if let Some(names) = imported {
                    if i == 0 || tokens[i - 1].text != "pub" || !names.contains(name.text) {
                        continue;
                    }
                }
                // Match the compiler declaration limit on incomplete edits too.
                if found.len() >= 128 {
                    break;
                }
                if found.contains_key(name.text) {
                    continue;
                }
                let prefix = std::str::from_utf8(&source[..name.start]).unwrap();
                let line = prefix.bytes().filter(|b| *b == b'\n').count();
                let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
                found.entry(name.text.to_owned()).or_insert_with(|| Symbol {
                    name: name.text.to_owned(),
                    kind: kind.to_owned(),
                    path: path.to_owned(),
                    line,
                    character,
                });
            }
            _ => {}
        }
    }
}

pub fn symbols(path: &Path, source: &[u8]) -> Vec<Symbol> {
    let Ok(tokens) = source_tokens(source, true) else {
        return Vec::new();
    };
    let mut found = BTreeMap::new();
    declarations(&mut found, path, source, &tokens, None);
    let mut imports = BTreeMap::<String, BTreeSet<&str>>::new();
    // These names are filters only. Never turn a buffer token into a path.
    let mut it = tokens.iter();
    while it.any(|t| t.text == "import") {
        let module: String = it
            .by_ref()
            .take_while(|t| t.text != "{")
            .map(|t| t.text)
            .collect();
        if let Some(name) = module.strip_suffix("::") {
            imports.entry(name.to_owned()).or_default().extend(
                it.by_ref()
                    .take_while(|t| t.text != "}")
                    .filter(|t| t.kind == Kind::Ident)
                    .map(|t| t.text),
            );
        }
    }
    if !imports.is_empty() {
        let mut add = |program: &program::Program| {
            for (name, file, bytes, tokens) in program.dependency_tokens() {
                if let Some(names) = imports.get(&name) {
                    declarations(&mut found, file, bytes, &tokens, Some(names));
                }
            }
        };
        if crate::tasks::is_task(source) {
            if let Ok(task) =
                crate::tasks::load_buffer(path, source).or_else(|_| crate::tasks::load(path))
            {
                add(task.program());
            }
        } else if let Ok(p) = program::load_buffer(path, source).or_else(|_| program::load(path)) {
            add(&p);
        }
    }
    found.into_values().collect()
}

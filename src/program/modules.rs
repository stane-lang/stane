//! File-based compilation and replay of the exact sources installed by a writer.
//! Both use the same module traversal, scopes, limits and type checker.
use super::compiler::{declarations, error, Check, Cursor};
use super::{BTreeSet, Diagnostic, Map, Program};
use crate::lexer::{Kind, Token};
use crate::{source_tokens, MAX_SOURCE_BYTES};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub mod package;

pub(super) const STRIDE: usize = MAX_SOURCE_BYTES + 1;
const MAX_FILES: usize = 32;
const MAX_BYTES: usize = 512 * 1024;
const ARCHIVE: &[u8] = b"\0stane-archive\x01";
// Eight 64-byte names, seven "::" separators and two length fields per unit.
pub const MAX_ARCHIVE_BYTES: usize = ARCHIVE.len() + MAX_BYTES + MAX_FILES * (8 * 64 + 14 + 6);

#[derive(Debug, Default)]
pub(super) struct Sources(pub(super) Vec<(PathBuf, Arc<[u8]>)>);

impl Program {
    /// Render a code or native test fault against the file that owns the span.
    /// EvalError::Input always refers to the caller's separate data buffer.
    pub fn diagnostic(&self, d: &Diagnostic) -> String {
        let Some((path, bytes)) = self.sources.0.get(d.start / STRIDE) else {
            return format!("{} {}", d.code, d.message);
        };
        let mut local = d.clone();
        local.start %= STRIDE;
        let (line, col) = local.line_column(bytes);
        format!("{}:{line}:{col}: {} {}", path.display(), d.code, d.message)
    }

    pub fn source_files(&self) -> impl Iterator<Item = &Path> {
        self.sources.0.iter().map(|(file, _)| file.as_path())
    }

    // Editor navigation must use the exact bytes that passed the lock check.
    pub(crate) fn dependency_tokens(&self) -> impl Iterator<Item = (String, &Path, &[u8], Vec<Token<'_>>)> {
        self.sources.0.iter().skip(1).filter_map(|(file, bytes)| {
            let tokens = source_tokens(bytes, true).ok()?;
            // All dependencies begin with stane "next" module <name>.
            let name = module_name(&mut Cursor(tokens.get(3..)?), false).ok()?;
            Some((name, file.as_path(), bytes.as_ref(), tokens))
        })
    }
}

pub(super) fn regular(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    let read = || -> std::io::Result<File> {
        if !fs::symlink_metadata(path)?.is_file() {
            return Err(std::io::Error::other("expected a regular file"));
        }
        File::open(path)
    };
    read().and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut data))
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if data.len() > limit { return Err(format!("{} exceeds {limit} bytes", path.display())); }
    Ok(data)
}

// Directory discovery runs library tests in the applications that use them.
pub fn is_library(path: &Path) -> bool {
    regular(path, MAX_SOURCE_BYTES).is_ok_and(|bytes| {
        source_tokens(&bytes, true).is_ok_and(|tokens| {
            tokens.get(2).is_some_and(|t| t.text == "module")
        })
    })
}

fn valid_component(word: &str) -> bool {
    word.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !matches!(word, "con" | "prn" | "aux" | "nul")
        && !(word.len() == 4 && (word.starts_with("com") || word.starts_with("lpt"))
            && word.as_bytes()[3].is_ascii_digit())
}

fn component(c: &mut Cursor<'_>) -> Check<String> {
    let t = c.cur();
    let word = t.text;
    if !matches!(t.kind, Kind::Ident | Kind::Keyword) || !valid_component(word) {
        return Err(error(t, "ST140", "expected a lowercase module name"));
    }
    c.take(word);
    Ok(word.to_owned())
}

fn module_name(c: &mut Cursor<'_>, import: bool) -> Check<String> {
    let mut name = component(c)?;
    while c.take(":") {
        c.expect(":")?;
        if import && c.take("{") { return Ok(name); }
        if name.matches("::").count() >= 7 {
            return Err(error(c.cur(), "ST130", "at most eight module components"));
        }
        name.push_str("::");
        name.push_str(&component(c)?);
    }
    if import { return Err(error(c.cur(), "ST140", "expected ::{name, ...}")); }
    Ok(name)
}

enum Origin<'a> {
    Directory { root: PathBuf, entry: Option<&'a [u8]> },
    Archived(&'a [u8]),
    Preview(&'a Map<(PathBuf, Arc<[u8]>)>),
}

struct Graph<'a> {
    origin: Origin<'a>,
    program: Program,
    visiting: Vec<String>,
    task_prefix: bool,
    // Dependency names, file indices and explicit exports. Stable lock order
    // does not depend on the filesystem or the order of sibling imports.
    units: Map<(usize, BTreeSet<String>)>,
    bytes: usize,
}

impl Graph<'_> {
    fn dependency(&self, name: &str, at: Token<'_>) -> Check<PathBuf> {
        if let Origin::Preview(files) = &self.origin {
            return files.get(name).map(|(file, _)| file.clone())
                .ok_or_else(|| error(at, "ST141", "preview cannot add an unreviewed import"));
        }
        let Origin::Directory { root, .. } = &self.origin else {
            // Diagnostic path only. Never consult the host during replay.
            return Ok(PathBuf::from(format!("{}.stane", name.replace("::", "/"))));
        };
        let mut file = root.clone();
        let mut parts = name.split("::").peekable();
        while let Some(part) = parts.next() {
            file.push(part);
            if parts.peek().is_none() {
                file.set_extension("stane");
            } else if !fs::symlink_metadata(&file).is_ok_and(|m| m.is_dir()) {
                return Err(error(at, "ST140", format!("invalid module directory for {name}")));
            }
        }
        if !file.canonicalize().is_ok_and(|p| p.starts_with(root)) {
            return Err(error(at, "ST140", format!("cannot resolve local module {name}")));
        }
        Ok(file)
    }

    fn visit(&mut self, path: PathBuf, expected: Option<&str>, at: Token<'_>) -> Check<()> {
        let index = self.program.sources.0.len();
        if index >= MAX_FILES {
            return Err(error(at, "ST130", "at most 32 files per application"));
        }
        let data: Arc<[u8]> = match &mut self.origin {
            Origin::Preview(files) => files[expected.unwrap_or("")].1.clone(),
            Origin::Directory { entry: Some(source), .. } if expected.is_none() => {
                if source.len() > MAX_SOURCE_BYTES {
                    return Err(error(at, "ST100", "entry buffer exceeds 65,536 bytes"));
                }
                Arc::from(*source)
            }
            Origin::Directory { .. } => regular(&path, MAX_SOURCE_BYTES)
                .map_err(|e| error(at, "ST140", e))?.into(),
            Origin::Archived(bytes) => read_unit(bytes, expected.unwrap_or(""))
                .ok_or_else(|| error(at, "ST142", "missing or malformed archived unit"))?.into(),
        };
        self.bytes += data.len();
        if self.bytes > MAX_BYTES {
            return Err(error(at, "ST130", "application exceeds 512 KiB"));
        }
        self.program.sources.0.push((path.clone(), data.clone()));
        let base = index * STRIDE;
        let mut tokens = source_tokens(&data, true).map_err(|mut d| {
            d.start += base;
            d.end += base;
            d
        })?;
        for t in &mut tokens {
            t.start += base;
            t.end += base;
        }
        let mut c = Cursor(&tokens);
        c.expect("stane")?;
        if !c.take("\"next\"") {
            return Err(error(c.cur(), "ST102", "typed programs require edition \"next\""));
        }
        let header = c.cur();
        let owner = if c.take("module") {
            let declared = module_name(&mut c, false)?;
            let target = expected.or_else(|| path.file_stem()?.to_str());
            if Some(declared.as_str()) != target {
                return Err(error(header, "ST140", format!("module {declared} does not match its path")));
            }
            declared
        } else if let Some(name) = expected {
            return Err(error(header, "ST140", format!("expected module {name}")));
        } else {
            String::new()
        };

        self.visiting.push(owner.clone());
        let mut scope = Map::new();
        while c.take("import") {
            let site = c.cur();
            let name = module_name(&mut c, true)?;
            if self.visiting.contains(&name) {
                let mut chain = self.visiting[1..].to_vec();
                chain.push(name);
                return Err(error(site, "ST140", format!("import cycle: {}", chain.join(" -> "))));
            }
            if !self.units.contains_key(&name) {
                let file = self.dependency(&name, site)?;
                self.visit(file, Some(&name), site)?;
            }
            let exports = &self.units[&name].1;
            loop {
                let pos = c.cur();
                let local = c.name()?;
                if !exports.contains(&local) {
                    return Err(error(pos, "ST140", format!("{name} does not export {local}")));
                }
                if scope.insert(local.clone(), format!("{name}::{local}")).is_some() {
                    return Err(error(pos, "ST110", format!("duplicate import {local}")));
                }
                if c.take("}") { break; }
                c.expect(",")?;
            }
        }
        let modular = !scope.is_empty() || !owner.is_empty();
        self.program.scope = scope;
        let task = self.task_prefix && index == 0;
        if task && !owner.is_empty() {
            return Err(error(header, "ST140", "a library cannot define a task"));
        }
        let exports = declarations(&mut c, &mut self.program, &owner, modular, task)?;
        self.visiting.pop();
        if !owner.is_empty() { self.program.exports.insert(owner.clone(), exports.clone()); }
        if expected.is_some() { self.units.insert(owner, (index, exports)); }
        Ok(())
    }

    // Exact, length-delimited source snapshots. No network, dependency cache
    // or digest implementation is needed. Never execute bytes from the lock.
    fn snapshot(&self) -> Vec<u8> {
        let mut bytes = b"stane-lock 1\n".to_vec();
        for (name, (index, _)) in &self.units {
            let data = &self.program.sources.0[*index].1;
            bytes.extend_from_slice(format!("module {name} {}\n", data.len()).as_bytes());
            bytes.extend_from_slice(data);
            bytes.push(b'\n');
        }
        bytes
    }
}

fn build<'a>(path: &Path, entry: Option<&'a [u8]>) -> Result<Graph<'a>, String> {
    build_entry(path, entry, false)
}

fn build_entry<'a>(path: &Path, entry: Option<&'a [u8]>, task_prefix: bool) -> Result<Graph<'a>, String> {
    let root = path.parent().filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new(".")).canonicalize()
        .map_err(|e| format!("cannot resolve parent of {}: {e}", path.display()))?;
    build_graph(path, Origin::Directory { root, entry }, task_prefix)
}

fn build_from<'a>(path: &Path, origin: Origin<'a>) -> Result<Graph<'a>, String> {
    build_graph(path, origin, false)
}

fn build_graph<'a>(path: &Path, origin: Origin<'a>, task_prefix: bool) -> Result<Graph<'a>, String> {
    let mut graph = Graph {
        origin, task_prefix, program: Program::default(), visiting: Vec::new(), units: Map::new(), bytes: 0,
    };
    let start = Token { kind: Kind::Eof, text: "", start: 0, end: 0 };
    graph.visit(path.to_owned(), None, start).map_err(|d| graph.program.diagnostic(&d))?;
    Ok(graph)
}

fn lock_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    PathBuf::from(name)
}

/// Compile a local entry and verify every dependency against its reviewed lock.
pub fn load(path: &Path) -> Result<Program, String> {
    Ok(verified(path, None)?.program)
}

/// Preview an unsaved entry. Only the root bytes come from the editor.
/// Resolve real imports and check the existing lock exactly as in load().
/// This neither writes the buffer to disk nor updates any lock.
pub fn load_buffer(path: &Path, source: &[u8]) -> Result<Program, String> {
    Ok(verified(path, Some(source))?.program)
}

/// Compare a verified saved application with an editor-only working copy.
/// The overlays are keyed by the file paths used by load(). After the initial
/// lock check, compilation can only read these same in-memory source units.
/// Neither program grants write authority. Installation uses archive() on disk.
pub fn preview_buffers(
    path: &Path, buffers: &std::collections::BTreeMap<PathBuf, String>,
) -> Result<(Program, Program), String> {
    let saved = verified(path, None)?;
    let unit = |i: usize| -> Result<_, String> {
        let (file, original) = &saved.program.sources.0[i];
        let data = if let Some(text) = buffers.get(file) {
            if text.len() > MAX_SOURCE_BYTES {
                return Err(format!("{}: ST100 oversized editor buffer", file.display()));
            }
            Arc::<[u8]>::from(text.as_bytes())
        } else { original.clone() };
        Ok((file.clone(), data))
    };
    let mut files = Map::from([(String::new(), unit(0)?)]);
    for (name, (index, _)) in &saved.units {
        files.insert(name.clone(), unit(*index)?);
    }
    let preview = build_from(path, Origin::Preview(&files))?;
    if preview.units.keys().ne(saved.units.keys()) {
        return Err(format!("{}: ST141 preview must keep the saved imports", path.display()));
    }
    Ok((saved.program, preview.program))
}

fn verified<'a>(path: &Path, entry: Option<&'a [u8]>) -> Result<Graph<'a>, String> {
    let graph = build(path, entry)?;
    verify_lock(path, &graph)?;
    Ok(graph)
}

fn verify_lock(path: &Path, graph: &Graph<'_>) -> Result<(), String> {
    if !graph.units.is_empty() {
        let expected = graph.snapshot();
        let file = lock_path(path);
        if !regular(&file, expected.len()).is_ok_and(|actual| actual == expected) {
            return Err(format!(
                "{}: ST141 missing or changed dependency lock. Review imports before running stane lock {}",
                file.display(), path.display()
            ));
        }
    }
    Ok(())
}

// Resolve declarations before the first agent using the normal module loader.
// Validate the complete tail before making a lock available for replacement.
pub(super) fn task_prefix(path: &Path, prefix: &[u8], total: usize, verify: bool)
    -> Result<(Program, Option<Vec<u8>>), String>
{
    let graph = build_entry(path, Some(prefix), true)?;
    if graph.bytes + total - prefix.len() > MAX_BYTES {
        return Err("ST130 task and modules exceed 512 KiB".into());
    }
    if verify { verify_lock(path, &graph)?; }
    let lock = (!graph.units.is_empty()).then(|| graph.snapshot());
    Ok((graph.program, lock))
}

/// Capture the verified application, including the root omitted by a .lock.
/// Each unit occurs once in first-import order. Store no local filesystem paths.
/// A standalone application retains the original plain-source representation.
pub fn archive(path: &Path) -> Result<Vec<u8>, String> {
    let graph = verified(path, None)?;
    if graph.program.exports.len() != graph.units.len() {
        return Err("ST142 expected an application, found a library".into());
    }
    let sources = graph.program.sources.0;
    if graph.units.is_empty() { return Ok(sources[0].1.to_vec()); }
    let mut names = vec![""; sources.len()];
    for (name, (index, _)) in &graph.units {
        names[*index] = name.as_str();
    }
    let mut out = ARCHIVE.to_vec();
    for (name, (_, data)) in names.into_iter().zip(sources) {
        // The module grammar and per-unit source cap bound both lengths.
        out.extend_from_slice(&(name.len() as u16).to_be_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(&data);
    }
    Ok(out)
}

// Consume exactly the unit requested by the parser. Names come from validated
// imports, so an archive cannot inject a second entry, a path or an extra unit.
fn read_unit<'a>(bytes: &mut &'a [u8], expected: &str) -> Option<&'a [u8]> {
    let (size, rest) = (*bytes).split_at_checked(2)?;
    let (name, rest) = rest.split_at_checked(u16::from_be_bytes(size.try_into().ok()?) as usize)?;
    if name != expected.as_bytes() { return None; }
    let (size, rest) = rest.split_at_checked(4)?;
    let len = u32::from_be_bytes(size.try_into().ok()?) as usize;
    if len > MAX_SOURCE_BYTES { return None; }
    let (data, remaining) = rest.split_at_checked(len)?;
    *bytes = remaining;
    Some(data)
}

/// Recompile a writer's stored bytes without reading a working tree or lock.
/// Trust in the stored policy depends on the writer's protected journal.
pub fn compile_archive(bytes: &[u8]) -> Result<Program, String> {
    if bytes.len() > MAX_ARCHIVE_BYTES { return Err("ST142 oversized archive".into()); }
    let Some(payload) = bytes.strip_prefix(ARCHIVE) else {
        return super::compile(bytes).map_err(|d| format!("{} {}", d.code, d.message));
    };
    let graph = build_from(Path::new("entry.stane"), Origin::Archived(payload))?;
    if !matches!(graph.origin, Origin::Archived(rest) if rest.is_empty()) || graph.units.is_empty()
        || graph.program.exports.len() != graph.units.len()
    {
        return Err("ST142 unexpected entry or extra archived data".into());
    }
    Ok(graph.program)
}

/// Explicit update only. Type-check first, then replace the complete lock in
/// one rename. A failed compilation never modifies an existing lock.
pub fn lock(path: &Path) -> Result<PathBuf, String> {
    let graph = build(path, None)?;
    if graph.units.is_empty() { return Err("no imports to lock".into()); }
    replace_lock(path, &graph.snapshot())
}

pub(super) fn replace_lock(path: &Path, snapshot: &[u8]) -> Result<PathBuf, String> {
    let target = lock_path(path);
    if fs::symlink_metadata(&target).is_ok_and(|m| !m.is_file()) {
        return Err("lock must be a regular file".into());
    }
    let temp = target.with_extension(format!("lock.{}.tmp", std::process::id()));
    let mut file = File::create_new(&temp).map_err(|e| format!("cannot stage lock: {e}"))?;
    let result = file.write_all(snapshot).and_then(|_| file.sync_all());
    drop(file);
    if let Err(e) = result.and_then(|_| fs::rename(&temp, &target)) {
        let _ = fs::remove_file(&temp);
        return Err(format!("cannot replace lock: {e}"));
    }
    Ok(target)
}

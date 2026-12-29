use super::{error, files};
use serde_json::{json, Value};
use stane::editor;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

struct Document {
    version: i64,
    text: String,
}

#[derive(Default)]
pub struct Session {
    root: Option<PathBuf>,
    pub shutdown: bool,
    docs: BTreeMap<String, Document>,
}

pub(super) fn offset(text: &str, at: &Value) -> Option<usize> {
    let row = usize::try_from(at["line"].as_u64()?).ok()?;
    let mut units = usize::try_from(at["character"].as_u64()?).ok()?;
    let mut rows = text.split('\n');
    let mut pos = 0;
    for _ in 0..row {
        pos += rows.next()?.len() + 1;
    }
    let line = rows.next()?.trim_end_matches('\r');
    for c in line.chars() {
        if units == 0 {
            break;
        }
        units = units.checked_sub(c.len_utf16())?;
        pos += c.len_utf8();
    }
    (units == 0).then_some(pos)
}

fn range(line: usize, col: usize, width: usize) -> Value {
    json!({"start":{"line":line,"character":col},"end":{"line":line,"character":col+width}})
}

pub(super) fn diagnostic(
    path: &Path,
    text: &str,
    entries: impl Iterator<Item = PathBuf>,
) -> Option<Value> {
    let report = editor::project_diagnostics(path, text, entries).err()?;
    let issue: Value = serde_json::from_str(&report).expect("compiler diagnostic JSON");
    let mut message = issue["message"].as_str()?.to_owned();
    let span = if issue["path"].as_str() == path.to_str() {
        let row = issue["line"].as_u64()?.saturating_sub(1) as usize;
        let column = issue["column"].as_u64()?.saturating_sub(1) as usize;
        let line = text
            .split('\n')
            .nth(row)
            .unwrap_or("")
            .trim_end_matches('\r');
        let mut chars = line.chars();
        let start = chars.by_ref().take(column).map(char::len_utf16).sum();
        range(row, start, chars.next().map_or(0, char::len_utf16))
    } else {
        // A dependency may have its own editor buffer. Never replace its
        // diagnostics with an error for the on-disk copy from this entry.
        message = format!(
            "{}:{}:{}: {message}",
            issue["path"].as_str()?,
            issue["line"],
            issue["column"]
        );
        range(0, 0, 0)
    };
    Some(json!({"range":span,"severity":1,"source":"stane","code":issue["code"],"message":message}))
}

fn publish(uri: &str, version: i64, problem: Option<Value>) -> Value {
    json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics",
        "params":{"uri":uri,"version":version,"diagnostics":problem.into_iter().collect::<Vec<_>>()}})
}

impl Session {
    pub fn handle(&mut self, msg: &Value) -> Option<Value> {
        let method = msg["method"].as_str()?;
        let p = &msg["params"];
        if let Some(id) = msg.get("id") {
            if self.shutdown || !(id.is_string() || id.is_i64()) {
                return Some(error(id, -32600, "Invalid request"));
            }
            if self.root.is_none() && method != "initialize" {
                return Some(error(id, -32002, "Server not initialized"));
            }
            let value = match method {
                "initialize" if self.root.is_none() => {
                    let root = p["rootUri"].as_str().and_then(files::local).or_else(|| {
                        p["workspaceFolders"][0]["uri"]
                            .as_str()
                            .and_then(files::local)
                    });
                    let Some(dir) = root.filter(|d| d.is_dir()) else {
                        return Some(error(id, -32602, "Open a local workspace folder"));
                    };
                    self.root = Some(dir);
                    json!({"capabilities":{"positionEncoding":"utf-16",
                        "textDocumentSync":{"openClose":true,"change":1,"save":true},
                        "completionProvider":{},"definitionProvider":true}})
                }
                "initialize" => return Some(error(id, -32600, "Already initialized")),
                "shutdown" => {
                    self.shutdown = true;
                    Value::Null
                }
                "textDocument/completion" | "textDocument/definition" => {
                    let Some(answer) = self.query(method, p) else {
                        return Some(error(
                            id,
                            -32602,
                            "Expected an open document and valid position",
                        ));
                    };
                    answer
                }
                _ => return Some(error(id, -32601, "Method not found")),
            };
            return Some(json!({"jsonrpc":"2.0","id":id,"result":value}));
        }
        if self.shutdown {
            return None;
        }
        let info = &p["textDocument"];
        let uri = info["uri"].as_str()?;
        if method == "textDocument/didClose" {
            return Some(publish(uri, self.docs.remove(uri)?.version, None));
        }
        let root = self.root.as_ref()?;
        let path = files::document(root, uri)?;
        let update = match method {
            "textDocument/didOpen" if self.docs.len() < 32 && !self.docs.contains_key(uri) => {
                Some(info["text"].as_str()?)
            }
            "textDocument/didChange" => {
                let [change] = p["contentChanges"].as_array()?.as_slice() else {
                    return None;
                };
                if change.get("range").is_some()
                    || self.docs.get(uri)?.version >= info["version"].as_i64()?
                {
                    return None;
                }
                Some(change["text"].as_str()?)
            }
            "textDocument/didSave" => None,
            _ => return None,
        };
        if let Some(text) = update {
            let version = info["version"].as_i64()?;
            self.docs.insert(
                uri.to_owned(),
                Document {
                    version,
                    text: text.to_owned(),
                },
            );
        }
        let doc = self.docs.get(uri)?;
        let entries = self
            .docs
            .keys()
            .filter_map(|key| files::document(root, key));
        Some(publish(
            uri,
            doc.version,
            diagnostic(&path, &doc.text, entries),
        ))
    }

    fn query(&self, method: &str, params: &Value) -> Option<Value> {
        let uri = params["textDocument"]["uri"].as_str()?;
        let root = self.root.as_ref()?;
        let path = files::document(root, uri)?;
        let text = &self.docs.get(uri)?.text;
        let byte = offset(text, &params["position"])?;
        let symbols = editor::symbols(&path, text.as_bytes());
        if method == "textDocument/completion" {
            let prefix = text[..byte]
                .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()?;
            let items = symbols
                .into_iter()
                .filter(|s| s.name.starts_with(prefix))
                .map(|s| json!({"label":s.name,"detail":s.kind}))
                .collect();
            return Some(Value::Array(items));
        }
        let target = editor::identifier(text.as_bytes(), byte)
            .and_then(|name| symbols.iter().find(|s| s.name == name));
        let Some(symbol) = target else {
            return Some(Value::Null);
        };
        let location = files::uri(&symbol.path)?;
        files::document(root, &location)?;
        Some(json!({"uri":location,"range":range(symbol.line,symbol.character,symbol.name.len())}))
    }
}

use super::*;

fn packet(out: &mut Vec<u8>, data: &[u8]) {
    write!(out, "Content-Length: {}\r\n\r\n", data.len()).unwrap();
    out.extend(data);
}

#[test]
fn framing_is_bounded_and_fails_closed() {
    for input in [
        "Content-Length: 1\r\nContent-Length: 2\r\n\r\n{}",
        "Content-Length: 524289\r\n\r\n",
        "Content-Length: 4\r\n\r\n{}",
        "Content-Length: -1\r\n\r\n",
        "Content-Type: text/plain\r\n\r\n",
        "Content-Length: 2\n\n{}",
        &"x".repeat(9000),
    ] {
        assert!(frame(&mut input.as_bytes()).is_err());
    }
}

fn request(id: i64, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","method":method,"id":id,"params":params})
}

fn notify(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","method":method,"params":params})
}

fn project() -> String {
    files::uri(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/modules")
            .canonicalize()
            .unwrap(),
    )
    .unwrap()
}

#[test]
fn full_session_checks_an_unsaved_entry_and_jumps_to_an_import() {
    let root = project();
    let uri = format!("{root}/publish.stane");
    let text = include_str!("../../../examples/modules/publish.stane");
    let bad = text.replace("return check(r)", "return true");
    let cursor = json!({"textDocument":{"uri":uri},"position":{"line":5,"character":13}});
    let mut input = Vec::new();
    packet(&mut input, b"{");
    for msg in [
        request(0, "shutdown", json!({})),
        request(1, "initialize", json!({"rootUri":root})),
        notify("initialized", json!({})),
        notify(
            "textDocument/didOpen",
            json!({"textDocument":{"uri":uri,"version":1,"text":text}}),
        ),
        request(2, "textDocument/completion", cursor.clone()),
        request(3, "textDocument/definition", cursor.clone()),
        notify(
            "textDocument/didChange",
            json!({"textDocument":{"uri":uri,"version":3},"contentChanges":[{"text":bad}]}),
        ),
        notify(
            "textDocument/didChange",
            json!({"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":text}]}),
        ),
        notify("textDocument/didSave", json!({"textDocument":{"uri":uri}})),
        notify("textDocument/didClose", json!({"textDocument":{"uri":uri}})),
        request(4, "textDocument/definition", cursor),
        request(5, "shutdown", Value::Null),
        notify("exit", Value::Null),
    ] {
        packet(&mut input, &serde_json::to_vec(&msg).unwrap());
    }
    let mut output = Vec::new();
    assert_eq!(
        run(input.as_slice(), &mut output).unwrap(),
        ExitCode::SUCCESS
    );
    let mut stream = output.as_slice();
    let mut answers = Vec::<Value>::new();
    while let Some(body) = frame(&mut stream).unwrap() {
        answers.push(serde_json::from_slice(&body).unwrap());
    }
    assert_eq!(answers.len(), 11, "{answers:#?}");
    assert_eq!(answers[0]["error"]["code"], -32700);
    assert_eq!(answers[1]["error"]["code"], -32002);
    assert_eq!(
        answers[2]["result"]["capabilities"]["positionEncoding"],
        "utf-16"
    );
    assert_eq!(answers[3]["params"]["diagnostics"], json!([]));
    assert_eq!(
        answers[4]["result"],
        json!([{"label":"check","detail":"fn"}])
    );
    assert_eq!(answers[5]["result"]["uri"], format!("{root}/review.stane"));
    assert_eq!(
        answers[5]["result"]["range"]["start"],
        json!({"line":8,"character":7})
    );
    assert_eq!(answers[6]["params"]["diagnostics"][0]["code"], "ST120");
    assert_eq!(
        answers[6]["params"]["diagnostics"][0]["range"]["start"],
        json!({"line":5,"character":4})
    );
    assert_eq!(answers[6]["params"]["version"], 3);
    assert_eq!(answers[6], answers[7]);
    assert_eq!(answers[8]["params"]["diagnostics"], json!([]));
    assert_eq!(answers[9]["error"]["code"], -32602);
    assert_eq!(answers[10]["result"], Value::Null);
}

#[test]
fn file_uris_are_local_and_bounded() {
    let uri = project();
    let root = files::local(&uri).unwrap();
    for bad in [
        "file://another-host/private.stane",
        "file:relative.stane",
        "file:///tmp/%00.stane",
        "file:///a/%5Cbad.stane",
        "file:///tmp/%xx",
        "file:////bad/path",
    ] {
        assert!(files::local(bad).is_none());
    }
    for bad in [
        "%2e%2e/private.stane",
        "x%2f..%2fprivate.stane",
        "x.stane.lock",
    ] {
        assert!(files::document(&root, &format!("{uri}/{bad}")).is_none());
    }
    assert_eq!(
        files::document(&root, &format!("{uri}/a%20b.stane")),
        Some(root.join("a b.stane"))
    );
}

#[test]
fn utf16_positions_survive_unicode_and_crlf() {
    let root = project();
    let path = files::local(&format!("{root}/scratch.stane")).unwrap();
    let text = "stane \"next\"\r\nfn check() -> Int { let x = \"🪨\" return true }";
    let error = server::diagnostic(&path, text, std::iter::empty()).unwrap();
    assert_eq!(error["code"], "ST120", "{error}");
    let pos = &error["range"]["start"];
    assert_eq!(pos["line"], 1);
    assert_eq!(server::offset(text, pos), text.find("return"));
    let split = text
        .split_once('🪨')
        .unwrap()
        .0
        .rsplit('\n')
        .next()
        .unwrap()
        .len()
        + 1;
    assert!(server::offset(text, &json!({"line":1,"character":split})).is_none());
}

#[test]
fn library_preview_uses_the_open_entry_lock_and_never_runs_tests() {
    let root = project();
    let app = files::local(&format!("{root}/publish.stane")).unwrap();
    let path = files::local(&format!("{root}/review.stane")).unwrap();
    let text = include_str!("../../../examples/modules/review.stane");
    let preview = |text: &str| server::diagnostic(&path, text, std::iter::once(app.clone()));
    assert_eq!(preview(text), None);
    let error = preview(&text.replace("return Decision.Reject", "return true")).unwrap();
    assert_eq!(error["code"], "ST120");
    assert_eq!(error["range"]["start"]["line"], 9);
    assert_eq!(
        preview(&format!(
            "{text}\ntest \"runtime failure\" {{ assert false }}"
        )),
        None
    );
}

#[cfg(unix)]
#[test]
fn symlink_components_are_refused() {
    let dir = std::env::temp_dir().join(format!("stane-analyzer-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let link = dir.join("outside");
    std::os::unix::fs::symlink(std::env::temp_dir(), &link).unwrap();
    let uri = files::uri(&link.join("other.stane")).unwrap();
    assert_eq!(files::document(&dir, &uri), None);
    std::fs::remove_file(&link).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

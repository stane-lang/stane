//! Editor commands read files and print results. They never write back,
//! ask agents or implicitly update a dependency lock.
use stane::editor::{diagnostics, format};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

const RAW: &str = "stane \"next\"\r\nfn twice(n:Int)->Int{\r\nreturn n*2 \t\r\n}";
const CLEAN: &str = "stane \"next\"\nfn twice(n: Int) -> Int {\n    return n * 2\n}\n";

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "stane-editor-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_stane"))
            .current_dir(&self.0).args(args).output().unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn unlocated_application_errors_keep_the_checker_code_in_json() {
    let project = Project::new();
    let entry = include_str!("fixtures/applications/repairs/main.stane");
    let task = include_str!("fixtures/applications/repairs/review.stane");
    fs::write(project.0.join("guard.stane"), include_bytes!("fixtures/applications/repairs/guard.stane")).unwrap();
    for (main, review, code) in [
        (entry.replace("CheckInspection", "OtherGuard"), task.to_owned(), "ST406"),
        (entry.to_owned(), task.replace("requested", "proposed"), "ST120"),
    ] {
        fs::write(project.0.join("main.stane"), main).unwrap();
        fs::write(project.0.join("review.stane"), review).unwrap();
        let check = project.cli(&["check", "main.stane"]);
        let json = project.cli(&["diagnostics", "main.stane"]);
        assert_eq!(check.status.code(), Some(2));
        assert_eq!(json.status.code(), Some(2));
        let error = String::from_utf8(check.stderr).unwrap();
        let message = error.trim_end().strip_prefix(&format!("{code} ")).unwrap();
        assert_eq!(String::from_utf8(json.stdout).unwrap().trim_end(),
            format!(r#"{{"path":"main.stane","line":1,"column":1,"code":"{code}","message":"{message}"}}"#));
    }
}

#[test]
fn format_preserves_strings_comments_and_the_division_operator() {
    let messy = r#"  stane "next" // } ]]
 fn label(x: Int)->Text{
  // { {
 if x/2 > -1{
return "https://example.test/é\"{  }"// detail
}else{
return "  "
}
}
"#;
    let expected = r#"stane "next" // } ]]
fn label(x: Int) -> Text {
    // { {
    if x / 2 > -1 {
        return "https://example.test/é\"{  }" // detail
    } else {
        return "  "
    }
}
"#;
    assert_eq!(format(messy.as_bytes()).unwrap(), expected);
    assert_eq!(format(expected.as_bytes()).unwrap(), expected);
    stane::check_source(expected.as_bytes()).unwrap();
    assert!(format(b"stane \"next\"\nfn f() -> Int {").is_err());
    assert!(format(b"// \xff").is_err());
    assert!(format(&vec![b' '; stane::MAX_SOURCE_BYTES + 1]).is_err());
}

#[test]
fn formatting_is_idempotent_across_language_profiles() {
    for example in [
        include_str!("../examples/modules/publish.stane"),
        include_str!("../examples/tasks/triage.stane"),
        include_str!("../examples/tasks/estimate.stane"),
        include_str!("../examples/types/agent-review/main.stane"),
        include_str!("fixtures/programs/build/module.stane"),
        include_str!("fixtures/workflows/submit.stane"),
        include_str!("fixtures/policies/referrals.stane"),
    ] {
        let once = format(example.as_bytes()).unwrap();
        assert_eq!(format(once.as_bytes()).unwrap(), once);
        if let Some((_, mock)) = example.split_once("mock ") {
            assert_eq!(once.split_once("mock ").unwrap().1.trim_end(), mock.trim_end());
            let task = stane::tasks::compile(once.as_bytes()).unwrap();
            assert!(task.run_mock().is_ok());
        }
    }
    let import = "stane \"next\"\nimport lib :: score :: {count , check}\n";
    assert_eq!(format(import.as_bytes()).unwrap(), "stane \"next\"\nimport lib::score::{count, check}\n");
    let generic = "type Pair < A , B > {left:A,right:B}\nfn f(p:Pair<Int,Option<Text>>)->Bool{return p.left<5}";
    assert_eq!(format(generic.as_bytes()).unwrap(),
        "type Pair<A, B> { left: A, right: B }\nfn f(p: Pair<Int, Option<Text>>) -> Bool { return p.left < 5 }\n");
}

#[test]
fn format_outputs_to_stdout_and_check_detects_drift_without_mutating_the_source() {
    let p = Project::new();
    let path = p.0.join("app.stane");
    fs::write(&path, RAW).unwrap();
    let output = p.cli(&["fmt", "app.stane"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap(), CLEAN);
    assert!(!p.cli(&["fmt", "--check", "app.stane"]).status.success());
    assert_eq!(fs::read_to_string(&path).unwrap(), RAW);
    fs::write(&path, CLEAN).unwrap();
    assert!(p.cli(&["fmt", "--check", "app.stane"]).status.success());
}

#[test]
fn diagnostics_emit_one_json_line_and_do_not_execute_valid_source() {
    let p = Project::new();
    let path = p.0.join("bad.stane");
    fs::write(&path, "stane \"next\"\nfn f() -> Int {\n    return true\n}").unwrap();
    let output = p.cli(&["diagnostics", "bad.stane"]);
    assert!(!output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert_eq!(text.trim(), r#"{"path":"bad.stane","line":3,"column":5,"code":"ST120","message":"expected Int, got Bool"}"#);
    fs::write(&path, "stane \"next\"\ntest \"fails at runtime\" { assert false }").unwrap();
    assert!(p.cli(&["diagnostics", "bad.stane"]).status.success());
    let mock = include_str!("../examples/tasks/triage.stane").replace("score: 92", "score: 1");
    fs::write(&path, mock).unwrap();
    diagnostics(&path).unwrap();
}

#[test]
fn diagnostics_escape_special_characters_and_retain_the_imported_source_location() {
    let p = Project::new();
    let missing = p.0.join("missing\n\"file.stane");
    let error = diagnostics(&missing).unwrap_err();
    assert!(error.contains("missing\\n\\\"file.stane"), "{error}");
    assert_eq!(error.lines().count(), 1);
    let app = p.0.join("app.stane");
    let lib = p.0.join("rules.stane");
    fs::write(&app, "stane \"next\"\nimport rules::{count}\nfn main() -> Int { return count() }").unwrap();
    fs::write(&lib, "stane \"next\"\nmodule rules\npub fn count() -> Int {\n    return true\n}").unwrap();
    let error = diagnostics(&app).unwrap_err();
    assert!(error.contains("rules.stane\",\"line\":4,\"column\":5,\"code\":\"ST120\""), "{error}");
    fs::write(&lib, "stane \"next\"\nmodule rules\npub fn count() -> Int { return 3 }").unwrap();
    assert!(diagnostics(&app).unwrap_err().contains("\"code\":\"ST141\""));
    assert!(!p.0.join("app.stane.lock").exists());
    stane::program::lock(&app).unwrap();
    diagnostics(&app).unwrap();
}

#[test]
fn unsaved_module_type_error_matches_cli_for_the_same_revision() {
    let p = Project::new();
    let app = p.0.join("app.stane");
    let lib = p.0.join("rules.stane");
    let entry = "stane \"next\"\nimport rules::{count}\nfn main() -> Int { return count() }";
    let bad = entry.replace("return count()", "return true");
    fs::write(&app, entry).unwrap();
    fs::write(&lib, "stane \"next\"\nmodule rules\npub fn count() -> Int { return 1 }").unwrap();
    let lock = stane::program::lock(&app).unwrap();
    let before = fs::read(&lock).unwrap();
    let error = stane::editor::buffer_diagnostics(&app, bad.as_bytes()).unwrap_err();
    assert_eq!(fs::read_to_string(&app).unwrap(), entry);
    assert_eq!(fs::read(&lock).unwrap(), before);
    fs::write(&app, bad).unwrap();
    let output = p.cli(&["diagnostics", app.to_str().unwrap()]);
    assert!(!output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), error);
    assert!(error.contains("\"code\":\"ST120\""));
}

#[test]
fn navigation_filters_private_and_unimported_names_even_while_typing() {
    let p = Project::new();
    let app = p.0.join("app.stane");
    let lib = p.0.join("rules.stane");
    let entry = "stane \"next\"\nimport rules::{count}\nfn main() -> Int { return count() }";
    let source = "stane \"next\"\nmodule rules\nfn hidden() -> Int { return 1 }\npub fn other() -> Int { return hidden() }\npub fn count() -> Int { return other() }";
    fs::write(&app, entry).unwrap();
    fs::write(&lib, source).unwrap();
    stane::program::lock(&app).unwrap();
    let partial = entry.replace("return count()", "return co");
    let names = |s: &str| stane::editor::symbols(&app, s.as_bytes()).into_iter()
        .map(|symbol| symbol.name).collect::<Vec<_>>();
    assert_eq!(names(&partial), ["count", "main"]);
    fs::write(&lib, format!("{source}\n// changed")).unwrap();
    assert_eq!(names(entry), ["main"]);
}

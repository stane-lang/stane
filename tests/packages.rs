//! Exercise the public CLI and Rust API without a registry or writer.
use stane::program::{load, lock, package};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "stane-package-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, file: &str, data: &str) -> PathBuf {
        let path = self.0.join(file);
        fs::write(&path, data).unwrap();
        path
    }

    fn cli(&self, args: &[&str], expected: i32) -> String {
        let run = Command::new(env!("CARGO_BIN_EXE_stane")).current_dir(&self.0)
            .args(args).output().unwrap();
        assert_eq!(run.status.code(), Some(expected), "{run:?}");
        String::from_utf8(if expected == 0 { run.stdout } else { run.stderr }).unwrap()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

const INVOICE: &str = include_str!("../examples/controls/invoice.stane");
const MANIFEST: &str = include_str!("../examples/controls/invoice.stane.package");

fn invoice(dir: &Sandbox) -> PathBuf {
    dir.write("finance.stane", include_str!("../examples/controls/finance.stane"));
    dir.write("invoice.stane.lock", include_str!("../examples/controls/invoice.stane.lock"));
    dir.write("invoice.stane.package", MANIFEST);
    dir.write("invoice.stane", INVOICE)
}

#[test]
fn clean_install_replays_without_the_original_sources_or_unrelated_files() {
    let dir = Sandbox::new();
    invoice(&dir);
    dir.write("unrelated.txt", "do not distribute");
    let inventory = dir.cli(&["package", "inspect", "invoice.stane"], 0);
    assert!(include_str!("../docs/guides/packages.md").contains(&inventory));
    assert!(inventory.contains("permission read FinanceRegister.recordedPence"));
    assert!(inventory.contains("permission write QueueReview on localQueue once expires 60s"));
    assert!(!inventory.contains("18451"));
    for action in ["pin", "verify"] {
        assert_eq!(dir.cli(&["package", action, "invoice.stane", "trusted.pin"], 0), inventory);
    }
    let install = ["package", "install", "invoice.stane", "trusted.pin", "delivery"];
    assert_eq!(dir.cli(&install, 0), inventory);
    #[cfg(unix)]
    for file in ["trusted.pin", "delivery", "delivery/invoice.stane"] {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.0.join(file)).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
    }
    assert_eq!(fs::read_dir(dir.0.join("delivery")).unwrap().count(), 4);
    dir.cli(&install, 2);
    dir.cli(&["package", "pin", "invoice.stane", "trusted.pin"], 2);
    fs::remove_file(dir.0.join("finance.stane")).unwrap();
    let target = "delivery/invoice.stane";
    assert_eq!(dir.cli(&["package", "verify", target, "trusted.pin"], 0), inventory);
    assert!(dir.cli(&["scenario", target], 0).contains("4 passed, 0 failed"));
    dir.write("delivery/finance.stane", "stane \"next\" module finance");
    dir.cli(&["check", target], 2);
}

#[test]
fn changes_to_permissions_are_flagged_even_when_the_module_lock_is_unchanged() {
    let dir = Sandbox::new();
    let entry = invoice(&dir);
    let pin = dir.0.join("invoice.pin");
    let dest = dir.0.join("fresh");
    package::pin(&entry, &pin).unwrap();
    for (change, detail) in [
        (INVOICE.replace("FinanceRegister", "OtherRegister"), "permission read OtherRegister"),
        (INVOICE.replace("localQueue", "remoteQueue"), "on remoteQueue"),
        (INVOICE.replace("QueueReview", "QueuePayment"), "permission write QueuePayment"),
        (INVOICE.replace("60s", "90s"), "expires 90s"),
    ] {
        fs::write(&entry, change).unwrap();
        let msg = package::install(&entry, &pin, &dest).unwrap_err();
        assert!(msg.contains("ST145") && msg.contains(detail), "{msg}");
        assert!(!dest.exists());
    }
    fs::write(&entry, format!("{INVOICE}\n// harmless change")).unwrap();
    assert!(package::install(&entry, &pin, &dest).unwrap_err().contains("ST144"));
    assert!(!dest.exists());
}

#[test]
fn a_screened_fact_still_names_its_source_without_disclosing_thresholds() {
    let dir = Sandbox::new();
    let guard = include_str!("../examples/guards/screen.stane").split("// These tests").next()
        .unwrap().replace("active: Bool, ", "").replace("active and ", "");
    let entry = dir.write("screen.stane", &guard);
    dir.write("screen.stane.package", "package screen 1.0.0\n");
    let pin = dir.0.join("screen.pin");
    let report = package::pin(&entry, &pin).unwrap();
    assert!(report.contains("permission read Monitor\n"));
    assert!(report.contains("permission screen Monitor.reading from Facts"));
    assert!(!report.contains("100000000"));
    fs::write(&entry, guard.replace("Monitor", "Other")).unwrap();
    let msg = package::verify(&entry, &pin).unwrap_err();
    assert!(msg.contains("permission screen Other.reading"));
}

#[test]
fn transitive_versions_and_contents_are_pinned_even_after_a_fresh_module_lock() {
    let dir = Sandbox::new();
    let entry = dir.write("library.stane", r#"stane "next" module library
        import rules::{allowed}
        pub fn check(n: Int) -> Bool { return allowed(n) }"#);
    dir.write("rules.stane", r#"stane "next" module rules
        import shared::limits::{limit}
        pub fn allowed(n: Int) -> Bool { return n <= limit() }"#);
    fs::create_dir(dir.0.join("shared")).unwrap();
    let leaf = r#"stane "next" module shared::limits pub fn limit() -> Int { return 5000 }"#;
    dir.write("shared/limits.stane", leaf);
    lock(&entry).unwrap();
    let manifest = "package library 1.0.0\ndependency rules 2.0.0\ndependency shared::limits 0.1.0\n";
    let meta = dir.write("library.stane.package", manifest);
    let pin = dir.0.join("trusted.pin");
    assert!(package::pin(&entry, &pin).unwrap().contains("permissions none"));
    let installed = dir.0.join("new");
    package::install(&entry, &pin, &installed).unwrap();
    package::verify(&installed.join("library.stane"), &pin).unwrap();
    let consumer = dir.write("new/main.stane", r#"stane "next"
        import library::{check}
        test "reviewed amount" { assert check(5000) and not check(5001) }"#);
    lock(&consumer).unwrap();
    assert!(load(&consumer).unwrap().run_tests()[0].failure.is_none());
    for field in ["1.0.0", "2.0.0", "0.1.0"] {
        fs::write(&meta, manifest.replace(field, "1.2.3")).unwrap();
        assert!(package::verify(&entry, &pin).unwrap_err().contains("ST144"));
    }
    fs::write(&meta, manifest).unwrap();
    dir.write("shared/limits.stane", &leaf.replace("5000", "5001"));
    assert!(package::verify(&entry, &pin).unwrap_err().contains("ST141"));
    lock(&entry).unwrap();
    let other = dir.0.join("other");
    assert!(package::install(&entry, &pin, &other).unwrap_err().contains("ST144"));
    assert!(!other.exists());
}

#[test]
fn malformed_versions_and_undeclared_or_extra_dependencies_are_rejected() {
    let dir = Sandbox::new();
    let entry = invoice(&dir);
    for bad in [
        MANIFEST.replace("1.0.0", "1.0"),
        MANIFEST.replace("1.2.0", "1.2.*"),
        MANIFEST.replace("1.2.0", "01.2.0"),
        MANIFEST.replace("invoice", "../invoice"),
        MANIFEST.replace("finance", "finance/../../other"),
        "package invoice 1.0.0\n".into(),
        format!("{MANIFEST}dependency finance 2.0.0\n"),
        format!("{MANIFEST}permission write Pay on localQueue\n"),
    ] {
        dir.write("invoice.stane.package", &bad);
        assert!(package::inspect(&entry).unwrap_err().contains("ST143"));
    }
    for path in ["../foo.bad", "con.stane", "com8.stane", "FILE.stane"] {
        assert!(package::inspect(Path::new(path)).unwrap_err().contains("ST143"));
    }
    let entry = dir.write("managed.stane", include_str!("fixtures/programs/build/module.stane"));
    dir.write("managed.stane.package", "package managed 1.0.0\n");
    assert!(package::inspect(&entry).unwrap_err().contains("ST143"));
}

#[cfg(unix)]
#[test]
fn symlinks_never_replace_trust_files_or_destinations() {
    use std::os::unix::fs::symlink;
    let dir = Sandbox::new();
    let entry = invoice(&dir);
    let pin = dir.0.join("trusted.pin");
    package::pin(&entry, &pin).unwrap();
    let alias = dir.0.join("alias.pin");
    symlink(&pin, &alias).unwrap();
    assert!(package::verify(&entry, &alias).is_err());
    assert!(package::pin(&entry, &alias).is_err());
    let new_dir = dir.0.join("link");
    symlink(&dir.0, &new_dir).unwrap();
    assert!(package::install(&entry, &pin, &new_dir).is_err());
    let path = dir.0.join("invoice.stane.package");
    fs::rename(&path, dir.0.join("real")).unwrap();
    symlink(dir.0.join("real"), path).unwrap();
    assert!(package::inspect(&entry).is_err());
}

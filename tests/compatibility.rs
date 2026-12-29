//! Replay public inputs with the candidate CLI. CI supplies a separate, immutable
//! checkout so editing an example and its expected outcome cannot move the baseline.
use stane::{check_source, program, Source};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn historical() -> PathBuf {
    std::env::var_os("STANE_COMPAT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}

fn run(root: &Path, args: &[&str], exit: i32) -> Output {
    let cli = std::env::var_os("STANE_COMPAT_CLI")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_stane")));
    assert!(
        cli.is_absolute(),
        "supply an absolute path to the verified CLI"
    );
    let out = Command::new(cli)
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(exit), "{args:?}: {out:?}");
    out
}

fn success(root: &Path, args: &[&str]) -> String {
    let out = run(root, args, 0);
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn prior_contracts_policies_and_managed_workflows_still_check_without_execution() {
    let root = historical();
    let files = [
        "tests/fixtures/review.stane",
        "tests/fixtures/publish.stane",
        "tests/fixtures/standalone.stane",
        "tests/fixtures/solution-inventory.stane",
        "tests/fixtures/manual-qa.stane",
        "tests/fixtures/compare-models.stane",
    ];
    for file in files {
        let bytes = std::fs::read(root.join(file)).unwrap();
        assert!(
            matches!(check_source(&bytes), Ok(Source::Contract)),
            "{file}"
        );
        run(&root, &["check", file], 0);
    }
    run(
        &root,
        &[
            "check",
            "tests/fixtures/policies/referrals.stane",
            "tests/fixtures/workflows/submit.stane",
            "tests/fixtures/programs/build/module.stane",
        ],
        0,
    );
}

#[test]
fn replay_the_m34_examples_and_application_scenarios() {
    // Discovery is deliberately non-recursive. Include nested entries explicitly.
    let report = success(
        &historical(),
        &[
            "test",
            "examples/borrowing",
            "examples/collections",
            "examples/controls",
            "examples/flow",
            "examples/generics",
            "examples/guards",
            "examples/modules",
            "examples/modules/cases",
            "examples/syntax",
            "examples/tasks",
            "examples/types/agent-review",
            "examples/types/book-queue",
            "examples/types/retry-count",
            "examples/units",
            "tests/fixtures/applications/invoices/main.stane",
            "tests/fixtures/applications/repairs/main.stane",
            "tests/fixtures/applications/releases/main.stane",
            "tests/fixtures/source.stane",
        ],
    );
    // Detect silent skips even if the remaining tests pass. Only the pinned
    // checkout has a fixed inventory. Local examples may grow independently.
    if std::env::var_os("STANE_COMPAT_ROOT").is_some() {
        assert_eq!(
            report.lines().filter(|s| s.starts_with("ok ")).count(),
            83,
            "{report}"
        );
    }
}

#[test]
fn canonical_values_and_recorded_replies_keep_their_meaning() {
    let root = historical();
    for (file, entry, input, expected) in [
        (
            "collections/grid",
            "summarise",
            "input",
            "new Summary { count: 3, first: Ok(7) }",
        ),
        ("syntax/batch", "check", "batch", "Err(Problem.TooMany(3))"),
        (
            "controls/invoice",
            "ReviewInvoice",
            "invoice",
            "Decision.Reject(Reason.InvalidAmount)",
        ),
        (
            "types/agent-review/main",
            "main",
            "input",
            "Decision.Hold(Reason.MissingReview)",
        ),
        ("types/book-queue/main", "main", "input", r#"Some("B-16")"#),
        ("types/retry-count/main", "main", "input", "Ok(3)"),
        ("modules/publish", "main", "publish", "Decision.Reject"),
        ("modules/schedule", "main", "schedule", "Decision.Accept"),
        (
            "modules/cases/main",
            "main",
            "input",
            r#"Decision.Accept(new CloseCase { caseId: "CASE-0042", expectedVersion: 7 })"#,
        ),
        ("units/pricing", "to_pence", "amount", "Pence(1200)"),
        ("generics/selection", "route", "inspection", "Route.Queue"),
    ] {
        let folder = file.rsplit_once('/').unwrap().0;
        let module = format!("examples/{file}.stane");
        let data = format!("examples/{folder}/{input}.txt");
        let result = success(&root, &["eval", &module, entry, &data]);
        assert_eq!(result.lines().collect::<Vec<_>>(), [expected], "{file}");
    }
    for (name, expected) in [
        ("children", "Decision.Review"),
        ("estimate", "Err(Problem.Unknown)"),
        ("triage", "Decision.Bugs"),
    ] {
        let file = format!("examples/tasks/{name}.stane");
        let reply = success(&root, &["task", &file]);
        assert_eq!(reply.lines().collect::<Vec<_>>(), [expected], "{name}");
    }
}

#[test]
fn a_changed_ledger_rule_cannot_refresh_a_reviewed_lock_during_upgrade() {
    let old = historical().join("examples/controls");
    let dir = std::env::temp_dir().join(format!("stane-upgrade-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let lock = "invoice.stane.lock";
    let original = std::fs::read(old.join(lock)).unwrap();
    for file in ["finance.stane", "invoice.stane", "invoice.txt", lock] {
        std::fs::copy(old.join(file), dir.join(file)).unwrap();
    }
    let eval = ["eval", "invoice.stane", "ReviewInvoice", "invoice.txt"];
    assert_eq!(
        success(&dir, &eval).trim_end(),
        "Decision.Reject(Reason.InvalidAmount)"
    );
    let file = dir.join("finance.stane");
    let revised = std::fs::read_to_string(&file)
        .unwrap()
        .replace("maximum 500000", "maximum 600000");
    std::fs::write(file, revised).unwrap();
    let error = run(&dir, &eval, 2);
    assert!(error.stdout.is_empty());
    assert!(String::from_utf8(error.stderr).unwrap().contains("ST141"));
    assert_eq!(std::fs::read(dir.join(lock)).unwrap(), original);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn diagnostics_keep_codes_coordinates_and_exit_status_without_freezing_prose() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (name, code, line, column) in [
        ("edition", "ST102", 1, 7),
        ("reserved", "ST110", 2, 4),
        ("type", "ST120", 2, 38), // A non-BMP scalar precedes return.
    ] {
        let file = format!("tests/fixtures/compatibility/{name}.stane");
        let source = std::fs::read(root.join(&file)).unwrap();
        let err = check_source(&source).unwrap_err();
        assert_eq!(err.code, code);
        assert_eq!(err.line_column(&source), (line, column));
        assert!(err.start < err.end && err.end <= source.len());
        let check = run(root, &["check", &file], 2);
        assert!(String::from_utf8(check.stderr).unwrap().contains(code));
        let issue = run(root, &["diagnostics", &file], 2);
        let json = String::from_utf8(issue.stdout).unwrap();
        assert_eq!(json.lines().count(), 1);
        for field in [
            format!(r#""path":"{file}""#),
            format!(r#""code":"{code}""#),
            format!(r#""line":{line},"#),
            format!(r#""column":{column},"#),
            r#""message":""#.to_owned(),
        ] {
            assert!(json.contains(&field), "missing {field} in {json}");
        }
    }
    let failing = "tests/fixtures/compatibility/failing.stane";
    run(root, &["check", failing], 0);
    let result = run(root, &["test", failing], 1);
    assert!(String::from_utf8(result.stderr).unwrap().contains("ST201"));
}

#[test]
fn renaming_a_helper_preserves_the_booking_boundary() {
    const OLD: &[u8] = include_bytes!("fixtures/compatibility/booking.stane");
    const NEW: &[u8] = include_bytes!("../examples/migration/booking.stane");
    let migrated = program::compile(NEW).unwrap();
    let original = program::compile(OLD);
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let old_entry = ["check", "tests/fixtures/compatibility/booking.stane"];
    // This suite also runs on branches without the proposed date built-in.
    // The only permitted collision is the reserved name at the declaration.
    let probe = br#"stane "next"
fn calendar(day: Text) -> Bool { return is_valid_date(day) }"#;
    match program::compile(probe) {
        Ok(calendar) => {
            let error = run(root, &old_entry, 2);
            assert!(String::from_utf8(error.stderr).unwrap().contains("ST110"));
            let collision = original.as_ref().unwrap_err();
            assert_eq!(collision.code, "ST110");
            assert_eq!(collision.line_column(OLD), (8, 4));
            assert_eq!(
                calendar
                    .evaluate("calendar", Some(br#""2027-01-05""#))
                    .unwrap(),
                "true"
            );
        }
        Err(missing) => {
            run(root, &old_entry, 0);
            assert_eq!(missing.code, "ST110");
            assert!(
                original.is_ok(),
                "the old helper must work before the name is reserved"
            );
        }
    }
    for (day, approved, expected) in [
        ("2027-01-04", true, "Decision.Apply(Operation.BookVisit)"),
        ("2027-01-04", false, "Decision.Hold(Reason.NeedsApproval)"),
        ("2027-01-05", true, "Decision.Reject(Reason.Unavailable)"),
    ] {
        let proposal = format!(
            r#"new Proposal {{ args: new Args {{ requestedDay: "{day}" }}, facts: new Facts {{ availableDay: "2027-01-04" }}, approved: {approved} }}"#
        );
        for program in original.iter().chain([&migrated]) {
            assert_eq!(
                program
                    .evaluate("BookRepair", Some(proposal.as_bytes()))
                    .unwrap(),
                expected
            );
            let guard = program.guard().unwrap();
            assert_eq!(guard.seconds, 60);
            assert_eq!(
                (&*guard.register, &*guard.operation, &*guard.destination),
                ("BookingRegister", "BookVisit", "bookingQueue")
            );
        }
    }
    run(root, &["scenario", "examples/migration/booking.stane"], 0);
}

//! The same entry, task and reviewed guard used in the beginner guides.
use stane::application::{self, Outcome};
use stane::program::{Data, Schema};
use stane::tasks::{Adapter, Request};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/applications").join(name)
}

struct Project(PathBuf);
impl Project {
    fn new(name: &str) -> Self {
        Self::copy_from(example(name))
    }

    fn copy_from(source: PathBuf) -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("stane-app-{}-{}", std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&dir).unwrap();
        for file in fs::read_dir(source).unwrap() {
            let file = file.unwrap();
            fs::copy(file.path(), dir.join(file.file_name())).unwrap();
        }
        Self(dir)
    }

    fn edit(&self, name: &str, old: &str, new: &str) {
        let path = self.0.join(name);
        let original = fs::read_to_string(&path).unwrap();
        assert!(original.contains(old));
        fs::write(path, original.replace(old, new)).unwrap();
    }

    fn load(&self) -> Result<application::Application, String> {
        application::load(&self.0.join("main.stane"))
    }
}
impl Drop for Project {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}

fn facts(recorded: i64) -> Data {
    Data::Record([
        ("recordedPence".into(), Data::Int(recorded)),
        ("duplicate".into(), Data::Bool(false)),
    ].into())
}

struct Agents {
    calls: Vec<String>,
    first: &'static str,
    second: &'static str,
}

impl Adapter for Agents {
    fn supports(&self, name: &str, _: &Schema, _: &Schema) -> bool {
        matches!(name, "Reader" | "Checker")
    }

    fn ask(&mut self, request: Request<'_>, reply: &mut dyn Write) -> io::Result<()> {
        self.calls.push(request.agent.to_owned());
        reply.write_all(if request.agent == "Reader" { self.first } else { self.second }.as_bytes())
    }
}

const VALID: &str = "new Extract { pence: 18450, legible: true }";

#[test]
fn imports_names_types_and_exact_authority_survive_the_full_route() {
    let app = application::load(&example("invoices/main.stane")).unwrap();
    assert_eq!(app.name(), "ProcessInvoice");
    let mut agents = Agents { calls: vec![], first: VALID, second: "Ok(18450)" };
    let proposal = app.propose(br#""INV-42""#, &mut agents, || true).unwrap();
    assert_eq!(agents.calls, ["Reader", "Checker"]);
    let Outcome::Apply(permit) = proposal.evaluate(facts(18450), true).unwrap() else { panic!() };
    let mut writes = 0;
    permit.perform(|guard, args| {
        assert_eq!(guard.operation, "QueueReview");
        assert_eq!(guard.destination, "reviewQueue");
        assert_eq!(args, Data::Record([("proposedPence".to_owned(), Data::Int(18450))].into()));
        writes += 1;
    });
    assert_eq!(writes, 1);
    assert!(matches!(app.propose_mock().unwrap().evaluate(facts(18449), true).unwrap(),
        Outcome::Reject(reason) if reason == "InvalidAmount"));
    assert!(matches!(app.propose_mock().unwrap().evaluate(facts(18450), false).unwrap(),
        Outcome::Hold(reason) if reason == "NeedsApproval"));
    assert!(app.propose_mock().unwrap().evaluate(Data::Bool(true), true).is_err());
}

#[test]
fn an_err_stops_before_evidence_and_a_malformed_reply_never_advances() {
    let app = application::load(&example("invoices/main.stane")).unwrap();
    for (first, second, count, expected) in [
        ("new Extract { pence: 0, legible: false }", "", 1, "Unreadable"),
        (VALID, "Err(Stop.Disputed)", 2, "Disputed"),
    ] {
        let mut agents = Agents { calls: vec![], first, second };
        let p = app.propose(br#""invoice""#, &mut agents, || true).unwrap();
        assert_eq!(agents.calls.len(), count);
        assert!(p.args().is_none());
        assert!(matches!(p.evaluate(Data::Bool(true), true).unwrap(),
            Outcome::Stopped(why) if why == expected));
    }
    let mut agents = Agents { calls: vec![], first: "perform QueueReview(permit)", second: "" };
    let err = app.propose(br#""invoice""#, &mut agents, || true).err().unwrap();
    assert!(err.contains("ST320") && !err.contains("QueueReview"));
    assert_eq!(agents.calls, ["Reader"]);
    agents.calls.clear();
    assert!(app.propose(br#""invoice""#, &mut agents, || false).is_err());
    assert!(agents.calls.is_empty());
}

#[test]
fn task_locks_fail_closed_and_invalid_tail_cannot_refresh_them() {
    let scratch = Project::new("invoices");
    let entry = scratch.0.join("read.stane");
    let old = fs::read(scratch.0.join("read.stane.lock")).unwrap();
    scratch.edit("amounts.stane", "above 0", "above 100");
    assert!(scratch.load().unwrap_err().contains("ST141"));
    scratch.edit("read.stane", "return accept(pence)", "return accept(unknown)");
    assert!(stane::tasks::lock(&entry).is_err());
    assert_eq!(fs::read(scratch.0.join("read.stane.lock")).unwrap(), old);
    scratch.edit("read.stane", "accept(unknown)", "accept(pence)");
    stane::tasks::lock(&entry).unwrap();
    assert!(scratch.load().is_ok());
}

#[test]
fn review_is_a_link_time_contract_and_cannot_be_bypassed_by_a_fixture() {
    for (file, from, to, code) in [
        ("main.stane", "QueueReview", "OtherOperation", "ST406"),
        ("main.stane", "ReviewInvoice", "WrongGuard", "ST406"),
        ("main.stane", "ReadInvoice", "WrongTask", "ST406"),
        ("read.stane", "proposedPence", "unrelated", "ST120"),
        ("main.stane", "expect Reject(Duplicate)", "expect Reject(Invented)", "ST120"),
        ("main.stane", "return perform QueueReview(proposal) using permit",
            "let a = perform QueueReview(proposal) using permit return perform QueueReview(proposal) using permit", "ST401"),
        ("main.stane", "QueueReview(proposal)", "QueueReview(other)", "ST402"),
        ("main.stane", "using permit", "using fake", "ST403"),
        ("main.stane", "Hold(reason) => { return Hold(reason) }", "", "ST404"),
    ] {
        let scratch = Project::new("invoices");
        scratch.edit(file, from, to);
        let error = scratch.load().unwrap_err();
        assert!(error.contains(code), "{file} {from}: {error}");
    }
}

#[test]
fn cancellation_is_observed_and_the_cli_exits_nonzero_for_wrong_outcomes() {
    let project = Project::new("repairs");
    project.edit("review.stane", "Checker => new Args { requested: true }",
                 "Checker => new Args { requested: false }");
    let entry = project.0.join("main.stane");
    let observations = project.load().unwrap().scenarios();
    assert_eq!(observations[0].actual.as_deref().unwrap(), "Cancelled");
    let run = || Command::new(env!("CARGO_BIN_EXE_stane")).arg("scenario").arg(&entry).output().unwrap();
    let failed = run();
    assert_eq!(failed.status.code(), Some(1));
    let report = String::from_utf8(failed.stdout).unwrap();
    assert!(report.contains("observed Cancelled"));
    assert!(!report.contains("cupboard") && !report.contains("requested:"));
    project.edit("main.stane", "expect Apply(QueueInspection)", "expect Cancelled");
    assert!(run().status.success());
    project.edit("main.stane", "proposal.requested", "proposal.missing");
    assert!(project.load().unwrap_err().contains("ST120"));
}

#[test]
fn mock_stopped_result_is_typed_and_never_falls_through_to_the_guard() {
    let directory = Project::new("invoices");
    directory.edit("read.stane", "Checker => Ok(18450)", "Checker => Err(Stop.Disputed)");
    directory.edit("main.stane", "expect Apply(QueueReview)", "expect Stopped(Disputed)");
    let suite = directory.load().unwrap().scenarios();
    assert_eq!(suite[0].expected, "Stopped(Disputed)");
    assert!(suite.iter().all(|row| row.actual.as_deref().unwrap() == "Stopped(Disputed)"));
}

#[test]
fn a_green_child_cannot_override_the_pipeline_or_change_the_reviewed_percent() {
    let project = Project::new("releases");
    let stopped = project.load().unwrap().scenarios();
    assert_eq!(stopped[0].actual.as_deref().unwrap(), "Stopped(MissingTests)");
    project.edit("review.stane", "Reviewer => Checks.Failed",
        r#"Reviewer => Checks.Green(new Change { build: "b42", percent: 5 })"#);
    let app = project.load().unwrap();
    let pipeline = |agreed, tests| Data::Record([
        ("agreed".into(), Data::Int(agreed)),
        ("reviewed".into(), Data::Text("b42".into())),
        ("testsPassed".into(), Data::Bool(tests)),
    ].into());
    let run = |agreed, tests| app.propose_mock().unwrap().evaluate(pipeline(agreed, tests), true).unwrap();
    assert!(matches!(run(5, false), Outcome::Reject(ref why) if why == "FailedTests"));
    assert!(matches!(run(3, true), Outcome::Reject(ref why) if why == "OutsideLimit"));
    assert!(matches!(run(5, true), Outcome::Apply(_)));
}

mod composition {
    use super::*;
    use application::Route;

    const APPROVED: Route<'static> = Route {
        source: "AssessRepair",
        function: "prepare",
        receiver: "CheckInspection",
        operation: "QueueInspection",
        destination: "inspectionQueue",
    };
    const NOTE: &[u8] = br#""A loose hinge""#;

    fn project() -> Project {
        Project::copy_from(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/composition"))
    }

    fn agents() -> Agents {
        Agents {
            calls: vec![],
            first: r#"new Finding { fault: "hinge" }"#,
            second: r#"new Draft { requested: true, note: "Fictional access note" }"#,
        }
    }

    fn register(queued: bool) -> Data {
        Data::Record([
            ("open".into(), Data::Bool(true)),
            ("alreadyQueued".into(), Data::Bool(queued)),
        ].into())
    }

    #[test]
    fn only_the_projected_flag_reaches_the_queue_and_a_repeat_writes_nothing() {
        let app = project().load().unwrap();
        assert_eq!(app.handoff().unwrap().function, "prepare");
        let mut agents = agents();
        let mut queue = Vec::new();
        for (approved, expected) in [(false, "NeedsApproval"), (true, "Apply"), (true, "DuplicateVisit")] {
            let proposal = app.propose_on(APPROVED, NOTE, &mut agents, || true).unwrap();
            let public = Data::Record([("requested".into(), Data::Bool(true))].into());
            assert_eq!(proposal.args(), Some(&public));
            match proposal.evaluate(register(!queue.is_empty()), approved).unwrap() {
                Outcome::Apply(permit) => {
                    assert_eq!(expected, "Apply");
                    permit.perform(|guard, args| {
                        assert_eq!(guard.operation, APPROVED.operation);
                        assert_eq!(guard.destination, APPROVED.destination);
                        assert_eq!(args, public);
                        queue.push(args);
                    });
                }
                Outcome::Hold(why) if !approved => assert_eq!(why, expected),
                Outcome::Reject(why) if approved => assert_eq!(why, expected),
                _ => panic!("unexpected inspection decision"),
            }
        }
        assert_eq!(queue.len(), 1);
        assert_eq!(agents.calls, ["Reader", "Checker"].repeat(3));
    }

    #[test]
    fn all_five_route_names_are_checked_before_the_first_agent_call() {
        let mut agents = agents();
        let app = project().load().unwrap();
        assert!(app.propose(NOTE, &mut agents, || true).err().unwrap().contains("ST342"));
        for route in [
            Route { source: "Other", ..APPROVED },
            Route { function: "other", ..APPROVED },
            Route { receiver: "Other", ..APPROVED },
            Route { operation: "Other", ..APPROVED },
            Route { destination: "other", ..APPROVED },
        ] {
            let error = app.propose_on(route, NOTE, &mut agents, || true).err().unwrap();
            assert!(error.contains("ST342"));
        }
        // Even a valid alternative application cannot replace the approved route.
        let direct = Project::new("repairs").load().unwrap();
        assert!(direct.propose_on(APPROVED, NOTE, &mut agents, || true).err().unwrap().contains("ST342"));
        assert!(agents.calls.is_empty());
    }

    #[test]
    fn coordinated_edits_cannot_approve_a_new_receiver_or_writer() {
        for (from, to, files) in [
            ("inspectionQueue", "otherQueue", &["main.stane", "guard.stane"][..]),
            ("CheckInspection", "OtherGuard", &["main.stane", "guard.stane", "prepare.stane"][..]),
        ] {
            let scratch = project();
            for file in files { scratch.edit(file, from, to); }
            let app = scratch.load().unwrap();
            let mut agents = agents();
            let error = app.propose_on(APPROVED, NOTE, &mut agents, || true).err().unwrap();
            assert!(error.contains("ST342"));
            assert!(agents.calls.is_empty());
        }
    }

    #[test]
    fn composition_checks_private_data_types_receivers_and_linear_use() {
        for (file, from, to, code) in [
            ("prepare.stane", "to CheckInspection", "to Other", "ST342"),
            ("main.stane", "on inspectionQueue", "on otherQueue", "ST342"),
            ("prepare.stane", "note: Text", "note: Bool", "ST120"),
            ("prepare.stane", "draft.requested", "nonempty(draft.note)", "ST341"),
            ("prepare.stane", "type Args { requested:", "type Args { sensitive requested:", "ST341"),
            ("main.stane", "QueueInspection(proposal)", "QueueInspection(draft)", "ST402"),
            ("main.stane", "return perform QueueInspection(proposal) using permit",
                "let r = perform QueueInspection(proposal) using permit return perform QueueInspection(proposal) using permit", "ST401"),
        ] {
            let scratch = project();
            scratch.edit(file, from, to);
            let error = scratch.load().unwrap_err();
            assert!(error.contains(code), "{file} {from}: {error}");
        }
    }

    #[test]
    fn check_and_scenarios_show_the_route_and_outcomes_without_the_mock_note() {
        let scratch = project();
        for (cmd, want) in [
            ("check", "AssessRepair -> prepare -> CheckInspection -> QueueInspection on inspectionQueue"),
            ("scenario", "4 passed, 0 failed"),
        ] {
            let result = Command::new(env!("CARGO_BIN_EXE_stane"))
                .arg(cmd).arg(scratch.0.join("main.stane")).output().unwrap();
            assert!(result.status.success());
            let report = String::from_utf8(result.stdout).unwrap();
            assert!(report.contains(want), "{report}");
            assert!(!report.contains("Fictional access note"));
            assert!(result.stderr.is_empty());
        }
    }

    #[test]
    fn route_names_alone_cannot_detect_a_changed_privacy_label() {
        let scratch = project();
        let reviewed = fs::read(scratch.0.join("prepare.stane")).unwrap();
        let original = scratch.load().unwrap();
        scratch.edit("prepare.stane", "sensitive note", "note");
        let revised = scratch.load().unwrap();
        assert_eq!(original.handoff_archive(), Some(reviewed.as_slice()));
        assert_ne!(original.handoff_archive(), revised.handoff_archive());
        let mut agents = agents();
        let current = || revised.handoff_archive() == Some(reviewed.as_slice());
        assert!(revised.propose_on(APPROVED, NOTE, &mut agents, current).is_err());
        assert!(agents.calls.is_empty());
    }

    #[test]
    fn revoked_or_malformed_draft_never_becomes_a_proposal() {
        let app = project().load().unwrap();
        let mut agents = agents();
        assert!(app.propose_on(APPROVED, NOTE, &mut agents, || false).is_err());
        assert!(agents.calls.is_empty());
        agents.second = r#"new Draft { requested: true, note: "Fictional access note", approved: true }"#;
        let error = app.propose_on(APPROVED, NOTE, &mut agents, || true).err().unwrap();
        assert!(error.contains("ST320") && !error.contains("Fictional access note"));
    }

    #[test]
    fn only_a_successful_result_reaches_the_handoff() {
        let scratch = project();
        scratch.edit("review.stane", "fn finish(draft: Draft) -> Draft { return draft }",
            "enum Stop { Unclear }\nfn finish(draft: Draft) -> Result<Draft, Stop> { return Ok(draft) }");
        scratch.edit("review.stane", "AssessRepair(note: Text) -> Draft",
            "AssessRepair(note: Text) -> Result<Draft, Stop>");
        let app = scratch.load().unwrap();
        assert!(matches!(app.propose_mock().unwrap().evaluate(register(false), true).unwrap(),
            Outcome::Apply(_)));
        scratch.edit("review.stane", "return Ok(draft)", "return Err(Stop.Unclear)");
        let stopped = scratch.load().unwrap();
        let proposal = stopped.propose_mock().unwrap();
        assert!(proposal.args().is_none());
        assert!(matches!(proposal.evaluate(Data::Bool(false), true).unwrap(),
            Outcome::Stopped(why) if why == "Unclear"));
    }
}

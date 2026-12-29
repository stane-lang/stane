//! A downstream host for the direct repair application first shipped in 7e21624.
//! Keep this client on the public preview API when adding new routing features.
use stane::application::{self, Application, Outcome, Permit};
use stane::program::{Data, Guard, Schema};
use stane::tasks::{Adapter, Request};
use std::io::{self, Write};
use std::path::PathBuf;

const NOTE: &str = r#""Loose kitchen door""#;
const DRAFT: &str = r#"new Draft { room: "kitchen", fault: "hinge" }"#;

fn repairs() -> Application {
    let root = std::env::var_os("STANE_COMPAT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    application::load(&root.join("tests/fixtures/applications/repairs/main.stane")).unwrap()
}

fn draft() -> Schema {
    Schema::Record {
        name: "Draft".into(),
        fields: [
            ("room".into(), Schema::Text),
            ("fault".into(), Schema::Text),
        ]
        .into(),
    }
}

fn args() -> Schema {
    Schema::Record {
        name: "Args".into(),
        fields: [("requested".into(), Schema::Bool)].into(),
    }
}

#[derive(Default)]
struct Team {
    calls: Vec<String>,
    missing_checker: bool,
    forge_approval: bool,
}

impl Adapter for Team {
    fn supports(&self, agent: &str, input: &Schema, output: &Schema) -> bool {
        match agent {
            "Reader" => input == &Schema::Text && output == &draft(),
            "Checker" => !self.missing_checker && input == &draft() && output == &args(),
            _ => false,
        }
    }

    fn ask(&mut self, request: Request<'_>, reply: &mut dyn Write) -> io::Result<()> {
        self.calls.push(request.agent.into());
        match request.agent {
            "Reader" => {
                assert_eq!(request.input, NOTE);
                assert_eq!(request.expected, &draft());
                assert_eq!(request.max_reply_bytes, 512);
                reply.write_all(DRAFT.as_bytes())
            }
            "Checker" => {
                assert_eq!(
                    request.input,
                    r#"new Draft { fault: "hinge", room: "kitchen" }"#
                );
                assert_eq!(request.expected, &args());
                assert_eq!(request.max_reply_bytes, 512 - DRAFT.len());
                if self.forge_approval {
                    return reply.write_all(b"new Args { requested: true, approved: true }");
                }
                reply.write_all(b"new Args { requested: true }")
            }
            _ => panic!("unbound agent"),
        }
    }
}

// Pin the by-value receiver and the host-selected receipt type.
fn dispatch<'a, F: FnOnce(&Guard, Data) -> usize>(permit: Permit<'a>, write: F) -> usize {
    let perform: fn(Permit<'a>, F) -> usize = Permit::perform;
    perform(permit, write)
}

#[test]
fn existing_host_still_controls_evidence_approval_and_the_write() {
    let app = repairs();
    let expected = Data::Record([("requested".into(), Data::Bool(true))].into());
    let mut queue = Vec::new();
    for (approved, decision) in [
        (false, "NeedsApproval"),
        (true, "Apply"),
        (true, "DuplicateVisit"),
    ] {
        let mut team = Team::default();
        let adapter: &mut dyn Adapter = &mut team;
        let proposal = app.propose(NOTE.as_bytes(), adapter, || true).unwrap();
        assert_eq!(team.calls, ["Reader", "Checker"]);
        assert_eq!(proposal.args(), Some(&expected));
        let facts = Data::Record(
            [
                ("open".into(), Data::Bool(true)),
                ("alreadyQueued".into(), Data::Bool(!queue.is_empty())),
            ]
            .into(),
        );
        match proposal.evaluate(facts, approved).unwrap() {
            Outcome::Hold(why) if !approved => assert_eq!(why, decision),
            Outcome::Reject(why) if approved => assert_eq!(why, decision),
            Outcome::Apply(permit) => {
                assert_eq!(decision, "Apply");
                let receipt = dispatch(permit, |guard, args| {
                    assert_eq!(guard.operation, "QueueInspection");
                    assert_eq!(guard.destination, "inspectionQueue");
                    queue.push(args);
                    queue.len()
                });
                assert_eq!(receipt, 1);
            }
            _ => panic!("unexpected repair outcome"),
        }
    }
    assert_eq!(queue, [expected]);
}

#[test]
fn missing_binding_or_agent_supplied_approval_cannot_produce_a_proposal() {
    let app = repairs();
    let mut team = Team {
        missing_checker: true,
        ..Team::default()
    };
    let error = app
        .propose(NOTE.as_bytes(), &mut team, || true)
        .err()
        .unwrap();
    assert!(error.starts_with("ST330"));
    assert!(team.calls.is_empty());

    team.missing_checker = false;
    team.forge_approval = true;
    let error = app
        .propose(NOTE.as_bytes(), &mut team, || true)
        .err()
        .unwrap();
    assert!(error.starts_with("ST320"));
    assert_eq!(team.calls, ["Reader", "Checker"]);
}

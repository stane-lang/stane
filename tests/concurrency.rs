//! Drive the real task, application and consuming permit with gated readers.
//! Each worker has a deadline so a serial implementation fails without hanging.
use stane::application::{self, Outcome};
use stane::program::{Data, Schema};
use stane::tasks::{compile, Adapter, Reader, Request};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

const TASK: &str = include_str!("../examples/concurrency/checks.stane");
const NOTE: &[u8] = br#""Invoice 14 for repairs""#;
const TIMEOUT: Duration = Duration::from_secs(5);

#[test]
fn recorded_invoice_scenarios_keep_both_readers_behind_the_guard() {
    let app = application::load(Path::new("examples/concurrency/main.stane")).unwrap();
    let results = app.scenarios();
    assert_eq!(results.len(), 4);
    for case in results {
        assert_eq!(case.actual.as_ref(), Ok(&case.expected), "{}", case.name);
    }
}

struct Gated {
    started: Sender<(usize, Sender<()>)>,
    finished: Sender<usize>,
}

impl Adapter for Gated {
    fn supports(&self, _: &str, input: &Schema, reply: &Schema) -> bool {
        *input == Schema::Text && *reply == Schema::Bool
    }
    fn ask(&mut self, _: Request<'_>, _: &mut dyn Write) -> io::Result<()> {
        panic!("a parallel step cannot silently dispatch serially")
    }
    fn reader(&self) -> Option<&dyn Reader> { Some(self) }
}

impl Reader for Gated {
    fn read(&self, i: usize, request: Request<'_>, reply: &mut dyn Write) -> io::Result<()> {
        assert_eq!(request.agent, ["Completeness", "Duplication"][i]);
        assert_eq!(request.input.as_bytes(), NOTE);
        assert_eq!(request.max_reply_bytes, 5);
        let (release, wait) = channel();
        self.started.send((i, release)).unwrap();
        wait.recv_timeout(TIMEOUT).unwrap();
        reply.write_all(if i == 0 { b"true" } else { b"false" })?;
        self.finished.send(i).unwrap();
        Ok(())
    }
}

#[test]
fn both_orders_join_before_a_single_write_and_withdrawal_stops_it() {
    let app = application::load(Path::new("examples/concurrency/main.stane")).unwrap();
    for (first, withdraw) in [(0, false), (1, false), (0, true), (1, true)] {
        let writes = AtomicUsize::new(0);
        let approved = AtomicBool::new(true);
        let (started, loans) = channel();
        let (finished, returned) = channel();
        let mut adapter = Gated { started, finished };
        std::thread::scope(|scope| {
            let run = scope.spawn(|| -> Result<(), String> {
                let proposal = app.propose(NOTE, &mut adapter, || approved.load(SeqCst))?;
                let facts = Data::Record([
                    ("open".into(), Data::Bool(true)),
                    ("queued".into(), Data::Bool(false)),
                ].into());
                let Outcome::Apply(permit) = proposal.evaluate(facts, true)? else { panic!() };
                permit.perform(|guard, _| {
                    assert_eq!(guard.operation, "QueueReview");
                    writes.fetch_add(1, SeqCst);
                });
                Ok(())
            });
            // Wait until *both* requests are in flight before releasing one.
            let mut gates = [loans.recv_timeout(TIMEOUT).unwrap(), loans.recv_timeout(TIMEOUT).unwrap()];
            gates.sort_by_key(|gate| gate.0);
            assert_eq!(writes.load(SeqCst), 0);
            gates[first].1.send(()).unwrap();
            assert_eq!(returned.recv_timeout(TIMEOUT).unwrap(), first);
            assert_eq!(writes.load(SeqCst), 0);
            if withdraw { approved.store(false, SeqCst); }
            gates[1 - first].1.send(()).unwrap();
            assert_eq!(returned.recv_timeout(TIMEOUT).unwrap(), 1 - first);
            let result = run.join().unwrap();
            if withdraw {
                assert!(result.unwrap_err().starts_with("ST330"));
            } else {
                result.unwrap();
            }
            assert_eq!(writes.load(SeqCst), usize::from(!withdraw));
        });
    }
}

#[test]
fn cancelling_the_only_owner_closes_all_views_and_discards_late_replies() {
    let task = compile(TASK.as_bytes()).unwrap();
    let mut owner = task.input_owner();
    owner.set(NOTE).unwrap();
    let view = owner.borrow().unwrap();
    let (started, loans) = channel();
    let (finished, _returned) = channel();
    let mut host = Gated { started, finished };
    std::thread::scope(|scope| {
        let run = scope.spawn(|| owner.run(&mut host));
        let (_, a) = loans.recv_timeout(TIMEOUT).unwrap();
        let (_, b) = loans.recv_timeout(TIMEOUT).unwrap();
        assert!(owner.unresolved());
        owner.cancel();
        assert!(view.read().is_err() && owner.borrow().is_none());
        a.send(()).unwrap();
        b.send(()).unwrap();
        assert!(run.join().unwrap().unwrap_err().starts_with("ST331"));
    });
    assert!(owner.unresolved());
    assert!(owner.set(NOTE).is_err());
    assert!(owner.run(&mut host).is_err());
}

#[derive(Default)]
struct Probe {
    calls: AtomicUsize,
    bad: Option<&'static str>,
    serial_only: bool,
    missing: Option<&'static str>,
}

impl Adapter for Probe {
    fn supports(&self, name: &str, _: &Schema, _: &Schema) -> bool {
        self.missing != Some(name)
    }
    fn ask(&mut self, _: Request<'_>, reply: &mut dyn Write) -> io::Result<()> {
        self.calls.fetch_add(1, SeqCst);
        reply.write_all(b"true")
    }
    fn reader(&self) -> Option<&dyn Reader> {
        if self.serial_only { None } else { Some(self) }
    }
}

impl Reader for Probe {
    fn read(&self, i: usize, request: Request<'_>, reply: &mut dyn Write) -> io::Result<()> {
        self.calls.fetch_add(1, SeqCst);
        if i == 0 && self.bad == Some("transport") {
            return Err(io::Error::other("private payload"));
        }
        let response = if i == 0 { self.bad.unwrap_or("true") } else { "false" };
        assert!(request.max_reply_bytes <= 6);
        // An adapter cannot bypass the output budget by ignoring a failed write.
        let _ = reply.write_all(response.as_bytes());
        Ok(())
    }
}

#[test]
fn limits_and_adapter_opt_in_are_checked_before_disclosure() {
    let exact = format!("input {}", NOTE.len() * 2);
    let tight = format!("input {}", NOTE.len() * 2 - 1);
    for (source, code, calls) in [
        (TASK.replace("input 128", &exact), "ok", 2),
        (TASK.replace("input 128", &tight), "ST310", 0),
        (TASK.replace("output 10", "output 1"), "ST310", 0),
        (TASK.replace("output 10", "output 9"), "ST310", 2),
    ] {
        let task = compile(source.as_bytes()).unwrap();
        let mut host = Probe::default();
        let run = task.run(NOTE, &mut host);
        if code == "ok" { assert_eq!(run.unwrap(), task.run_mock().unwrap()); }
        else { assert!(run.unwrap_err().starts_with(code)); }
        assert_eq!(host.calls.load(SeqCst), calls);
    }
    let task = compile(TASK.as_bytes()).unwrap();
    for mut host in [
        Probe { serial_only: true, ..Probe::default() },
        Probe { missing: Some("Duplication"), ..Probe::default() },
    ] {
        assert!(task.run(NOTE, &mut host).unwrap_err().starts_with("ST330"));
        assert_eq!(host.calls.load(SeqCst), 0);
    }
}

#[test]
fn failed_pairs_stop_before_follow_up_and_cannot_restart_the_owner() {
    let source = r#"stane "next"
fn keep(flag: Bool) -> Bool { return flag }
agent A(Text) -> Bool
agent B(Text) -> Bool
agent C(List<Bool>) -> Bool
task Check(note: Text) -> Bool {
    allow { A.ask, B.ask, C.ask }
    budget { calls 3 input 128 output 12 }
    let pair = parallel { ask A<Bool>(note), ask B<Bool>(note) }
    let finalReply = ask C<Bool>(pair)
    return keep(finalReply)
}"#;
    for (bad, code, unresolved) in [
        ("transport", "ST330", true),
        ("truexxx", "ST310", true),
        ("42", "ST320", false),
    ] {
        let task = compile(source.as_bytes()).unwrap();
        let mut owner = task.input_owner();
        owner.set(NOTE).unwrap();
        let mut host = Probe { bad: Some(bad), ..Probe::default() };
        let message = owner.run(&mut host).unwrap_err();
        assert!(message.starts_with(code) && !message.contains("private payload"));
        assert_eq!(owner.unresolved(), unresolved);
        assert!(owner.run(&mut host).unwrap_err().starts_with("ST332"));
        assert_eq!(host.calls.load(SeqCst), 2);
    }
}

#[test]
fn the_pair_is_closed_typed_and_costed_including_the_recorded_path() {
    let task = compile(TASK.as_bytes()).unwrap();
    assert_eq!(task.call_count(), 2);
    assert_eq!(task.run_mock().unwrap(), "new Args { complete: true, possibleDuplicate: false }");
    for (old, new) in [
        ("calls 2", "calls 1"),
        ("Completeness.ask, Duplication.ask", "Completeness.ask"),
        ("ask Duplication", "ask Completeness"),
        ("ask Duplication", "delegate Duplication"),
        ("Duplication<Bool>(note)", "Duplication<Bool>(checks)"),
        ("Duplication<Bool>", "Duplication<Int>"),
        ("ask Duplication<Bool>(note)", "ask Duplication<Bool>(note), ask Completeness<Bool>(note)"),
        ("Completeness => true", "Duplication => true"),
    ] {
        let bad = TASK.replace(old, new);
        assert_ne!(bad, TASK);
        assert!(compile(bad.as_bytes()).is_err(), "{new}");
    }
    let renamed = TASK.replace("note", "parallel");
    assert!(compile(renamed.as_bytes()).unwrap().run_mock().is_ok());
}

#[test]
fn delegated_pairs_keep_the_path_order_and_preflight_before_any_serial_call() {
    let source = r#"stane "next"
fn keep(flag: Bool) -> Bool { return flag }
fn agree(checks: List<Bool>) -> Bool { return checks == [true, false] }
agent Extract(Text) -> Text
agent A(Text) -> Bool
agent B(Text) -> Bool
agent Finish(Bool) -> Bool
child Verify(note: Text) -> Bool {
    allow { A.ask, B.ask }
    budget { calls 2 input 8 output 10 }
    let pair = parallel { ask A<Bool>(note), ask B<Bool>(note) }
    assert agree(pair)
    return agree(pair)
}
task Check(note: Text) -> Bool {
    allow { Extract.ask, Verify.delegate, Finish.ask }
    budget { calls 4 input 20 output 18 }
    let clean = ask Extract<Text>(note)
    let ok = delegate Verify<Bool>(clean)
    let finalReply = ask Finish<Bool>(ok)
    return keep(finalReply)
}
mock Check("test") { Extract => "id", A => true, B => false, Finish => true }"#;
    let task = compile(source.as_bytes()).unwrap();
    assert_eq!(task.call_count(), 4);
    assert_eq!(task.run_mock().unwrap(), "true");
    let mut host = Probe { serial_only: true, ..Probe::default() };
    assert!(task.run(NOTE, &mut host).unwrap_err().starts_with("ST330"));
    assert_eq!(host.calls.load(SeqCst), 0);
    let reversed = source.replace("A => true, B => false", "A => false, B => true");
    assert!(compile(reversed.as_bytes()).unwrap().run_mock().unwrap_err().starts_with("ST320"));
    let overspent = source.replace("calls 4", "calls 3");
    assert!(compile(overspent.as_bytes()).is_err());
}

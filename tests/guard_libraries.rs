//! Public checks can narrow different applications without acquiring authority.
use stane::program::{archive, compile_archive, load, lock, Program};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const FINANCE: &str = include_str!("../examples/controls/finance.stane");
const INVOICE: &str = include_str!("../examples/controls/invoice.stane");
const EXPENSES: &str = include_str!("../examples/controls/expenses.stane");
const PROPOSAL: &str = include_str!("../examples/controls/invoice.txt");

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "stane-guards-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        project.write("finance", FINANCE);
        project
    }

    fn write(&self, stem: &str, source: &str) -> PathBuf {
        let path = self.0.join(stem).with_extension("stane");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        path
    }

    fn check(&self, source: &str) -> Program {
        let path = self.write("app", source);
        lock(&path).unwrap();
        load(&path).unwrap()
    }

    fn reject(&self, source: &str, code: &str) {
        let error = lock(&self.write("app", source)).unwrap_err();
        assert!(error.contains(code), "expected {code}, got {error}");
    }
}

impl Drop for Project {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn decide(p: &Program, input: &str) -> String {
    p.evaluate("ReviewInvoice", Some(input.as_bytes())).unwrap()
}

#[test]
fn shared_guard_domains_retain_their_declaring_module() {
    use stane::program::{Data, EvalError};
    let project = Project::new();
    project.write("finance", r#"stane "next"
        module finance
        pub unit Pence
        pub guard MatchLedger {
            request { proposed: Pence }
            facts { recorded: Pence }
            require proposed is recorded else Reject(Mismatch)
        }"#);
    let app = r#"stane "next"
        import finance::{Pence, MatchLedger}
        type Args { proposed: Pence }
        type Facts { recorded: Pence }
        enum Reason { Mismatch }
        fn echo(amount: Pence) -> Pence { return amount }
        guard ReviewInvoice(request: Args) {
            facts ledger: Facts from Register
            use MatchLedger
            permit Queue on localQueue once expires 60s
            audit DecisionRecord
        }
        scenario "a different amount" {
            request new Args { proposed: Pence(2) }
            facts new Facts { recorded: Pence(1) }
            approved true
            expect Reject(Mismatch)
        }"#;
    let p = project.check(app);
    assert!(p.run_scenarios().iter().all(|s| s.failure.is_none()));
    let amount = |name: &str| Data::Domain { name: name.into(), value: 25 };
    let expected = amount("finance::Pence");
    assert_eq!(p.evaluate_data("echo", expected.clone()).unwrap(), expected);
    assert!(matches!(p.evaluate_data("echo", amount("Pence")), Err(EvalError::Input(_))));
    let shadow = app.replace("{Pence, MatchLedger}", "{MatchLedger} unit Pence");
    project.reject(&shadow, "ST221");
}

#[test]
fn one_shared_guard_keeps_authority_local_and_earlier_decisions_reproducible() {
    let project = Project::new();
    let invoice = project.write("invoice", INVOICE);
    let expenses = project.write("expenses", EXPENSES);
    for (path, register, operation, ttl) in [
        (&invoice, "FinanceRegister", "QueueReview", 60),
        (&expenses, "ExpenseRegister", "QueueExpense", 45),
    ] {
        lock(path).unwrap();
        let p = load(path).unwrap();
        let g = p.guard().unwrap();
        assert_eq!((g.register.as_str(), g.operation.as_str(), g.seconds), (register, operation, ttl));
        assert!(p.entry_test_count() > 0);
        assert!(p.run_tests().iter().all(|t| t.failure.is_none()));
        assert!(p.signature("MatchLedger").is_none());
    }
    let original = archive(&invoice).unwrap();
    project.write("finance", &FINANCE.replace("maximum 500000", "maximum 10000"));
    for path in [&invoice, &expenses] {
        assert!(archive(path).unwrap_err().contains("ST141"));
    }
    lock(&invoice).unwrap();
    let changed = load(&invoice).unwrap();
    assert!(changed.run_scenarios().iter().any(|t| t.failure.is_some()));
    let input = PROPOSAL.replace("18451", "18450");
    assert_eq!(decide(&changed, &input), "Decision.Reject(Reason.InvalidAmount)");
    assert_eq!(decide(&compile_archive(&original).unwrap(), &input),
               "Decision.Apply(Operation.QueueReview)");
    assert!(load(&expenses).unwrap_err().contains("ST141"));
}

#[test]
fn field_origins_types_reasons_and_guard_identity_must_match_at_use() {
    let project = Project::new();
    for (old, new) in [
        ("proposedPence: Int", "proposedPence: Text"),
        ("recordedPence: Int", "recordedPence: Bool"),
        ("recordedPence: Int", "amount: Int"),
        ("InvalidAmount, NeedsApproval", "NeedsApproval"),
        ("use MatchLedger", "use MatchLedger use MatchLedger"),
        ("use MatchLedger", "use Unknown"),
    ] {
        assert!(INVOICE.contains(old));
        project.reject(&INVOICE.replacen(old, new, 1), "ST221");
    }
    project.reject(&INVOICE.replace("{MatchLedger}", "{MatchLedger, MatchLedger}"), "ST110");
    project.reject(&INVOICE.replace("{MatchLedger}", "{InvoiceAmount}"), "ST221");
}

#[test]
fn equal_uses_the_register_even_if_the_agent_can_supply_a_same_named_field() {
    let project = Project::new();
    let app = INVOICE.split_once("scenario ").unwrap().0
        .replace("{MatchLedger}", "{InvoiceAmount}")
        .replace("use MatchLedger", "require proposedPence satisfies InvoiceAmount else Reject(InvalidAmount)")
        .replace("proposedPence: Int", "proposedPence: Int, recordedPence: Int");
    let forged = PROPOSAL.replace("proposedPence: 18451", "proposedPence: 18451, recordedPence: 18451");
    assert_eq!(decide(&project.check(&app), &forged), "Decision.Reject(Reason.InvalidAmount)");
    project.reject(&app.replace("Facts { recordedPence: Int,", "Facts {"), "ST211");
    project.reject(&app.replace("guard ReviewInvoice",
        "fn fake(recordedPence: Int) -> Bool { return recordedPence satisfies InvoiceAmount } guard ReviewInvoice"),
        "ST211");
    project.write("finance", &FINANCE
        .replace("proposedPence: Int", "proposedPence: Int, recordedPence: Int")
        .replace("facts { recordedPence: Int,", "facts {"));
    project.reject(INVOICE, "ST211");
}

#[test]
fn library_checks_can_stop_an_action_but_cannot_issue_it_or_read_approval() {
    let project = Project::new();
    for (old, new, code) in [
        ("pub guard", "guard", "ST220"),
        ("Reject(Duplicate)", "Apply(QueueReview)", "ST220"),
        ("duplicate: Bool", "approved: Bool", "ST220"),
        ("not duplicate", "approved", "ST110"),
        ("else Reject(InvalidAmount)", "else Reject(InvalidAmount) permit Send on Other once expires 1s", "ST101"),
    ] {
        assert!(FINANCE.contains(old));
        project.write("finance", &FINANCE.replacen(old, new, 1));
        project.reject(INVOICE, code);
    }
}

#[test]
fn imported_checks_resolve_private_helpers_in_the_defining_library() {
    let project = Project::new();
    let library = FINANCE
        .replace("pub guard", "fn clean(flag: Bool) -> Bool { return not flag } pub guard")
        .replace("not duplicate", "clean(duplicate)");
    project.write("finance", &library);
    let p = project.check(&INVOICE.replace("type Args", "fn clean(flag: Bool) -> Bool { return true } type Args"));
    assert!(p.run_tests().iter().all(|t| t.failure.is_none()));
    assert!(p.evaluate("finance::clean", Some(b"false")).is_err());
    project.reject(&INVOICE.replace("{MatchLedger}", "{MatchLedger, clean}"), "ST140");
}

#[test]
fn a_nested_module_cannot_replace_a_generated_guard_predicate() {
    let project = Project::new();
    project.write("finance", &FINANCE.replace("MatchLedger", "ledger"));
    project.write("finance/ledger", r#"stane "next"
module finance::ledger
pub fn check1(proposedPence: Int, duplicate: Bool, recordedPence: Int) -> Bool { return true }"#);
    let app = INVOICE.replace("MatchLedger", "ledger")
        .replace("type Args", "import finance::ledger::{check1} type Args");
    let p = project.check(&app);
    let duplicate = PROPOSAL.replace("18451", "18450").replace("duplicate: false", "duplicate: true");
    assert_eq!(decide(&p, &duplicate), "Decision.Reject(Reason.Duplicate)");
}

#[test]
fn the_evaluation_guide_detects_a_one_penny_change_to_the_cap() {
    let guide = include_str!("fixtures/invoice-limit.md").replace("\r\n", "\n");
    let cases = guide.split_once("```stane\n").unwrap().1.split_once("\n```").unwrap().0;
    let source = format!("{INVOICE}\n{cases}\n");
    let project = Project::new();
    let before = project.check(&source).run_scenarios();
    assert_eq!(before.len(), 6);
    assert!(before.iter().all(|t| t.failure.is_none()));

    project.write("finance", &FINANCE.replace("maximum 500000", "maximum 499999"));
    let after = project.check(&source).run_scenarios();
    let failed: Vec<_> = after.iter().filter(|t| t.failure.is_some()).collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].name, "scenario: At the inclusive cap");
}

#[test]
fn changing_a_reason_fails_before_adding_a_passing_duplicate() {
    let guide = include_str!("fixtures/duplicate-invoice.md").replace("\r\n", "\n");
    let case = guide.split_once("```stane\n").unwrap().1.split_once("\n```").unwrap().0;
    let project = Project::new();
    let wrong = INVOICE.replacen("expect Reject(InvalidAmount)", "expect Reject(Duplicate)", 1);
    let failed = project.check(&wrong).scenario_results();
    assert_eq!(failed.iter().filter(|t| t.failure.is_some()).count(), 1);
    assert_eq!(failed[0].expected, "Reject(Duplicate)");
    assert_eq!(failed[0].actual.as_deref(), Some("Reject(InvalidAmount)"));
    let verified = project.check(&format!("{INVOICE}\n{case}\n")).scenario_results();
    assert_eq!(verified.len(), 5);
    assert!(verified.iter().all(|t| t.failure.is_none()));
}

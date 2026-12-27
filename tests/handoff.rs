use stane::program::{compile, Data, EvalError, Schema};

const GRANTS: &str = include_str!("../examples/flow/grants.stane");
const QUOTES: &str = include_str!("../examples/flow/quotes.stane");
const SUPPORT: &str = include_str!("../examples/flow/support.stane");

fn record(fields: &[(&str, Data)]) -> Data {
    Data::Record(fields.iter().map(|(k, v)| (k.to_string(), v.clone())).collect())
}

fn grant() -> Data {
    record(&[("reference", Data::Text("G-14".into())), ("income", Data::Int(9999))])
}

fn rejects(source: &str, code: &str) {
    let diagnostic = compile(source.as_bytes()).unwrap_err();
    assert_eq!(diagnostic.code, code, "{diagnostic:?} for {source}");
    assert!(stane::check_source(source.as_bytes()).is_err());
}

#[test]
fn cli_runs_the_examples_and_reports_the_route_without_private_values() {
    let run = |args: &[&str]| std::process::Command::new(env!("CARGO_BIN_EXE_stane"))
        .args(args).output().unwrap();
    let file = "examples/flow/quotes.stane";
    let labels = run(&["inspect", "--sensitive", file]);
    assert!(labels.status.success(), "{labels:?}");
    assert_eq!(String::from_utf8(labels.stdout).unwrap().trim(), concat!(
        r#"[{"record":"Batch","field":"quotes","sensitive":true,"handling":"handoff"},"#,
        r#"{"record":"Brief","field":"payable","sensitive":true,"handling":"handoff"}]"#,
    ));
    let route = run(&["inspect", file]);
    assert!(route.status.success(), "{route:?}");
    let report = String::from_utf8(route.stdout).unwrap();
    assert!(report.contains("handoff prepare from QuoteRegister to BuyingDesk"));
    assert!(!report.contains("R17"));
    for args in [
        &["test", "examples/units", "examples/generics", "examples/flow"][..],
        &["scenario", "examples/units/invoice.stane"][..],
    ] {
        let result = run(args);
        assert!(result.status.success(), "{result:?}");
    }
    let formatted = stane::editor::format(QUOTES.as_bytes()).unwrap();
    assert_eq!(formatted, stane::editor::format(formatted.as_bytes()).unwrap());
    assert!(compile(formatted.as_bytes()).unwrap().handoff().is_some());
}

#[test]
fn published_units_generics_and_handoff_snippets_stay_executable() {
    let spec = include_str!("../docs/SPECIFICATION.md");
    for document in [
        spec.split_once("### Domain types and units").unwrap().1,
        spec.split_once("### Generic functions and enums").unwrap().1,
        spec.split_once("### Checked handoffs").unwrap().1,
        include_str!("../docs/guides/units.md"),
        include_str!("../docs/guides/generics.md"),
        include_str!("../docs/guides/flow.md"),
    ] {
        let source = document.split_once("```stane").unwrap().1.split_once("```").unwrap().0;
        let program = compile(source.as_bytes()).unwrap();
        assert!(program.handoff().is_some() || program.test_count() > 0);
        for test in program.run_tests() {
            assert!(test.failure.is_none(), "{test:?}");
        }
    }
}

#[test]
fn native_tests_and_delivery_preserve_labels_and_origin() {
    for source in [GRANTS, SUPPORT, QUOTES] {
        let program = compile(source.as_bytes()).unwrap();
        assert!(program.test_count() > 0);
        for test in program.run_tests() {
            assert!(test.failure.is_none(), "{test:?}");
        }
    }
    let program = compile(GRANTS.as_bytes()).unwrap();
    assert!(program.inspect().contains("handoff prepare from GrantsRegister to ReviewDesk"));
    let result = program.handoff_data("prepare", "GrantsRegister", "ReviewDesk", grant()).unwrap();
    assert_eq!(result.route().source, "GrantsRegister");
    assert_eq!(result.route().destination, "ReviewDesk");
    assert_eq!(result.route().input, "Application");
    assert_eq!(result.route().output, "Review");
    assert_eq!(result.sensitive_fields().collect::<Vec<_>>(), ["needsReview"]);
    assert_eq!(result.data(), &record(&[
        ("reference", Data::Text("G-14".into())), ("needsReview", Data::Bool(true)),
    ]));
    assert!(!format!("{result:?}").contains("G-14"));
}

#[test]
fn a_generic_quote_handoff_checks_units_ranges_and_derived_fields_together() {
    let program = compile(QUOTES.as_bytes()).unwrap();
    let (Schema::Record { fields, .. }, Schema::Record { fields: output, .. }) =
        program.handoff_signature().unwrap() else { panic!("expected record schemas") };
    assert!(matches!(&fields["discount"],
        Schema::Domain { name, minimum: 0, maximum: 100 } if name == "Percentage"));
    assert!(matches!(&output["payable"], Schema::Tagged { name, .. } if name == "Selection<Pence>"));
    let money = |name: &str, value| Data::Domain { name: name.to_owned(), value };
    let send = |quote, discount| program.handoff_data("prepare", "QuoteRegister", "BuyingDesk",
        record(&[("reference", Data::Text("R17".into())), ("quotes", Data::List(vec![quote])),
            ("discount", money("Percentage", discount))]));
    let delivery = send(money("Pounds", 12), 10).unwrap();
    assert_eq!(delivery.sensitive_fields().collect::<Vec<_>>(), ["payable"]);
    assert_eq!(delivery.data(), &record(&[
        ("reference", Data::Text("R17".into())),
        ("payable", Data::Tagged("Single".into(), Some(Box::new(money("Pence", 1080))))),
    ]));
    for (value, rate) in [(money("Pence", 12), 10), (Data::Int(12), 10), (money("Pounds", 12), 101)] {
        assert!(matches!(send(value, rate), Err(EvalError::Input(_))));
    }
    assert!(matches!(send(money("Pounds", i64::MAX), 0), Err(EvalError::Program(_))));
    assert!(matches!(send(money("Pounds", -1), 10), Err(EvalError::Program(_))));
    rejects(&QUOTES.replace("sensitive payable", "payable"), "ST341");
    rejects(&QUOTES.replace("select_one<Pounds>(quotes)", "select_one<Pence>(quotes)"), "ST120");
    let probe = r#"stane "next"
        unit Pounds
        unit Pence
        type Price { sensitive amount: Pounds }
        type Conversion { answer: Pence }
        fn same<T>(value: T) -> T { return value }
        fn convert(quote: Price) -> Conversion {
            return new Conversion { answer: Pence(same<Pounds>(quote.amount).value * 100) }
        }
        handoff convert from Register to Desk"#;
    rejects(probe, "ST341");
    compile(probe.replace("answer: Pence }", "sensitive answer: Pence }").as_bytes()).unwrap();
}

#[test]
fn check_the_route_before_decoding_and_close_other_entry_points() {
    let program = compile(GRANTS.as_bytes()).unwrap();
    for (name, origin, receiver) in [
        ("prepare", "Agent", "ReviewDesk"),
        ("prepare", "GrantsRegister", "UnapprovedDesk"),
        ("checkIncome", "GrantsRegister", "ReviewDesk"),
    ] {
        for data in [grant(), Data::Bool(false)] {
            let err = program.handoff_data(name, origin, receiver, data).unwrap_err();
            assert!(matches!(err, EvalError::Input(d) if d.code == "ST342"));
        }
    }
    let forged = record(&[("reference", Data::Text("G-14".into())),
        ("income", Data::Int(9999)), ("source", Data::Text("GrantsRegister".into()))]);
    let err = program.handoff_data("prepare", "GrantsRegister", "ReviewDesk", forged).unwrap_err();
    assert!(matches!(err, EvalError::Input(d) if d.code == "ST120"));
    assert!(program.signature("prepare").is_none());
    assert!(program.evaluate_data("prepare", grant()).is_err());
    assert!(program.evaluate("checkIncome", Some(b"9999")).is_err());
    assert!(program.trace_html("checkIncome", Some(b"9999")).is_err());
}

fn policy(body: &str) -> String {
    format!(r#"stane "next"
type Account {{ sensitive balance: Int, reference: Int }}
type Report {{ amount: Int }}
fn copy(n: Int) -> Int {{ return n }}
fn send(account: Account) -> Report {{ {body} }}
handoff send from Ledger to AuditDesk"#)
}

#[test]
fn reject_explicit_implicit_and_aggregate_leaks() {
    for body in [
        "return new Report { amount: account.balance }",
        "let b = account.balance return new Report { amount: b + 1 }",
        "return new Report { amount: copy(account.balance) }",
        "return new Report { amount: len([account.balance]) }",
        "let copyOfAccount = account return new Report { amount: copyOfAccount.balance }",
        "let b = new Report { amount: account.balance } return new Report { amount: b.amount }",
        "let b: Option<Int> = Some(account.balance) return new Report { amount: recover(b, 0) }",
        "if account.balance < 0 { return new Report { amount: 1 } } return new Report { amount: 2 }",
        "let b: Option<Int> = Some(account.balance) match b {
            None => { return new Report { amount: 0 } }
            Some(amount) => { return new Report { amount: amount } }
        }",
        "assert account.balance > 0 return new Report { amount: 1 }",
    ] {
        rejects(&policy(body), "ST341");
    }
    rejects(&SUPPORT.replace("sensitive noteCount", "noteCount"), "ST341");
    rejects(&GRANTS.replace("sensitive needsReview", "needsReview"), "ST341");
}

#[test]
fn permit_public_calculation_and_confidential_branch_output() {
    compile(policy("return new Report { amount: copy(account.reference) + 1 }").as_bytes()).unwrap();
    let source = policy("if account.balance < 0 { return new Report { amount: 0 } }
        return new Report { amount: 1 }").replace("amount: Int", "sensitive amount: Int");
    compile(source.as_bytes()).unwrap();
}

#[test]
fn nested_output_labels_must_reach_the_receiver_even_for_public_input() {
    let source = r#"stane "next"
type Public { reference: Int }
type Parcel<T> { sensitive item: T }
enum Envelope { Empty, Wrapped(Parcel<Int>) }
type Report { parcel: Envelope }
fn prepare(source: Public) -> Report {
    let note = new Parcel<Int> { item: source.reference }
    return new Report { parcel: Envelope.Wrapped(note) }
}
handoff prepare from Register to Review"#;
    rejects(source, "ST341");
    let generic = source.replace("enum Envelope { Empty, Wrapped(Parcel<Int>) }",
        "enum Envelope<T> { Empty, Wrapped(T) }")
        .replace("parcel: Envelope }", "parcel: Envelope<Parcel<Int>> }")
        .replace("Envelope.Wrapped(note)", "Envelope<Parcel<Int>>.Wrapped(note)");
    rejects(&generic, "ST341");
    let labelled = source.replace("parcel: Envelope }", "sensitive parcel: Envelope }");
    let program = compile(labelled.as_bytes()).unwrap();
    let data = record(&[("reference", Data::Int(3))]);
    let value = program.handoff_data("prepare", "Register", "Review", data).unwrap();
    assert_eq!(value.sensitive_fields().collect::<Vec<_>>(), ["parcel"]);
}

#[test]
fn unsupported_forms_fail_closed_and_plain_programs_keep_their_api() {
    rejects(&policy("var n = 0 set n = account.balance return new Report { amount: n }"), "ST340");
    rejects(&policy("let result = new Report { amount: 1 } return result"), "ST340");
    rejects(&format!("{GRANTS}\nhandoff prepare from GrantsRegister to Other"), "ST340");
    rejects(&GRANTS.replace("handoff prepare", "handoff checkIncome"), "ST340");
    let unbound = GRANTS.split("handoff prepare").next().unwrap();
    let program = compile(unbound.as_bytes()).unwrap();
    assert!(program.handoff().is_none());
    assert!(program.handoff_signature().is_none());
    assert!(program.evaluate_data("prepare", grant()).is_ok());
    assert!(program.handoff_data("prepare", "GrantsRegister", "ReviewDesk", grant()).is_err());
}

#[test]
fn a_route_without_sensitive_fields_still_cannot_be_reused_by_a_task() {
    let source = include_str!("../examples/tasks/triage.stane").replacen(
        "agent Reader",
        "fn prepare(p: Proposal) -> Review { return new Review { agrees: eligible(p) } }
         handoff prepare from Register to Desk
         agent Reader",
        1,
    );
    assert_eq!(stane::check_source(source.as_bytes()).unwrap_err().code, "ST340");
}

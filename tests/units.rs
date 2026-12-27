//! Nominal integer domains stay checked at source and data boundaries.
use stane::program::{compile, Data, EvalError, Program, Schema};

const PRICING: &[u8] = include_bytes!("../examples/units/pricing.stane");
const INVOICE: &str = include_str!("../examples/units/invoice.stane");

fn domain(name: &str, value: i64) -> Data {
    Data::Domain { name: name.into(), value }
}

fn checked(source: &[u8]) -> Program {
    let stane::Source::Program(p) = stane::check_source(source).unwrap() else { panic!() };
    p
}

#[test]
fn the_beginner_lesson_is_an_executable_program() {
    let guide = include_str!("../docs/guides/units.md");
    let example = guide.split_once("```stane").unwrap().1.split_once("```").unwrap().0;
    let p = checked(example.as_bytes());
    assert_eq!(p.test_count(), 1);
    assert!(p.run_tests().iter().all(|t| t.failure.is_none()));
}

#[test]
fn published_examples_run_with_both_input_interfaces() {
    let p = checked(PRICING);
    assert_eq!(p.test_count(), 2);
    assert!(p.run_tests().iter().all(|t| t.failure.is_none()));
    let input = include_bytes!("../examples/units/amount.txt");
    assert_eq!(p.evaluate("to_pence", Some(input)).unwrap(), "Pence(1200)");
    assert_eq!(p.evaluate_data("to_pence", domain("Pounds", 12)).unwrap(), domain("Pence", 1200));
    assert!(matches!(p.evaluate_data("to_pence", domain("Pounds", i64::MAX)),
        Err(EvalError::Program(d)) if d.code == "ST202"));

    let p = checked(INVOICE.as_bytes());
    assert_eq!(p.scenario_count(), 4);
    assert!(p.run_scenarios().iter().all(|t| t.failure.is_none()));
    assert!(p.guard_diagnostics().is_empty());
}

#[test]
fn reject_implicit_conversions_and_mixed_operations_even_in_unreachable_code() {
    for expr in ["amount is Pounds(1)", "amount is above 0", "amount <= Percentage(1)",
        "amount + Pence(1) is Pence(2)", "Pence(amount) is amount", "Pence(false) is amount",
        "amount == amount.value", "amount is Other(1)", "accept(1)", "accept(Pounds(1))",
        "amount.bad is 0", "amount * 1 is 1", "abs(amount) is 1"] {
        let source = format!(r#"stane "next"
            unit Pence
            unit Pounds
            type Percentage = Int within 0..100
            type Other = Int within 0..100
            fn accept(n: Pence) -> Bool {{ return true }}
            fn check(amount: Pence) -> Bool {{ return true or ({expr}) }}
        "#);
        assert!(compile(source.as_bytes()).is_err(), "accepted {expr}");
    }
    let bad = INVOICE.replace("recorded: Pence,", "recorded: Percentage,");
    assert_eq!(compile(bad.as_bytes()).unwrap_err().code, "ST120");
}

#[test]
fn validate_bounds_declarations_and_literals_before_execution() {
    for decl in ["type Rate = Int within 10..0", "type Rate = Int within 0..9223372036854775808",
        "type Rate = Int within 1..", "type Rate = Int within 1.2", "type Rate = Int within true..3",
        "type Rate = Text within 1..2", "unit Rate unit Rate", "unit Rate type Rate { x: Int }"] {
        let source = format!("stane \"next\" {decl} fn ok() -> Bool {{ return true }}");
        assert!(compile(source.as_bytes()).is_err(), "accepted {decl}");
    }
    let bad = br#"stane "next" type Score = Int within 5..4 fn ok() -> Bool { return true }"#;
    assert_eq!(compile(bad).unwrap_err().code, "ST230");
    for n in [-1, 101] {
        let source = format!(r#"stane "next" type Rate = Int within 0..100
            fn bad() -> Bool {{ return false and Rate({n}) is Rate(1) }}"#);
        assert_eq!(compile(source.as_bytes()).unwrap_err().code, "ST231");
    }
    let units = (0..128).map(|i| format!("unit U{i} ")).collect::<String>();
    let many = format!("stane \"next\" {units} fn ok() -> Bool {{ return true }}");
    assert_eq!(compile(many.as_bytes()).unwrap_err().code, "ST130");
}

#[test]
fn text_and_typed_arguments_cannot_forge_values_or_execute_expressions() {
    let p = checked(br#"stane "next"
        type Rate = Int within -2..2
        fn echo(x: Rate) -> Rate { return x }
        fn construct(n: Int) -> Rate { return Rate(n) }
    "#);
    let schema = Schema::Domain { name: "Rate".into(), minimum: -2, maximum: 2 };
    assert_eq!(p.signature("echo"), Some((schema.clone(), schema)));
    assert!(p.inspect().contains("domain Rate within -2..2"));
    for n in [-2, 0, 2] {
        let literal = format!("Rate({n})");
        assert_eq!(p.evaluate("echo", Some(literal.as_bytes())).unwrap(), literal);
        assert_eq!(p.evaluate_data("echo", domain("Rate", n)).unwrap(), domain("Rate", n));
        assert_eq!(p.evaluate_data("construct", Data::Int(n)).unwrap(), domain("Rate", n));
    }
    for input in ["2", "Rate(3)", "Rate(-3)", "Other(2)", "Rate(1+1)", "Rate(construct(2))", "Rate(true)"] {
        assert!(matches!(p.evaluate("echo", Some(input.as_bytes())), Err(EvalError::Input(_))));
    }
    for bad in [Data::Int(2), domain("Other", 2), domain("Rate", -3), domain("Rate", 3)] {
        assert!(matches!(p.evaluate_data("echo", bad), Err(EvalError::Input(_))));
    }
    let private = 8675309;
    assert!(matches!(p.evaluate_data("construct", Data::Int(private)),
        Err(EvalError::Program(d)) if d.code == "ST231" && !d.message.contains("8675309")));
    assert!(matches!(p.evaluate_data("echo", domain("Rate", private)),
        Err(EvalError::Input(d)) if d.code == "ST231" && !d.message.contains("8675309")));
    assert!(!p.trace_html("echo", Some(b"Rate(2)")).unwrap().contains("Rate(2)"));
}

#[test]
fn domains_preserve_nominal_identity_and_bounds_inside_containers() {
    let p = checked(br#"stane "next"
        unit Signed
        type Level = Int within 4..4
        type Boxed<T> { entries: List<T> }
        fn levels(data: Boxed<Level>) -> Boxed<Level> { return data }
        fn identity(n: Signed) -> Signed { return n }
        test "signed boundaries" {
            assert Signed(-9223372036854775808) < Signed(9223372036854775807)
            assert Signed(2) >= Signed(2)
            assert Signed(2) is not Signed(-2)
        }
    "#);
    assert!(p.run_tests().iter().all(|t| t.failure.is_none()));
    for n in [i64::MIN, i64::MAX] {
        let value = domain("Signed", n);
        assert_eq!(p.evaluate_data("identity", value.clone()).unwrap(), value);
    }
    let data = |x| Data::Record([("entries".into(), Data::List(vec![x]))].into());
    let valid = data(domain("Level", 4));
    assert_eq!(p.evaluate_data("levels", valid.clone()).unwrap(), valid);
    for bad in [domain("Signed", 4), domain("Level", 5), Data::Int(4)] {
        assert!(matches!(p.evaluate_data("levels", data(bad)), Err(EvalError::Input(_))));
    }
}

#[test]
fn guard_diagnostics_keep_track_of_domain_reads_and_contradictions() {
    let p = checked(br#"stane "next"
        unit Pence
        type Args { proposed: Pence }
        type Facts { recorded: Pence }
        enum Reason { Invalid }
        guard Check(request: Args) {
            facts ledger: Facts from Register
            require ledger.recorded.value is above 0 else Reject(Invalid)
            require proposed is above Pence(20) else Reject(Invalid)
            require proposed is below Pence(10) else Reject(Invalid)
            permit Queue on localQueue once expires 60s
            audit DecisionRecord
        }"#);
    let warnings = p.guard_diagnostics();
    assert!(warnings.iter().all(|w| w.code != "STW01"));
    assert!(warnings.iter().any(|w| w.code == "STW05"));
}

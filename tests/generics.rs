use stane::program::{archive, compile, compile_archive, lock, Data, EvalError, Schema};
use std::collections::BTreeMap;
use std::fs;

const SELECTION: &[u8] = include_bytes!("../examples/generics/selection.stane");
const DELIVERY: &[u8] = include_bytes!("../examples/generics/delivery.stane");

#[test]
fn a_concrete_workflow_uses_tagged_cases_even_for_a_unit_only_generic_enum() {
    let p = compile(br#"stane "next"
        enum Flag<T> { On, Off }
        type Switch { state: Flag<Int> }
        workflow readSwitch(item: Switch) -> Flag<Int> { return item.state }
    "#).unwrap();
    let (_, Schema::Tagged { name, variants }) = p.signature("readSwitch").unwrap()
        else { panic!("expected a tagged generic enum") };
    assert_eq!(name, "Flag<Int>");
    assert_eq!(variants, BTreeMap::from([("On".into(), None), ("Off".into(), None)]));
    let switch = |state| Data::Record(BTreeMap::from([("state".into(), state)]));
    let on = Data::Tagged("On".into(), None);
    assert_eq!(p.evaluate_data("readSwitch", switch(on.clone())).unwrap(), on);
    assert!(matches!(p.evaluate_data("readSwitch", switch(Data::Variant("On".into()))),
        Err(EvalError::Input(_))));
}

#[test]
fn generic_arguments_preserve_domain_identity_and_bounds() {
    let source = r#"stane "next"
        unit Pence
        unit Pounds
        type Percentage = Int within 0..100
        enum Sample<T> { Missing, Reading(T) }
        fn sample<T>(value: T) -> Sample<T> { return Sample<T>.Reading(value) }
        fn wrap(rate: Percentage) -> Sample<Percentage> { return sample<Percentage>(rate) }
        test "domains" {
            assert sample<Pence>(Pence(6)) == Sample<Pence>.Reading(Pence(6))
        }"#;
    let p = compile(source.as_bytes()).unwrap();
    assert!(p.run_tests()[0].failure.is_none());
    let rate = |value| Data::Domain { name: "Percentage".into(), value };
    assert_eq!(p.evaluate_data("wrap", rate(100)).unwrap(),
        Data::Tagged("Reading".into(), Some(Box::new(rate(100)))));
    assert!(matches!(p.evaluate_data("wrap", rate(101)), Err(EvalError::Input(_))));
    for bad in [
        source.replace("sample<Pence>(Pence", "sample<Pence>(Pounds"),
        source.replace("Sample<Pence>.Reading(Pence", "Sample<Pounds>.Reading(Pounds"),
        source.replace("return Sample<T>.Reading(value)", "assert value == Pence(0) return Sample<T>.Reading(value)"),
    ] {
        assert_eq!(compile(bad.as_bytes()).unwrap_err().code, "ST120");
    }
}

#[test]
fn beginner_program_compiles_and_checks_its_duplicate_case() {
    let guide = include_str!("../docs/guides/generics.md");
    let source = guide.split_once("```stane").unwrap().1.split_once("```").unwrap().0;
    let p = compile(source.as_bytes()).unwrap();
    assert_eq!(p.test_count(), 1);
    assert!(p.run_tests()[0].failure.is_none());
}

#[test]
fn two_record_types_share_one_helper_but_only_concrete_entries_are_exposed() {
    for source in [SELECTION, DELIVERY] {
        let p = compile(source).unwrap();
        assert_eq!(p.test_count(), 2);
        for t in p.run_tests() { assert!(t.failure.is_none(), "{t:?}"); }
        let formatted = stane::editor::format(source).unwrap();
        assert_eq!(formatted, stane::editor::format(formatted.as_bytes()).unwrap());
        compile(formatted.as_bytes()).unwrap();
    }
    let p = compile(SELECTION).unwrap();
    let input = include_bytes!("../examples/generics/inspection.txt");
    assert_eq!(p.evaluate("route", Some(input)).unwrap(), "Route.Queue");
    assert!(p.signature("exactly_one").is_none());
    assert!(matches!(p.evaluate("exactly_one", Some(input)), Err(EvalError::Program(_))));
    assert!(p.inspect().contains("generic fn exactly_one<T>"));
    assert_eq!(p.evaluate("select_repair", Some(b"[]")).unwrap(), "Pick.Empty");
    assert!(matches!(p.evaluate("select_repair", Some(input)), Err(EvalError::Input(_))));
}

#[test]
fn nested_payload_schemas_and_host_data_resolve_both_parameters() {
    let p = compile(DELIVERY).unwrap();
    let (Schema::Tagged { name, variants }, _) = p.signature("tracking").unwrap() else { panic!() };
    assert_eq!(name, "Reply<Parcel, Delay>");
    assert!(matches!(&variants["Received"], Some(Schema::Record { name, .. }) if name == "ReceiptNote<Parcel>"));
    assert!(matches!(&variants["Deferred"], Some(Schema::Enum { name, .. }) if name == "Delay"));
    let input = br#"Reply.Received(new ReceiptNote { item: new Parcel { tracking: "AB" } })"#;
    assert_eq!(p.evaluate("tracking", Some(input)).unwrap(), "Some(\"AB\")");
    let tagged = |field| Data::Tagged("Deferred".into(), Some(Box::new(field)));
    assert_eq!(p.evaluate_data("tracking", tagged(Data::Variant("LostReply".into()))).unwrap(),
        Data::Tagged("None".into(), None));
    assert!(matches!(p.evaluate_data("tracking", tagged(Data::Int(0))), Err(EvalError::Input(_))));

    let p = compile(SELECTION).unwrap();
    let repair = Data::Record(BTreeMap::from([
        ("ticket".into(), Data::Int(12)), ("urgent".into(), Data::Bool(false))
    ]));
    assert_eq!(p.evaluate_data("select_repair", Data::List(vec![repair.clone()])).unwrap(),
        Data::Tagged("Found".into(), Some(Box::new(repair))));
    assert_eq!(p.evaluate_data("select_repair", Data::List(vec![])).unwrap(),
        Data::Tagged("Empty".into(), None));
}

#[test]
fn nested_calls_restore_type_bindings_and_keep_context_for_empty_values() {
    let p = compile(br#"stane "next"
        enum Flag<A> { Absent, Present(A) }
        fn identity<A>(value: A) -> A { return value }
        fn pick<A, B>(one: A, two: B) -> A {
            let absent = identity<Flag<B>>(Flag<B>.Absent)
            assert absent == Flag<B>.Absent
            let empty = identity<List<A>>([])
            assert len(empty) == 0
            return identity<A>(one)
        }
        fn outer<T>(value: T) -> T { return pick<T, Option<Int>>(value, None) }
        fn compare(identity: Int) -> Bool { return identity < 7 }
        test "calls" {
            assert outer<Text>("ok") == "ok"
            assert outer<Bool>(true)
            assert compare(5)
        }"#).unwrap();
    assert!(p.run_tests()[0].failure.is_none());
}

#[test]
fn invalid_generic_bodies_and_invalid_instantiations_fail_before_execution() {
    for invalid in [
        "fn invalid<T>(v: T) -> Int { return v.amount }",
        "fn invalid<T>(v: T) -> T { return v + 1 }",
        "fn invalid<A, B>(v: A) -> B { return v }",
        "fn invalid<T, T>(v: T) -> T { return v }",
        "fn invalid<A, B, C, D, E>() -> Bool { return true }",
        "fn looped<T>(v: T) -> T { return looped<List<T>>([v]) }",
        "fn bad() -> Int { return identity(4) }",
        "fn bad() -> Int { return identity<Int, Bool>(4) }",
        "fn bad() -> Int { return identity<Int>(false) }",
        "fn bad() -> Int { return identity<Int>() }",
        "enum Recursive<T> { Again(Recursive<T>) }",
        "enum Bad<T> { Failed(U) }",
        "enum Bad<A, B, C, D, E> { Failed(A) }",
        "enum Bad<T, T> { Failed(T) }",
        "fn bad() -> Pick<Int> { return Pick<Text>.Empty }",
        "fn bad() -> Pick<Int> { return Pick<Int>.Found(false) }",
        "fn bad() -> Pick<Int> { return Pick.Empty }",
        "fn bad() -> Pick<Int> { return Pick<Int, Bool>.Empty }",
        "fn bad<T>(x: Pick<T>) -> T { match x { Pick.Found(v) => { return v } } }",
        "fn bad<T>(x: Pick<T>) -> Int { match x { Pick.Empty => { return 0 } Pick.Found(v) => { return v } } }",
        "fn bad<T>(x: Pick<T>) -> Int { match x { Pick.Empty => { return 0 } Pick.Empty => { return 1 } } }",
    ] {
        let src = format!(r#"stane "next"
            enum Pick<T> {{ Empty, Found(T) }}
            fn identity<T>(v: T) -> T {{ return v }}
            {invalid}"#);
        assert!(compile(src.as_bytes()).is_err(), "accepted {invalid}");
    }
}

#[test]
fn substituted_local_shapes_remain_bounded_even_through_an_intermediate_call() {
    let body = r#"stane "next"
        fn inner<T>() -> Bool { let unused: List<List<T>> = [] return true }
        fn middle<U>() -> Bool { return inner<U>() }"#;
    for (depth, valid) in [(9, true), (10, false)] {
        let arg = format!("{}Int{}", "List<".repeat(depth), ">".repeat(depth));
        let src = format!("{body} fn main() -> Bool {{ return middle<{arg}>() }}");
        let result = compile(src.as_bytes());
        if valid { assert_eq!(result.unwrap().evaluate("main", None).unwrap(), "true"); }
        else { assert_eq!(result.unwrap_err().code, "ST130"); }
    }
    let wide = format!("{}Int{}", "Multi<".repeat(6), ">".repeat(6));
    let src = format!(r#"stane "next" enum Multi<T> {{ A(T), B(T) }}
        fn main(x: {wide}) -> Bool {{ return true }}"#);
    assert_eq!(compile(src.as_bytes()).unwrap_err().code, "ST130");
}

#[test]
fn exported_generic_functions_and_enums_survive_a_locked_archive() {
    let dir = std::env::temp_dir().join(format!("stane-generic-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let entry = dir.join("app.stane");
    fs::write(dir.join("selection.stane"), r#"stane "next"
        module selection
        pub enum Pick<T> { Found(T), Empty }
        pub fn picked<T>(v: T) -> Pick<T> { return Pick<T>.Found(v) }"#).unwrap();
    fs::write(&entry, r#"stane "next"
        import selection::{Pick, picked}
        fn main() -> Int {
            match picked<Int>(7) {
                Pick.Found(n) => { return n }
                Pick.Empty => { return 0 }
            }
        }"#).unwrap();
    lock(&entry).unwrap();
    let bytes = archive(&entry).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    let p = compile_archive(&bytes).unwrap();
    assert_eq!(p.evaluate("main", None).unwrap(), "7");
}

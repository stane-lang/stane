//! Exercise built-ins through the public compiler and evaluator.
use stane::program::{compile, EvalError, Program};

fn module(body: &str) -> Program {
    let source = format!("stane \"next\"\n{body}");
    compile(source.as_bytes()).unwrap_or_else(|d| panic!("{d:?}\n{source}"))
}

fn check_native(body: &str) {
    let results = module(body).run_tests();
    assert_eq!(results.len(), 1);
    assert!(results[0].failure.is_none(), "{results:?}");
}

#[test]
fn strict_dates_use_gregorian_calendar_rules() {
    let p = module("fn check(date: Text) -> Bool { return is_valid_date(date) }");
    for date in ["0001-01-01", "1582-10-10", "2000-02-29", "2028-02-29", "9999-12-31"] {
        let literal = format!(r#""{date}""#);
        assert_eq!(p.evaluate("check", Some(literal.as_bytes())).unwrap(), "true", "{date}");
    }
    for date in [
        "", "0000-01-01", "10000-01-01", "1900-02-29", "2027-02-29", "2100-02-29",
        "2000-02-30", "2028-00-01", "2028-13-01", "2028-02-00", "2028-04-31",
        "2028-01-32", "2028-2-29", "2028-02-9", "2028/02/29", "2028-02-29Z",
        " 2028-02-29", "2028-02-29 ", "2028-+1-01", "+028-01-01", "202é01-01",
    ] {
        let literal = format!(r#""{date}""#);
        assert_eq!(p.evaluate("check", Some(literal.as_bytes())).unwrap(), "false", "{date}");
    }
}

#[test]
fn text_operations_count_bytes_and_preserve_case_and_internal_spaces() {
    check_native(r#"
        test "text" {
            assert bytes("Aé水") == 6
            assert !nonempty(" \t\r\n")
            assert nonempty(" \t0\n")
            assert trim(" \t\r\n two  words \n") == "two  words"
            assert join("a", "b") == "ab"
            assert contains("Aé水", "é")
            assert !contains("Stane", "stane")
            assert starts_with("Stane", "Sta")
            assert !starts_with("Stane", "tane")
            assert contains("", "") && starts_with("x", "")
        }
    "#);
    let p = module("fn keep(s: Text) -> Bool { return nonempty(s) && trim(s) == s }");
    let nbsp = "\"\u{a0}\"";
    assert_eq!(p.evaluate("keep", Some(nbsp.as_bytes())).unwrap(), "true");
}

#[test]
fn safe_indexing_preserves_the_element_type_and_never_wraps() {
    check_native(r#"
        type Row { title: Text }
        fn title_at(rows: List<Row>, index: Int) -> Text {
            match at(rows, index) {
                Some(row) => { return row.title }
                None => { return "missing" }
            }
        }
        test "zero-based access" {
            let rows = [new Row { title: "one" }, new Row { title: "two" }]
            let empty: List<Row> = []
            assert len(empty) == 0 && len(rows) == 2
            assert title_at(rows, 0) == "one"
            assert title_at(rows, len(rows) - 1) == "two"
            assert title_at(rows, -1) == "missing"
            assert title_at(rows, 2) == "missing"
            assert title_at(rows, 9223372036854775807) == "missing"
            assert title_at(empty, 0) == "missing"
        }
    "#);
}

#[test]
fn parsing_distinguishes_zero_from_malformed_or_out_of_range_input() {
    let p = module(r#"
        fn decimal(s: Text) -> Int {
            match parse_int(s) {
                Some(n) => { return n }
                None => { return 77 }
            }
        }
    "#);
    for (text, want) in [
        ("0", 0), ("-0", 0), ("-42", -42),
        ("9223372036854775807", i64::MAX), ("-9223372036854775808", i64::MIN),
    ] {
        let literal = format!("\"{text}\"");
        assert_eq!(p.evaluate("decimal", Some(literal.as_bytes())).unwrap(), want.to_string());
    }
    for text in [
        "", "-", "+1", "00", "-01", " 1", "1 ", "--1", "7.0", "1e2", "1_000",
        "３", "9223372036854775808", "-9223372036854775809",
    ] {
        let literal = format!("\"{text}\"");
        assert_eq!(p.evaluate("decimal", Some(literal.as_bytes())).unwrap(), "77", "{text:?}");
    }
}

#[test]
fn arithmetic_and_join_fail_at_the_call_site_when_the_result_will_not_fit() {
    let p = module(r#"
        fn magnitude(n: Int) -> Int { return abs(n) }
        fn size(s: Text) -> Int { return bytes(join(s, "é")) }
        test "extremes" {
            assert min(3, -8) == -8 && max(3, -8) == 3
            assert abs(-9223372036854775807) == 9223372036854775807
            assert abs(0) == 0
        }
    "#);
    assert!(p.run_tests()[0].failure.is_none());
    let exact = format!("\"{}\"", "x".repeat(1022));
    assert_eq!(p.evaluate("size", Some(exact.as_bytes())).unwrap(), "1024");
    let over = format!("\"{}\"", "x".repeat(1023));
    for (entry, value, code) in [
        ("size", over.as_str(), "ST130"),
        ("magnitude", "-9223372036854775808", "ST202"),
    ] {
        let Err(EvalError::Program(d)) = p.evaluate(entry, Some(value.as_bytes())) else {
            panic!("expected {code} from {entry}");
        };
        assert_eq!(d.code, code);
        assert!(d.end > d.start);
    }
}

#[test]
fn arity_and_types_are_checked_before_execution() {
    for expr in [
        "bytes()", "nonempty(1)", r#"contains("abc")"#, r#"starts_with(1, "x")"#,
        "trim(false)", r#"join("a", "b", "c")"#, r#"len("a")"#, "at([1], true)",
        "at(1, 0)", "min(1)", "max(false, 7)", "abs(1, 2)", "parse_int(3)",
        "at([1], 0) + 1", r#"parse_int("42") == 42"#,
    ] {
        let source = format!("stane \"next\"\nfn bad() -> Bool {{ let x = {expr} return true }}");
        assert!(compile(source.as_bytes()).is_err(), "accepted {expr}");
    }
}

#[test]
fn identifiers_retain_leading_zeroes_and_suffixes_are_exact() {
    check_native(r#"
        test "job numbers and document names" {
            assert is_ascii_digits("001273")
            assert not is_ascii_digits("")
            assert not is_ascii_digits("+1")
            assert not is_ascii_digits(" 42")
            assert not is_ascii_digits("４２")
            assert ends_with("report.é", "é")
            assert ends_with("", "")
            assert not ends_with("report.PDF", ".pdf")
            assert not ends_with("report.pdf.tmp", ".pdf")
        }
    "#);
    let p = module("fn digits(value: Text) -> Bool { return is_ascii_digits(value) }");
    let exact = format!(r#""{}""#, "0".repeat(1024));
    assert_eq!(p.evaluate("digits", Some(exact.as_bytes())).unwrap(), "true");
    let over = format!(r#""{}""#, "0".repeat(1025));
    assert!(matches!(p.evaluate("digits", Some(over.as_bytes())), Err(EvalError::Input(_))));
}

#[test]
fn only_whole_seconds_and_exact_utc_timestamps_are_valid() {
    check_native(r#"
        test "fixed-width UTC" {
            assert is_valid_time("00:00:00")
            assert is_valid_time("23:59:59")
            assert not is_valid_time("24:00:00")
            assert not is_valid_time("00:60:00")
            assert not is_valid_time("23:59:60")
            assert not is_valid_time("0:00:00")
            assert not is_valid_time("12:00")
            assert not is_valid_time("12:00:00Z")
            assert not is_valid_time("12:0é00")
            assert not is_valid_time("12:+0:00")
            assert is_valid_timestamp("2028-02-29T23:59:59Z")
            assert not is_valid_timestamp("2027-02-29T23:59:59Z")
            assert not is_valid_timestamp("2028-02-29T23:59:60Z")
            assert not is_valid_timestamp("2028-02-29t00:00:00z")
            assert not is_valid_timestamp("2028-02-29 00:00:00Z")
            assert not is_valid_timestamp("2028-02-29T00:00:00")
            assert not is_valid_timestamp("2028-02-29T00:00:00+00:00")
            assert not is_valid_timestamp("2028-02-29T00:00:00.0Z")
            assert not is_valid_timestamp("2028-02-29T00:00:00Z ")
            assert not is_valid_timestamp("2028-02-2é00:00:00Z")
        }
    "#);
}

#[test]
fn comparison_distinguishes_invalid_input_from_a_closed_window() {
    check_native(r#"
        test "expiry" {
            let start = "2027-12-31T23:59:59Z"
            let end = "2028-01-01T00:00:00Z"
            let invalid = "2027-02-29T00:00:00Z"
            let absent: Option<Bool> = None
            assert timestamp_before(start, end) == Some(true)
            assert timestamp_before(end, start) == Some(false)
            assert timestamp_before(end, end) == Some(false)
            assert timestamp_before(end, "2028-01-01T00:00:01Z") == Some(true)
            assert timestamp_before(invalid, end) == absent
            assert timestamp_before(start, invalid) == absent
            assert timestamp_before("", "") == absent
            assert not recover(timestamp_before("", end), false)
        }
    "#);
}

#[test]
fn validation_names_and_signatures_are_checked_at_compile_time() {
    for (name, call) in [
        ("ends_with", r#"ends_with("a")"#),
        ("is_ascii_digits", "is_ascii_digits(123)"),
        ("is_valid_date", "is_valid_date()"),
        ("is_valid_time", "is_valid_time(false)"),
        ("is_valid_timestamp", r#"is_valid_timestamp("x", "y")"#),
        ("timestamp_before", r#"timestamp_before("x", 1)"#),
    ] {
        let shadow = format!(r#"stane "next" fn {name}() -> Bool {{ return true }}"#);
        assert_eq!(compile(shadow.as_bytes()).unwrap_err().code, "ST110", "{name}");
        let wrong = format!(r#"stane "next" test "invalid call" {{ assert {call} }}"#);
        assert_eq!(compile(wrong.as_bytes()).unwrap_err().code, "ST120", "{call}");
    }
    let unchecked = br#"stane "next" test "invalid use" { assert timestamp_before("x", "y") }"#;
    assert!(compile(unchecked).is_err());
    check_native(r#"
        type Record { is_valid_date: Bool }
        test "field names still work" {
            let record = new Record { is_valid_date: true }
            assert record.is_valid_date
        }
    "#);
}

#[test]
fn a_validation_result_derived_from_sensitive_text_stays_sensitive() {
    for check in [
        "is_valid_date(row.secret)",
        r#"ends_with("name.pdf", row.secret)"#,
        r#"recover(timestamp_before("2028-01-01T00:00:00Z", row.secret), false)"#,
    ] {
        let public = format!(r#"stane "next"
            type Input {{ sensitive secret: Text }}
            type Output {{ valid: Bool }}
            fn prepare(row: Input) -> Output {{ return new Output {{ valid: {check} }} }}
            handoff prepare from Register to Desk"#);
        assert_eq!(compile(public.as_bytes()).unwrap_err().code, "ST341", "{check}");
        let labelled = public.replace("valid: Bool", "sensitive valid: Bool");
        compile(labelled.as_bytes()).unwrap();
    }
}

#[test]
fn both_guards_replay_with_the_same_facts_and_cover_every_outcome() {
    for source in [
        include_bytes!("../examples/validation/booking.stane").as_slice(),
        include_bytes!("../examples/validation/evidence.stane").as_slice(),
    ] {
        let p = compile(source).unwrap();
        assert!(p.guard_diagnostics().is_empty());
        let (coverage, results) = p.guard_coverage_with_results();
        assert_eq!(coverage.len(), 6);
        assert!(coverage.iter().all(|outcome| outcome.passed > 0));
        assert!(results.iter().all(|result| result.failure.is_none()));
        assert_eq!(results, p.scenario_results());
    }
}

#[test]
fn the_first_date_lesson_is_runnable() {
    let guide = include_str!("../docs/guides/validation.md");
    let snippet = guide.split_once("```stane\n").unwrap().1.split_once("\n```").unwrap().0;
    let program = compile(snippet.as_bytes()).unwrap();
    assert_eq!(program.test_count(), 1);
    assert!(program.run_tests()[0].failure.is_none());
}

//! Exercise seed replay, shrinking and CLI exit status end to end.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("stane-generate-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

const REFERENCE: &str = "examples/generated/reference.stane";
const CANDIDATE: &str = "examples/generated/candidate.stane";

#[test]
fn boolean_reviews_cover_every_combination_including_approval() {
    use stane::program::generated::compare;
    let guard = r#"stane "next"
        type Args { complete: Bool, possibleDuplicate: Bool }
        type Facts { open: Bool, queued: Bool }
        enum Reason { AlreadyQueued, Pending }
        guard Review(request: Args) {
            facts register: Facts from InvoiceRegister
            require not queued else Reject(AlreadyQueued)
            require open and complete and not possibleDuplicate and approved else Hold(Pending)
            permit QueueReview on reviewQueue once expires 60s
            audit DecisionRecord
        }"#;
    let compare_same = |s: &str| compare(s.as_bytes(), s.as_bytes(), 37);
    assert_eq!(compare_same(guard).unwrap().cases, 32);
    let eight = guard.replace("open: Bool", "a: Bool, b: Bool, c: Bool, open: Bool");
    assert_eq!(compare_same(&eight).unwrap().cases, 256);
    assert!(compare_same(&eight.replace("open: Bool", "open: Bool, d: Bool")).is_err());
    let changed = guard.replace("not queued", "queued");
    let report = compare(guard.as_bytes(), changed.as_bytes(), 37).unwrap();
    let difference = report.difference.unwrap();
    assert_eq!(difference.expected, "Hold(Pending)");
    assert_eq!(difference.observed, "Reject(AlreadyQueued)");
}

fn generate(reference: &str, candidate: &str, seed: &str, output: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_stane"))
        .args(["generate", reference, candidate, seed])
        .arg(output)
        .output()
        .unwrap()
}

#[test]
fn one_penny_regression_shrinks_and_replays_offline() {
    let scratch = Scratch::new("replay");
    let path = scratch.0.join("failure.stane");
    let first = generate(REFERENCE, CANDIDATE, "37", &path);
    assert_eq!(first.status.code(), Some(1), "{first:?}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
    }
    let log = String::from_utf8_lossy(&first.stdout);
    assert!(log.contains("fields reduced 1"));
    assert!(log.contains("expected Reject(OverCap) | observed Apply(QueueSpend)"));
    assert!(!log.contains("5001"));
    let replay = fs::read_to_string(&path).unwrap();
    let guide = include_str!("../docs/guides/generated-tests.md");
    let snippet = guide.split_once("```stane\n").unwrap().1.split_once("```").unwrap().0;
    assert!(replay.ends_with(snippet));
    assert!(replay.contains("seed 37"));
    assert!(replay.contains("spend: Pence(5001)"));
    // The seed starts both numeric fields at 5001. Only the spend is necessary.
    assert!(replay.contains("reserve: Pence(0)"));
    assert!(replay.contains("expect Reject(OverCap)"));
    let other = scratch.0.join("again.stane");
    let second = generate(REFERENCE, CANDIDATE, "37", &other);
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(replay, fs::read_to_string(&other).unwrap());
    let run = || Command::new(env!("CARGO_BIN_EXE_stane")).arg("scenario").arg(&path).output().unwrap();
    assert_eq!(run().status.code(), Some(1));
    fs::write(&path, replay.replace("at most Pence(5001)", "at most Pence(5000)")).unwrap();
    assert!(run().status.success());
}

#[test]
fn output_must_be_fresh_and_only_a_mismatch_creates_it() {
    let scratch = Scratch::new("creation");
    let output = scratch.0.join("replay.stane");
    let ok = generate(REFERENCE, REFERENCE, "18446744073709551615", &output);
    assert!(ok.status.success(), "{ok:?}");
    assert!(!output.exists());
    for seed in ["", "-1", "+1", "18446744073709551616"] {
        assert_eq!(generate(REFERENCE, CANDIDATE, seed, &output).status.code(), Some(2));
        assert!(!output.exists());
    }
    fs::write(&output, "preserve this file").unwrap();
    assert_eq!(generate(REFERENCE, CANDIDATE, "37", &output).status.code(), Some(2));
    assert_eq!(fs::read_to_string(output).unwrap(), "preserve this file");
}

const INT_GUARD: &str = r#"stane "next"
type Args { delta: Int }
type Facts { ready: Bool }
enum Reason { Limit, Waiting }

guard Check(change: Args) {
    facts desk: Facts from Ledger
    require delta is at least -50 else Reject(Limit)
    require approved and ready else Hold(Waiting)
    permit Queue on localQueue once expires 60s
    audit DecisionRecord
}"#;

#[test]
fn negative_limits_subtraction_and_signed_extremes_use_representable_neighbours() {
    use stane::program::generated::compare;
    for (old, new, witness) in [
        ("delta >= -50", "delta >= -51", "-51"),
        ("delta - 5000 <= 0", "delta - 5001 <= 0", "5001"),
        ("delta >= -9223372036854775808", "delta >= -9223372036854775807", "-9223372036854775808"),
        ("delta < 9223372036854775807", "delta <= 9223372036854775807", "9223372036854775807"),
    ] {
        let baseline = INT_GUARD.replace("delta is at least -50", old);
        let changed = INT_GUARD.replace("delta is at least -50", new);
        let report = compare(baseline.as_bytes(), changed.as_bytes(), 0).unwrap();
        let replay = report.difference.unwrap().replay;
        assert!(replay.contains(&format!("delta: {witness} ")), "{replay}");
    }
}

#[test]
fn bounded_fields_clamp_to_their_domain_and_replayed_reasons_must_match() {
    let source = INT_GUARD
        .replace("type Args { delta: Int }", "type Change = Int within -80..-30\ntype Args { delta: Change }")
        .replace("at least -50", "at least Change(-50)");
    let candidate = source.replace("Reject(Limit)", "Reject(Waiting)");
    let report = stane::program::generated::compare(source.as_bytes(), candidate.as_bytes(), 0).unwrap();
    let replay = report.difference.unwrap().replay;
    assert!(replay.contains("delta: Change(-51)"));
    let program = stane::program::compile(replay.as_bytes()).unwrap();
    let result = &program.scenario_results()[0];
    assert_eq!(result.expected, "Reject(Limit)");
    assert_eq!(result.actual.as_deref(), Some("Reject(Waiting)"));
}

#[test]
fn unrelated_fixtures_and_comments_are_excluded_from_generation_and_replay() {
    let old = INT_GUARD.as_bytes();
    let candidate = INT_GUARD.replace("-50", "-51");
    let annotated = format!(
        r#"{candidate}
// sentinel: 999999
test "sentinel" {{ if true {{ assert false }} }}
scenario "sentinel" {{
    request new Args {{ delta: 999999 }}
    facts new Facts {{ ready: true }}
    approved true
    expect Apply(Queue)
}}"#
    );
    let compare = |new: &str| stane::program::generated::compare(old, new.as_bytes(), 71).unwrap();
    let report = compare(&annotated);
    assert_eq!(report.cases, compare(&candidate).cases);
    let replay = report.difference.unwrap().replay;
    assert!(!replay.contains("sentinel") && !replay.contains("999999"));
    assert_eq!(stane::program::compile(replay.as_bytes()).unwrap().test_count(), 1);
}

#[test]
fn unsupported_inputs_and_faults_cannot_be_reported_as_agreement() {
    use stane::program::{compile, generated::compare};
    for source in [
        include_str!("../examples/guards/screen.stane").to_string(),
        include_str!("../examples/guards/close.stane").to_string(),
        INT_GUARD.replace("ready: Bool", "ready: Bool, a: Bool, b: Bool, c: Bool"),
        INT_GUARD.replace("delta is at least -50", "delta / 0 > 3"),
        INT_GUARD
            .replace("delta is at least -50", "delta > 3 + 6 + 9 + 12 + 15 + 18 + 21 + 24 + 27 + 30 + 33"),
    ] {
        compile(source.as_bytes()).unwrap();
        assert!(compare(source.as_bytes(), source.as_bytes(), 37).is_err());
    }
    for substitution in ["QueueB on localQueue", "Queue on anotherQueue"] {
        let changed = INT_GUARD.replace("Queue on localQueue", substitution);
        assert!(compare(INT_GUARD.as_bytes(), changed.as_bytes(), 37).is_err());
    }
    let scratch = Scratch::new("errors");
    let output = scratch.0.join("failure.stane");
    let sensitive = "examples/guards/screen.stane";
    let result = generate(sensitive, sensitive, "37", &output);
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&result.stderr).contains("100000000"));
    assert!(!output.exists());
}

#[test]
fn invalid_or_too_large_replays_never_reach_disk() {
    let scratch = Scratch::new("limit");
    let output = scratch.0.join("failure.stane");
    let candidate = scratch.0.join("candidate.stane");
    let changed = fs::read_to_string(CANDIDATE).unwrap();
    let pad = " ".repeat(stane::MAX_SOURCE_BYTES - changed.len());
    let large = changed.replacen("guard", &format!("{pad}guard"), 1);
    stane::program::compile(large.as_bytes()).unwrap();
    for source in [large, format!("{changed}\nscenario \"bad\" {{}}")] {
        fs::write(&candidate, source).unwrap();
        let result = generate(REFERENCE, candidate.to_str().unwrap(), "37", &output);
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(!output.exists());
    }
}

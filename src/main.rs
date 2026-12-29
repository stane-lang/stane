//! Check source, preview a policy or run a workflow against a local test tool.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use stane::{check_source, program, workflow, Source, MAX_SOURCE_BYTES};

const USAGE: &str = "Usage: stane check FILE [FILE ...]\n       stane lock FILE\n       stane task FILE\n       stane lint [--deny-warnings] FILE [FILE ...]\n       stane coverage FILE [FILE ...]\n       stane audit-guards ENTRY.stane [ENTRY.stane ...]\n       stane inspect [--sensitive] FILE\n       stane trace MODULE ENTRY [INPUT_FILE]\n       stane fmt [--check] FILE\n       stane diagnostics FILE\n       stane syntax FILE [FILE ...]\n       stane test [FILE_OR_DIR ...]\n       stane generate REFERENCE.stane CANDIDATE.stane SEED OUTPUT.stane\n       stane scenario FILE_OR_DIR [...]\n       stane serve [--config FILE]\n       stane server <check|doctor|openapi|mcp ROUTE|connector ROUTE> [--config FILE]\n       stane eval MODULE ENTRY [INPUT_FILE]\n       stane preview FILE PRINCIPAL OPERATION DESTINATION REFERENCE CATEGORY REVIEW\n       stane init-demo WORKFLOW POLICY NEW_DIR\n       stane init-tools MODULE POLICY APPROVALS NEW_DIR\n       stane run MODULE DIR WORKFLOW INPUT_FILE\n       stane run WORKFLOW DIR REFERENCE \"BRIEF\"";

fn generate(args: impl Iterator<Item = std::ffi::OsString>) -> Result<ExitCode, &'static str> {
    use std::io::Write;
    let paths: Vec<_> = args.map(PathBuf::from).collect();
    let [reference, candidate, seed, output] = paths.as_slice() else {
        return Err("usage: stane generate REFERENCE.stane CANDIDATE.stane SEED OUTPUT.stane");
    };
    let seed = seed.to_str().filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| s.parse::<u64>().ok()).ok_or("expected an unsigned 64-bit decimal seed")?;
    if output.extension().is_none_or(|ext| ext != "stane")
        || !matches!(output.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound)
    {
        return Err("use a new .stane path for the reduced replay");
    }
    let read = |path: &Path| {
        if !path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            return Err("expected a regular guard file");
        }
        read_source(path).map_err(|_| "cannot read guard file")
    };
    let report = program::generated::compare(&read(reference)?, &read(candidate)?, seed)?;
    let Some(change) = report.difference else {
        println!("seed {seed} | {} cases | no decision change in sampled cases", report.cases);
        return Ok(ExitCode::SUCCESS);
    };
    // A replay includes candidate declarations. Create it for the author only.
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(output).map_err(|_| "cannot create new replay file")?;
    if file.write_all(change.replay.as_bytes()).and_then(|_| file.sync_all()).is_err() {
        drop(file);
        let _ = std::fs::remove_file(output);
        return Err("cannot write replay file");
    }
    println!("seed {seed} | cases {} | fields reduced {} | expected {} | observed {} | replay saved",
        report.cases, change.reductions, change.expected, change.observed);
    Ok(ExitCode::from(1))
}

fn read_source(path: &Path) -> io::Result<Vec<u8>> {
    let mut source = Vec::new();
    File::open(path)?
        .take((MAX_SOURCE_BYTES + 1) as u64)
        .read_to_end(&mut source)?;
    Ok(source)
}

fn load(path: &Path) -> Result<Source, ExitCode> {
    let name = path.display();
    let bytes = read_source(path).map_err(|err| {
        eprintln!("{name}: cannot read source: {err}");
        ExitCode::from(2)
    })?;
    let problem = |message: String| {
        eprintln!("{message}");
        ExitCode::from(2)
    };
    if stane::application::is_entry(&bytes) {
        return stane::application::load(path).map(Box::new).map(Source::Application).map_err(problem);
    }
    if stane::tasks::is_task(&bytes) {
        return stane::tasks::load(path).map(Source::Task).map_err(problem);
    }
    let checked = check_source(&bytes);
    if matches!(&checked, Err(e) if e.code == "ST140") {
        return module(path).map(Source::Program);
    }
    checked.map_err(|err| {
        let (line, column) = err.line_column(&bytes);
        eprintln!("{name}:{line}:{column}: {} {}", err.code, err.message);
        ExitCode::from(2)
    })
}

fn preview(args: impl Iterator<Item = std::ffi::OsString>) -> ExitCode {
    let args: Vec<_> = args.collect();
    let policy = match load(Path::new(&args[0])) {
        Ok(Source::Policy(policy)) => policy,
        Ok(Source::Contract | Source::Workflow(_) | Source::Task(_) | Source::Program(_) | Source::Application(_)) => {
            eprintln!("Expected a standalone Stane policy.");
            return ExitCode::from(2);
        }
        Err(code) => return code,
    };
    let Some(fields) = args[1..].iter().map(|value| value.to_str()).collect::<Option<Vec<_>>>() else {
        eprintln!("Preview arguments must be UTF-8.");
        return ExitCode::from(2);
    };
    if fields.iter().any(|s| s.is_empty() || s.contains(char::is_whitespace)) {
        eprintln!("Each preview field must be a single value.");
        return ExitCode::from(2);
    }
    let request = fields[1..5].join(" ");
    match policy.preview(fields[0], request.as_bytes(), fields[5]) {
        Ok(()) => {
            println!("MATCH {} revision {} | preview only, no grant or dispatch", policy.name, policy.revision);
            ExitCode::SUCCESS
        }
        Err(reason) => {
            println!("DENY {reason:?} | preview only, no dispatch");
            ExitCode::from(3)
        }
    }
}

fn diagnostic(path: &Path, bytes: &[u8], error: &stane::Diagnostic) {
    let (line, column) = error.line_column(bytes);
    eprintln!("{}:{line}:{column}: {} {}", path.display(), error.code, error.message);
}

fn module(path: &Path) -> Result<program::Program, ExitCode> {
    program::load(path).map_err(|message| {
        eprintln!("{message}");
        ExitCode::from(2)
    })
}

// Compare only the requested entry points. A library check has no action.
fn guard_checks(paths: impl Iterator<Item = PathBuf>, coverage: bool, strict: bool) -> ExitCode {
    let mut failed = false;
    for path in paths {
        let compiled = match module(&path) {
            Ok(p) => p,
            Err(code) => return code,
        };
        if compiled.guard().is_none() {
            eprintln!("{}: expected an application guard", path.display());
            return ExitCode::from(2);
        }
        if coverage {
            let (rows, tests) = compiled.guard_coverage_with_results();
            for row in rows {
                let pos = row.location;
                println!("{}:{}:{}: {} expected={} passed={}",
                    pos.path.display(), pos.line, pos.column, row.outcome, row.expected, row.passed);
                failed |= row.passed == 0;
            }
            for test in tests {
                if let Some(fault) = test.failure {
                    eprintln!("{}: {} scenario failed", path.display(), fault.code);
                    failed = true;
                }
            }
        } else {
            for warning in compiled.guard_diagnostics() {
                let pos = warning.location;
                println!("{}:{}:{}: {} {}", pos.path.display(), pos.line, pos.column,
                         warning.code, warning.message);
                if let Some(other) = warning.related {
                    println!("  see {}:{}:{}", other.path.display(), other.line, other.column);
                }
                failed |= strict;
            }
        }
    }
    if failed { ExitCode::from(1) } else { ExitCode::SUCCESS }
}

fn audit_guards(paths: impl Iterator<Item = PathBuf>) -> ExitCode {
    let mut entries = BTreeSet::new();
    for path in paths {
        // Preserve the loader's regular-file rule before resolving aliases.
        if path.extension().is_none_or(|ext| ext != "stane")
            || !path.symlink_metadata().is_ok_and(|m| m.is_file())
        {
            eprintln!("{}: expected a regular .stane entry file", path.display());
            return ExitCode::from(2);
        }
        match path.canonicalize() {
            Ok(entry) => { entries.insert(entry); }
            Err(err) => {
                eprintln!("{}: cannot resolve entry: {err}", path.display());
                return ExitCode::from(2);
            }
        }
    }

    let root = env::current_dir().and_then(|dir| dir.canonicalize()).ok();
    let mut actions = BTreeMap::new();
    for entry in entries {
        let path = root.as_ref().and_then(|dir| entry.strip_prefix(dir).ok()).unwrap_or(&entry);
        let compiled = match module(path) {
            Ok(p) => p,
            Err(code) => return code,
        };
        let Some(guard) = compiled.guard() else {
            eprintln!("{}: expected an application guard", path.display());
            return ExitCode::from(2);
        };
        actions.entry((guard.destination.clone(), guard.operation.clone()))
            .or_insert_with(Vec::new)
            .push(format!("{} | guard {} from {}", path.display(), guard.name, guard.register));
    }

    // Report only after every entry and dependency lock has been checked.
    let mut overlap = false;
    for ((destination, operation), guards) in actions {
        if guards.len() < 2 { continue; }
        overlap = true;
        println!("REVIEW REQUIRED | {} guards target {operation} on {destination}", guards.len());
        for location in guards {
            println!("  {location}");
        }
    }
    if overlap { return ExitCode::from(1); }
    println!("No overlapping actions in the selected guards.");
    ExitCode::SUCCESS
}

fn evaluate(args: impl Iterator<Item = std::ffi::OsString>, trace: bool) -> ExitCode {
    let values: Vec<_> = args.collect();
    let path = Path::new(&values[0]);
    let Some(entry) = values[1].to_str() else {
        eprintln!("Entry name must be valid UTF-8.");
        return ExitCode::from(2);
    };
    let program = match module(path) {
        Ok(x) => x,
        Err(code) => return code,
    };
    let file = values.get(2).map(Path::new);
    let input = match file.map(read_source).transpose() {
        Ok(data) => data,
        Err(err) => {
            eprintln!("Could not read input: {err}");
            return ExitCode::from(2);
        }
    };
    let outcome = if trace {
        program.trace_html(entry, input.as_deref())
    } else {
        program.evaluate(entry, input.as_deref())
    };
    match outcome {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(program::EvalError::Program(d)) => {
            eprintln!("{}", program.diagnostic(&d));
            ExitCode::from(2)
        }
        Err(program::EvalError::Input(d)) => {
            diagnostic(file.unwrap_or(path), input.as_deref().unwrap_or_default(), &d);
            ExitCode::from(2)
        }
    }
}

fn test_files(paths: Vec<PathBuf>) -> io::Result<Vec<PathBuf>> {
    let roots = if paths.is_empty() {
        vec![PathBuf::from(if Path::new("decisions").is_dir() { "decisions" } else { "." })]
    } else {
        paths
    };
    let mut files = Vec::new();
    for path in roots {
        if path.is_dir() {
            for entry in std::fs::read_dir(path)? {
                let entry = entry?;
                if entry.file_type()?.is_file() && entry.path().extension().is_some_and(|e| e == "stane")
                    && !program::is_library(&entry.path())
                {
                    files.push(entry.path());
                }
            }
        } else {
            files.push(path);
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn run_tests(paths: Vec<PathBuf>, scenarios: bool) -> ExitCode {
    let paths = match test_files(paths) {
        Ok(paths) => paths,
        Err(err) => {
            eprintln!("Cannot discover Stane tests: {err}");
            return ExitCode::from(2);
        }
    };
    let (mut passed, mut failed, mut invalid) = (0, 0, false);
    for path in paths {
        // An application scenario observes only the recorded task and its
        // checked decision. It cannot install a guard or contact a writer.
        let bytes = read_source(&path).unwrap_or_default();
        if stane::application::is_entry(&bytes) {
            let Ok(Source::Application(app)) = load(&path) else {
                invalid = true;
                continue;
            };
            for result in app.scenarios() {
                let actual = result.actual.unwrap_or_else(|error| error);
                let ok = actual == result.expected;
                if ok { passed += 1; } else { failed += 1; }
                let label = if ok { "ok" } else { "FAIL" };
                println!("{label} {} | {} expected {} observed {actual}", path.display(),
                         result.name, result.expected);
            }
            continue;
        }
        let task;
        let program;
        let compiled = if stane::tasks::is_task(&bytes) {
            let Ok(Source::Task(t)) = load(&path) else { invalid = true; continue };
            task = t;
            task.program()
        } else if let Ok(p) = module(&path) {
            program = p;
            &program
        } else {
            invalid = true;
            continue;
        };
        let results = if scenarios { compiled.run_scenarios() } else { compiled.run_tests() };
        for result in results {
            match result.failure {
                Some(d) => {
                    failed += 1;
                    println!("FAIL {} | {}", path.display(), result.name);
                    eprintln!("{}", compiled.diagnostic(&d));
                }
                None => {
                    passed += 1;
                    println!("ok {} | {}", path.display(), result.name);
                }
            }
        }
    }
    let kind = if scenarios { "scenarios" } else { "tests" };
    println!("Stane {kind}: {passed} passed, {failed} failed");
    if passed + failed == 0 {
        eprintln!("No native Stane {kind} found.");
        invalid = true;
    }
    if invalid { ExitCode::from(2) } else if failed > 0 { ExitCode::from(1) } else { ExitCode::SUCCESS }
}

// Keep the offline CLI dependency-free. Look for the explicitly installed
// companion beside this executable, never in the caller's project or on PATH.
fn server(args: impl Iterator<Item = std::ffi::OsString>) -> ExitCode {
    let Ok(exe) = env::current_exe() else {
        eprintln!("Cannot locate the Stane installation.");
        return ExitCode::from(2);
    };
    let sibling = exe.with_file_name(format!("stane-server{}", env::consts::EXE_SUFFIX));
    let mut command = std::process::Command::new(&sibling);
    command.args(args);
    #[cfg(unix)]
    let error = {
        use std::os::unix::process::CommandExt;
        command.exec()
    };
    #[cfg(not(unix))]
    let error = match command.status() {
        Ok(status) => return ExitCode::from(status.code().unwrap_or(1) as u8),
        Err(err) => err,
    };
    eprintln!("Cannot start {}: {error}", sibling.display());
    eprintln!("This command needs a separately installed stane-server companion beside the CLI.");
    ExitCode::from(2)
}

const PACKAGE_USAGE: &str = "       stane package inspect ENTRY\n       stane package pin ENTRY NEW_PIN\n       stane package verify ENTRY PIN\n       stane package install ENTRY PIN NEW_DIR";

fn package(mut args: impl Iterator<Item = std::ffi::OsString>) -> ExitCode {
    let mode = args.next();
    let paths = args.map(PathBuf::from).collect::<Vec<_>>();
    let result = match (mode.as_deref().and_then(|s| s.to_str()), paths.as_slice()) {
        (Some("inspect"), [entry]) => program::package::inspect(entry),
        (Some("pin"), [entry, pin]) => program::package::pin(entry, pin),
        (Some("verify"), [entry, pin]) => program::package::verify(entry, pin),
        (Some("install"), [entry, pin, dir]) => program::package::install(entry, pin, dir),
        _ => {
            eprintln!("{PACKAGE_USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(report) => { print!("{report}"); ExitCode::SUCCESS }
        Err(message) => { eprintln!("{message}"); ExitCode::from(2) }
    }
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    match command.as_deref().and_then(|s| s.to_str()) {
        Some("--version" | "-V") if args.len() == 0 => {
            println!("stane {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some("--help" | "-h") => {
            println!("stane {} (-V, --version)", env!("CARGO_PKG_VERSION"));
            println!("{USAGE}\nCheck, eval and test never dispatch tools. Managed runs use a local test directory.");
            println!("{PACKAGE_USAGE}");
            return ExitCode::SUCCESS;
        }
        Some(mode @ ("lint" | "coverage")) => {
            let mut paths = args.map(PathBuf::from).peekable();
            let strict = mode == "lint" && paths.peek().is_some_and(|v| v == Path::new("--deny-warnings"));
            if strict { paths.next(); }
            if paths.peek().is_none() { eprintln!("{USAGE}"); return ExitCode::from(2); }
            return guard_checks(paths, mode == "coverage", strict);
        }
        Some("audit-guards") if args.len() > 0 => return audit_guards(args.map(PathBuf::from)),
        Some("generate") => return generate(args).unwrap_or_else(|message| {
            eprintln!("{message}");
            ExitCode::from(2)
        }),
        Some("trace") if (2..=3).contains(&args.len()) => return evaluate(args, true),
        Some("inspect") if (1..=2).contains(&args.len()) => {
            let labels = args.len() == 2;
            if labels && args.next().as_deref() != Some(std::ffi::OsStr::new("--sensitive")) {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
            return match module(Path::new(&args.next().unwrap())) {
                Ok(p) => {
                    if labels {
                        let handling = if p.guard().is_some() { "single-check" }
                            else if p.handoff().is_some() { "handoff" }
                            else { "label" };
                        // Only compiler-checked identifiers appear in this JSON.
                        let fields = p.sensitive_fields().map(|(record, field)| format!(
                            r#"{{"record":"{record}","field":"{field}","sensitive":true,"handling":"{handling}"}}"#
                        )).collect::<Vec<_>>();
                        println!("[{}]", fields.join(","));
                    } else {
                        print!("{}", p.inspect());
                    }
                    ExitCode::SUCCESS
                }
                Err(code) => code,
            };
        }
        Some("diagnostics") if args.len() == 1 => {
            return match stane::editor::diagnostics(Path::new(&args.next().unwrap())) {
                Ok(()) => ExitCode::SUCCESS,
                Err(json) => { println!("{json}"); ExitCode::from(2) }
            };
        }
        Some("fmt") if (1..=2).contains(&args.len()) => {
            let check = args.len() == 2;
            if check && args.next().unwrap() != "--check" {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
            let file = args.next().unwrap();
            let result = read_source(Path::new(&file)).map_err(|e| e.to_string()).and_then(|bytes| {
                let formatted = stane::editor::format(&bytes)?;
                if !check { print!("{formatted}"); }
                Ok(!check || bytes == formatted.as_bytes())
            });
            return match result {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => { eprintln!("Formatting changes needed"); ExitCode::from(1) }
                Err(e) => { eprintln!("{e}"); ExitCode::from(2) }
            };
        }
        Some("task") if args.len() == 1 => {
            return match stane::tasks::run_file(Path::new(&args.next().unwrap())) {
                Ok(result) => {
                    println!("{result}");
                    ExitCode::SUCCESS
                }
                Err(message) => {
                    eprintln!("{message}");
                    ExitCode::from(2)
                }
            };
        }
        Some("package") => return package(args),
        Some("lock") if args.len() == 1 => {
            let path = args.next().unwrap();
            let path = Path::new(&path);
            let result = if read_source(path).is_ok_and(|bytes| stane::tasks::is_task(&bytes)) {
                stane::tasks::lock(path)
            } else {
                program::lock(path)
            };
            return match result {
                Ok(file) => {
                    println!("Locked {}", file.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(2)
                }
            };
        }
        Some("serve") => return server(std::iter::once("serve".into()).chain(args)),
        Some("server") => return server(args),
        Some("test") => return run_tests(args.map(PathBuf::from).collect(), false),
        Some("scenario") if args.len() > 0 => return run_tests(args.map(PathBuf::from).collect(), true),
        Some("eval") if (2..=3).contains(&args.len()) => return evaluate(args, false),
        Some("run") if args.len() == 3 => return evaluate(args, false),
        Some("init-demo") if args.len() == 3 => {
            let paths: Vec<_> = args.map(std::path::PathBuf::from).collect();
            return match workflow::init_lab(&paths[0], &paths[1], &paths[2]) {
                Ok(()) => {
                    println!("Created synthetic workspace {} with two single-use grants.", paths[2].display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Could not initialise lab: {e}");
                    ExitCode::from(2)
                }
            };
        }
        Some("init-tools") if args.len() == 4 => {
            let paths: Vec<_> = args.map(std::path::PathBuf::from).collect();
            return match program::init_tools(&paths[0], &paths[1], &paths[2], &paths[3]) {
                Ok(()) => {
                    println!("Provisioned typed tools in {}", paths[3].display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Could not initialise tools: {e}");
                    ExitCode::from(2)
                }
            };
        }
        Some("run") if args.len() == 4 => {
            let values: Vec<_> = args.collect();
            let module = Path::new(&values[0]);
            match load(module) {
                Ok(Source::Program(_)) => {
                    let Some(entry) = values[2].to_str() else {
                        eprintln!("Workflow name must be valid UTF-8.");
                        return ExitCode::from(2);
                    };
                    return match program::run(module, Path::new(&values[1]), entry, Path::new(&values[3])) {
                        Ok(report) => {
                            println!("{report}");
                            if report.created() { ExitCode::SUCCESS } else { ExitCode::from(3) }
                        }
                        Err(e) => {
                            eprintln!("Program failed: {e}");
                            ExitCode::from(2)
                        }
                    };
                }
                Ok(Source::Workflow(_)) => {}
                Ok(_) => {
                    eprintln!("Expected an executable program or workflow.");
                    return ExitCode::from(2);
                }
                Err(code) => return code,
            }
            let (Some(id), Some(brief)) = (values[2].to_str(), values[3].to_str()) else {
                eprintln!("Reference and brief must be valid UTF-8.");
                return ExitCode::from(2);
            };
            return match workflow::run_lab(
                Path::new(&values[0]), Path::new(&values[1]), id, brief, &mut workflow::LocalAgents,
            ) {
                Ok(report) => {
                    println!("{report}");
                    if report.created() { ExitCode::SUCCESS } else { ExitCode::from(3) }
                }
                Err(e) => {
                    eprintln!("Workflow failed: {e}");
                    ExitCode::from(2)
                }
            };
        }
        Some("preview") if args.len() == 7 => return preview(args),
        Some("syntax" | "check") if args.len() > 0 => {}
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    }

    let mut status = ExitCode::SUCCESS;
    for path in args {
        let path = Path::new(&path);
        let name = path.display();
        match load(path) {
            Ok(Source::Contract) => println!("{name}: syntax OK (Stane 0.1)"),
            Ok(Source::Policy(policy)) => println!(
                "{name}: syntax OK (Stane next policy {} revision {})",
                policy.name, policy.revision
            ),
            Ok(Source::Application(app)) => {
                let guard = app.guard();
                let route = if let Some(handoff) = app.handoff() {
                    format!("{} -> {} -> {} -> {} on {}", app.task().name(), handoff.function,
                        guard.name, guard.operation, guard.destination)
                } else {
                    format!("{} -> {} -> {}", app.task().name(), guard.name, guard.operation)
                };
                println!("{name}: application {} | {route} | {} scenarios", app.name(), app.scenario_count());
            }
            Ok(Source::Task(t)) => println!(
                "{name}: syntax OK (Stane next task {}, {} calls)", t.name(), t.call_count()
            ),
            Ok(Source::Program(p)) => println!(
                "{name}: syntax OK (Stane next program, {} workflows, {} tests)", p.workflows().count(), p.test_count()
            ),
            Ok(Source::Workflow(flow)) => println!("{name}: syntax OK (Stane next workflow {})", flow.name()),
            Err(code) => status = code,
        }
    }
    status
}

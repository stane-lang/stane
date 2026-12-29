//! Link a typed task, an optional checked handoff and a guard. There is no writer,
//! principal, fact provider, or credential in an application source file.
mod check;
mod scenarios;

use super::{modules, tasks, Data, Guard, Handoff, Program, Schema, Type};
use crate::Diagnostic;
use std::path::Path;
pub use scenarios::Observation;

pub struct Application {
    plan: check::Plan,
    task: tasks::Task,
    handoff: Option<Program>,
    policy: Program,
    archive: Vec<u8>,
    tests: Vec<scenarios::Case>,
}

// Task mocks and program sources can contain values outside the public proposal.
impl std::fmt::Debug for Application {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Application").field("plan", &self.plan).finish_non_exhaustive()
    }
}

/// Independently configured by the host. The receiver is the guard receiving
/// the handoff, the destination is the writer named by the guard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route<'a> {
    pub source: &'a str,
    pub function: &'a str,
    pub receiver: &'a str,
    pub operation: &'a str,
    pub destination: &'a str,
}

pub fn is_entry(bytes: &[u8]) -> bool {
    crate::source_tokens(bytes, true).is_ok_and(|t| t.get(2).is_some_and(|v| v.text == "application"))
}

// The plan parser must see a complete entry and no trailing operations.
// Native scenarios, if present, occur only after the outer closing brace.
fn split(source: &[u8]) -> Result<(check::Plan, usize), Diagnostic> {
    let tokens = crate::source_tokens(source, true)?;
    let mut depth = 0usize;
    let mut end = source.len();
    for t in tokens {
        match t.text {
            "{" => depth += 1,
            "}" if depth > 0 => {
                depth -= 1;
                if depth == 0 { end = t.end; break; }
            }
            _ => {}
        }
    }
    Ok((check::parse(&source[..end])?, end))
}

pub(crate) fn check_entry(bytes: &[u8]) -> Result<(), Diagnostic> {
    split(bytes).map(|_| ())
}

fn locate(path: &Path, source: &[u8], d: Diagnostic) -> String {
    let (line, col) = d.line_column(source);
    format!("{}:{line}:{col}: {} {}", path.display(), d.code, d.message)
}

fn args_shape(schema: &Schema, expected: &Schema) -> bool {
    matches!((schema, expected),
        (Schema::Record { name, fields }, Schema::Record { fields: required, .. })
        if name.rsplit("::").next() == Some("Args") && fields == required)
}

/// Each referenced file is a sibling entry with its own dependency graph.
/// Preserve the exact guard bytes for comparison with an installed policy.
pub fn load(path: &Path) -> Result<Application, String> {
    let source = modules::regular(path, crate::MAX_SOURCE_BYTES)?;
    load_buffer(path, &source)
}

/// Check an unsaved entry against its saved siblings and locks.
pub fn load_buffer(path: &Path, source: &[u8]) -> Result<Application, String> {
    let diagnostic = |d| locate(path, source, d);
    let (plan, end) = split(source).map_err(&diagnostic)?;
    let task = tasks::load(&path.with_file_name(&plan.task_file))?;
    let archive = modules::archive(&path.with_file_name(&plan.guard_file))?;
    let policy = modules::compile_archive(&archive)?;
    let guard = policy.guard().ok_or("ST406 expected an application guard")?;
    if task.name() != plan.task || guard.name != plan.guard || guard.operation != plan.operation {
        return Err("ST406 task, guard or allowed operation does not match its declaration".into());
    }
    if guard.screening.is_some() || policy.sensitive_fields().next().is_some() {
        return Err("ST190 use the dedicated single-check writer for a sensitive guard".into());
    }
    let args = policy.schema(&Type::Record("Args".into()));
    let output = task.output_schema();
    let (result, stops) = match &output {
        Schema::Tagged { name, variants } if name == "Result" => {
            match (variants.get("Ok"), variants.get("Err")) {
                (Some(Some(ok)), Some(Some(Schema::Enum { variants, .. }))) => (ok, variants.as_slice()),
                _ => return Err("ST120 expected Result<record, unit enum>".into()),
            }
        }
        direct => (direct, &[][..]),
    };
    let handoff = if let Some(binding) = &plan.handoff {
        let program = modules::load(&path.with_file_name(&binding.file))?;
        let issue = |code, message: &str| diagnostic(Diagnostic::new(
            code, binding.at, binding.at + binding.function.len(), message,
        ));
        let route = program.handoff().ok_or_else(|| issue("ST340", "expected a checked handoff"))?;
        if route.function != binding.function || route.source != task.name()
            || route.destination != guard.name || binding.destination != guard.destination {
            return Err(issue("ST342", "handoff or protected destination does not match the application route"));
        }
        // Handoffs already reject nested labels hidden under public fields.
        // A regular guard and permit can only carry a fully public projection.
        if !route.public_output() {
            return Err(issue("ST341", "a guard may receive only public handoff fields"));
        }
        let (input, proposal) = program.handoff_signature().expect("checked handoff");
        if *result != input || proposal != args {
            return Err(issue("ST120", "handoff must accept the task result record and return the guard's Args"));
        }
        Some(program)
    } else {
        if !args_shape(result, &args) {
            return Err("ST120 task must produce matching Args or Result<Args, unit enum>".into());
        }
        None
    };
    plan.check_fields(|key| policy.types["Args"].get(key) == Some(&Type::Bool))
        .map_err(&diagnostic)?;
    let tests = scenarios::parse(source, end, &policy, stops).map_err(diagnostic)?;
    if !tests.is_empty() && !task.has_mock() {
        return Err("ST330 application scenarios require a recorded task mock".into());
    }
    Ok(Application { plan, task, handoff, policy, archive, tests })
}

impl Application {
    pub fn name(&self) -> &str { &self.plan.name }
    pub fn guard(&self) -> &Guard { self.policy.guard().expect("checked guard") }
    pub fn guard_archive(&self) -> &[u8] { &self.archive }
    pub fn task(&self) -> &tasks::Task { &self.task }
    pub fn handoff(&self) -> Option<&Handoff> {
        self.handoff.as_ref().and_then(Program::handoff)
    }
    /// Handoffs are standalone, so their complete archive is the one frozen
    /// source. Compare this with the reviewed copy to pin the labels and code.
    pub fn handoff_archive(&self) -> Option<&[u8]> {
        Some(self.handoff.as_ref()?.sources.0.first()?.1.as_ref())
    }

    /// Direct task-to-guard application. A handoff requires propose_on.
    pub fn propose(&self, input: &[u8], adapter: &mut (impl tasks::Adapter + ?Sized),
                   current: impl Fn() -> bool) -> Result<Proposal<'_>, String> {
        if self.handoff.is_some() {
            return Err("ST342 supply an independently approved handoff route".into());
        }
        self.run(input, adapter, current)
    }

    /// Check the approved route before even consulting the adapter. Don't
    /// derive this approval from the application being checked or its data.
    /// Names alone don't identify a revision. Also verify the reviewed code
    /// and the writer's installed guard before allowing a live operation.
    pub fn propose_on(&self, approved: Route<'_>, input: &[u8], adapter: &mut (impl tasks::Adapter + ?Sized),
                      current: impl Fn() -> bool) -> Result<Proposal<'_>, String> {
        let declared = self.handoff().map(|h| Route {
            source: &h.source, function: &h.function, receiver: &h.destination,
            operation: &self.guard().operation, destination: &self.guard().destination,
        });
        if declared != Some(approved) {
            return Err("ST342 application does not match the approved route".into());
        }
        let proposal = self.run(input, adapter, &current)?;
        if !current() {
            return Err("ST330 withdrawn before publishing the handoff".into());
        }
        Ok(proposal)
    }

    // Check revocation before and after each call. On an interrupted call
    // the host must reconcile its attempt.
    fn run(&self, input: &[u8], adapter: &mut (impl tasks::Adapter + ?Sized),
           current: impl Fn() -> bool) -> Result<Proposal<'_>, String> {
        let mut owner = self.task.input_owner();
        owner.set(input)?;
        let result = owner.run_checked(adapter, current);
        if owner.unresolved() { return Err("ST330 unresolved agent call, reconcile before retry".into()); }
        self.bind(&result?)
    }

    pub fn propose_mock(&self) -> Result<Proposal<'_>, String> {
        self.bind(&self.task.run_mock()?)
    }

    fn bind(&self, output: &str) -> Result<Proposal<'_>, String> {
        let value = match self.task.result_data(output)? {
            Data::Tagged(tag, Some(payload)) if tag == "Ok" => Ok(*payload),
            Data::Tagged(tag, Some(payload)) if tag == "Err" => {
                let Data::Variant(stop) = *payload else { return Err("ST320 bad stop reason".into()) };
                Err(stop)
            }
            data @ Data::Record(_) => Ok(data),
            _ => return Err("ST320 bad task result".into()),
        };
        let value = match (value, &self.handoff) {
            (Ok(record), Some(program)) => {
                let binding = self.plan.handoff.as_ref().expect("linked handoff");
                let delivery = program.handoff_data(&binding.function, self.task.name(), &self.guard().name, record)
                    .map_err(|_| "ST407 handoff evaluation failed")?;
                Ok(delivery.into_public_data().ok_or("ST341 a guard requires public handoff fields")?)
            }
            (other, _) => other,
        };
        Ok(Proposal { app: self, value })
    }
}

/// This data has no authority. The trusted host supplies evidence separately.
pub struct Proposal<'a> {
    app: &'a Application,
    value: Result<Data, String>,
}

#[must_use = "a planned action still requires the independent writer"]
pub enum Outcome<'a> {
    Apply(Permit<'a>),
    Hold(String),
    Reject(String),
    Stopped(String),
    Cancelled,
}

/// A one-use instruction to the host, never a destination credential.
/// Private fields and a consuming callback prevent changing the arguments
/// between evaluation and dispatch. Only a writer can commit a real effect.
#[must_use]
pub struct Permit<'a> {
    guard: &'a Guard,
    args: Data,
}

impl Permit<'_> {
    pub fn perform<T>(self, write: impl FnOnce(&Guard, Data) -> T) -> T {
        write(self.guard, self.args)
    }
}

impl<'a> Proposal<'a> {
    pub fn args(&self) -> Option<&Data> { self.value.as_ref().ok() }

    pub fn evaluate(self, facts: Data, approved: bool) -> Result<Outcome<'a>, String> {
        let args = match self.value {
            Ok(args) => args,
            Err(reason) => return Ok(Outcome::Stopped(reason)),
        };
        let input = Data::Record([
            ("args".into(), args.clone()), ("facts".into(), facts),
            ("approved".into(), Data::Bool(approved)),
        ].into());
        let guard = self.app.guard();
        let result = self.app.policy.evaluate_data(&guard.name, input)
            .map_err(|_| "ST407 invalid evidence or failed guard evaluation")?;
        let Data::Tagged(kind, Some(payload)) = result else { return Err("ST407 invalid decision".into()) };
        let Data::Variant(case) = *payload else { return Err("ST407 invalid case".into()) };
        match kind.as_str() {
            "Reject" => Ok(Outcome::Reject(case)),
            "Hold" => Ok(Outcome::Hold(case)),
            "Apply" if case == guard.operation => {
                let perform = self.app.plan.should_perform(|key| {
                    let Data::Record(fields) = &args else { return None };
                    match fields.get(key)? { Data::Bool(flag) => Some(*flag), _ => None }
                }).ok_or("ST407 invalid action condition")?;
                if !perform { return Ok(Outcome::Cancelled); }
                if !approved { return Ok(Outcome::Hold("ApprovalMissing".into())); }
                Ok(Outcome::Apply(Permit { guard, args }))
            }
            _ => Err("ST407 invalid operation".into()),
        }
    }
}

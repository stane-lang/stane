//! Closed, typed plans of agent calls. Stane controls the routing and limits.
//! Only the embedding host can bind an adapter. The CLI uses recorded replies.
use super::compiler::{error, Check, Cursor};
use super::{Engine, Program, Schema, Type, Value};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub mod authority;
mod app_io;
mod input;
mod parallel;
mod parser;
pub use app_io::{is_task, load, load_buffer, lock};
pub use input::{InputLoan, TaskInput};
pub use parallel::Reader;
pub use parser::compile;

#[derive(Debug)]
struct Ask {
    agent: String,
    input: Type,
    reply: Type,
}

#[derive(Debug)]
enum Action {
    Ask(Ask),
    Parallel(Box<[Ask; 2]>),
    Delegate { child: Box<Plan>, project: Option<String> },
}

#[derive(Debug)]
struct Step {
    action: Action,
    guard: Option<String>,
    at: usize,
}

#[derive(Debug, Clone, Copy)]
struct Budget {
    calls: usize,
    input: usize,
    output: usize,
}

impl Budget {
    // Reserve the entire grant up front. A terminated child cannot make its
    // unused capacity available to another recipient.
    fn reserve(&mut self, grant: Self) -> Result<(), String> {
        *self = Self {
            calls: self.calls.checked_sub(grant.calls).ok_or("ST310 task calls exhausted")?,
            input: self.input.checked_sub(grant.input).ok_or("ST310 task input exhausted")?,
            output: self.output.checked_sub(grant.output).ok_or("ST310 task output exhausted")?,
        };
        Ok(())
    }
}

#[derive(Debug)]
struct Fixture {
    input: Vec<u8>,
    agents: Vec<String>,
    replies: Vec<Vec<u8>>,
}

/// An immutable plan. Only the compiler can construct one.
#[derive(Debug)]
pub struct Task {
    program: Program,
    root: Plan,
    fixture: Option<Fixture>,
}

// Every child declaration belongs to exactly one parent. Only the root can
// become a Task or receive an input owner, adapter or mock from the host.
#[derive(Debug)]
struct Plan {
    name: String,
    input: Type,
    output: Type,
    body: Body,
    budget: Budget,
}

/// A branch always ends the current sequence. No values, permissions or
/// remaining budgets can accidentally cross from one arm into its sibling.
#[derive(Debug)]
struct Body {
    steps: Vec<Step>,
    tail: Tail,
    max_calls: usize,
}

#[derive(Debug)]
enum Tail {
    Return(String),
    If { condition: Option<String>, yes: Box<Body>, no: Box<Body>, at: usize },
    Match(std::collections::BTreeMap<String, Body>),
}

impl Body {
    fn branches(&self) -> Vec<&Body> {
        match &self.tail {
            Tail::If { yes, no, .. } => vec![yes.as_ref(), no.as_ref()],
            Tail::Match(arms) => arms.values().collect(),
            Tail::Return(_) => Vec::new(),
        }
    }

    fn collect<'a>(&'a self, calls: &mut Vec<&'a Ask>) {
        for step in &self.steps {
            match &step.action {
                Action::Ask(ask) => calls.push(ask),
                Action::Parallel(pair) => calls.extend(pair.iter()),
                Action::Delegate { child, .. } => child.body.collect(calls),
            }
        }
        for branch in self.branches() { branch.collect(calls); }
    }

    fn has_parallel(&self) -> bool {
        self.steps.iter().any(|step| match &step.action {
            Action::Ask(_) => false,
            Action::Parallel(_) => true,
            Action::Delegate { child, .. } => child.body.has_parallel(),
        }) || self.branches().iter().any(|arm| arm.has_parallel())
    }
}

impl Plan {
    fn calls(&self) -> Vec<&Ask> {
        let mut calls = Vec::new();
        self.body.collect(&mut calls);
        calls
    }
}

/// A single call. The input is one canonical Stane data literal, never source.
pub struct Request<'a> {
    pub agent: &'a str,
    pub input: &'a str,
    pub expected: &'a Schema,
    pub max_reply_bytes: usize,
}

/// Trusted host boundary. Check bindings locally in supports, without dispatch.
/// Each ask permits one inference only. Enforce transport limits, timeouts and
/// host authorisation separately. Never retry, execute tools or follow a reply.
pub trait Adapter {
    fn supports(&self, agent: &str, input: &Schema, output: &Schema) -> bool;
    fn ask(&mut self, request: Request<'_>, reply: &mut dyn Write) -> io::Result<()>;

    /// Explicitly opt in to concurrent, read-only inference. All bindings
    /// must still be checked by supports, including those in unchosen arms.
    fn reader(&self) -> Option<&dyn Reader> { None }
}

// Do not allocate an arbitrary adapter response, then check its length.
// Latch overflow so even a discarded write error invalidates the entire reply.
struct Reply {
    bytes: Vec<u8>,
    limit: usize,
    overflow: bool,
}

impl Write for Reply {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.overflow || buf.len() > self.limit - self.bytes.len() {
            self.overflow = true;
            return Err(io::Error::other("agent reply exceeds the remaining output budget"));
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Playback<'a> {
    fixture: &'a Fixture,
    index: std::sync::atomic::AtomicUsize,
}

impl Adapter for Playback<'_> {
    fn supports(&self, _: &str, _: &Schema, _: &Schema) -> bool {
        // Preflight covers the whole plan. The fixture follows just one path.
        true
    }

    fn ask(&mut self, request: Request<'_>, reply: &mut dyn Write) -> io::Result<()> {
        self.read(self.index.load(Ordering::Relaxed), request, reply)
    }

    fn reader(&self) -> Option<&dyn Reader> { Some(self) }
}

impl Reader for Playback<'_> {
    fn read(&self, index: usize, request: Request<'_>, reply: &mut dyn Write) -> io::Result<()> {
        if self.fixture.agents.get(index).map(String::as_str) != Some(request.agent) {
            return Err(io::Error::other("mock diverged from selected path"));
        }
        let bytes = &self.fixture.replies[index];
        self.index.fetch_add(1, Ordering::Relaxed);
        reply.write_all(bytes)
    }
}

impl Task {
    pub fn name(&self) -> &str {
        &self.root.name
    }

    /// Maximum number of real asks along any single path through the task.
    pub fn call_count(&self) -> usize {
        self.root.body.max_calls
    }

    fn decode(&self, bytes: &[u8], expected: &Type) -> Check<Value> {
        let tokens = crate::source_tokens(bytes, true)?;
        let mut cursor = Cursor(&tokens);
        let value = cursor.data(&self.program, expected)?;
        if !cursor.end() {
            return Err(error(cursor.cur(), "ST120", "expected exactly one data literal"));
        }
        Ok(value)
    }

    /// Validate the input, preflight every binding, then dispatch in plan order.
    /// Bytes returned by an adapter are always decoded as data. Raw replies
    /// and adapter diagnostics are never included in errors sent to callers.
    pub fn run(&self, input: &[u8], adapter: &mut (impl Adapter + ?Sized)) -> Result<String, String> {
        let value = self.decode(input, &self.root.input)
            .map_err(|_| "ST300 invalid task input")?;
        self.run_value(value, adapter, || Ok(()), &AtomicBool::new(false), &AtomicBool::new(true))
    }

    fn run_value(
        &self,
        value: Value,
        adapter: &mut (impl Adapter + ?Sized),
        current: impl Fn() -> Result<(), String>,
        unresolved: &AtomicBool,
        open: &AtomicBool,
    ) -> Result<String, String> {
        current()?;
        // Preflight even the deepest child before disclosing the first byte.
        if self.root.body.has_parallel() && adapter.reader().is_none() {
            return Err("ST330 parallel task requires a read-only adapter".into());
        }
        for call in self.root.calls() {
            let input = self.program.schema(&call.input);
            let output = self.program.schema(&call.reply);
            if !adapter.supports(&call.agent, &input, &output) {
                return Err(format!("ST330 no compatible binding for {}", call.agent));
            }
        }
        let mut run = Run {
            task: self,
            engine: Engine::new(&self.program),
            current: &current,
            unresolved,
            open,
            position: 0,
        };
        let result = run.execute(&self.root, value, adapter)?;
        let output = result.render().ok_or("ST310 task result exceeds the value limit")?;
        current()?;
        Ok(output)
    }

    /// Run only the recorded fixture. Missing fixtures never trigger live calls.
    pub fn run_mock(&self) -> Result<String, String> {
        let fixture = self.fixture.as_ref().ok_or("ST330 no mock declared for this task")?;
        let mut playback = Playback { fixture, index: 0.into() };
        let result = self.run(&fixture.input, &mut playback)?;
        if playback.index.into_inner() != fixture.replies.len() {
            return Err("ST330 unused replies after selected task path".into());
        }
        Ok(result)
    }
}

// One owner and evaluator across the tree. A parallel pair borrows only
// its input and read-only binding. Both finish before execution continues.
struct Run<'a> {
    task: &'a Task,
    engine: Engine<'a>,
    current: &'a dyn Fn() -> Result<(), String>,
    unresolved: &'a AtomicBool,
    open: &'a AtomicBool,
    position: usize,
}

impl Run<'_> {
    fn execute(
        &mut self,
        plan: &Plan,
        mut value: Value,
        adapter: &mut (impl Adapter + ?Sized),
    ) -> Result<Value, String> {
        let mut left = plan.budget;
        let mut body = &plan.body;
        loop {
            value = self.sequence(body, value, adapter, &mut left)?;
            (self.current)()?;
            body = match &body.tail {
                Tail::Return(name) => {
                    let result = self.engine.call(name, vec![value], 0)
                        .map_err(|d| format!("{} final function {name} failed", d.code))?;
                    (self.current)()?;
                    return Ok(result);
                }
                Tail::If { condition, yes, no, at } => {
                    let verdict = if let Some(name) = condition {
                        self.engine.call(name, vec![value.clone()], *at)
                            .map_err(|d| format!("{} branch condition failed", d.code))?
                    } else {
                        value.clone()
                    };
                    match verdict {
                        Value::Bool(true) => yes.as_ref(),
                        Value::Bool(false) => no.as_ref(),
                        _ => return Err("ST320 invalid branch condition".into()),
                    }
                }
                Tail::Match(arms) => {
                    let (case, payload) = match &value {
                        Value::Variant(_, tag) => (tag, None),
                        Value::Tagged(_, tag, inner) => (tag, inner.as_deref().cloned()),
                        _ => return Err("ST320 invalid match input".into()),
                    };
                    let arm = arms.get(case).ok_or("ST320 missing task case")?;
                    if let Some(item) = payload { value = item; }
                    arm
                }
            };
        }
    }

    fn sequence(
        &mut self,
        body: &Body,
        mut value: Value,
        adapter: &mut (impl Adapter + ?Sized),
        left: &mut Budget,
    ) -> Result<Value, String> {
        for step in &body.steps {
            (self.current)()?;
            value = match &step.action {
                Action::Ask(call) => {
                    let reply = self.ask(call, value, left, adapter)?;
                    self.position += 1;
                    reply
                }
                Action::Parallel(pair) => {
                    let replies = self.parallel(pair, value, left, adapter)?;
                    self.position += 2;
                    replies
                }
                Action::Delegate { child, project } => {
                    left.reserve(child.budget)?;
                    let input = match project {
                        Some(name) => self.engine.call(name, vec![value], step.at)
                            .map_err(|d| format!("{} projection {name} failed", d.code))?,
                        None => value,
                    };
                    self.execute(child, input, adapter)?
                }
            };
            if let Some(guard) = &step.guard {
                let check = self.engine.call(guard, vec![value.clone()], step.at);
                if !matches!(check, Ok(Value::Bool(true))) {
                    return Err(format!("ST320 guard {guard} failed"));
                }
            }
        }
        Ok(value)
    }

    fn ask(
        &self,
        call: &Ask,
        value: Value,
        left: &mut Budget,
        adapter: &mut (impl Adapter + ?Sized),
    ) -> Result<Value, String> {
        let message = value.render().ok_or("ST310 agent input exceeds the value limit")?;
        left.reserve(Budget { calls: 1, input: message.len(), output: 0 })?;
        if left.output == 0 {
            return Err("ST310 task output exhausted".into());
        }
        let mut reply = Reply { bytes: Vec::new(), limit: left.output, overflow: false };
        let request = Request {
            agent: &call.agent,
            input: &message,
            expected: &self.task.program.schema(&call.reply),
            max_reply_bytes: left.output,
        };
        (self.current)()?;
        self.unresolved.store(true, Ordering::Release);
        let sent = adapter.ask(request, &mut reply);
        // Withdrawal during dispatch discards even a well-formed late reply.
        // An interrupted call stays unresolved. Never infer that it did no work.
        (self.current)()?;
        if reply.overflow {
            return Err("ST310 task output exhausted".into());
        }
        sent.map_err(|_| format!("ST330 {} failed, outcome unresolved", call.agent))?;
        self.unresolved.store(false, Ordering::Release);
        left.output -= reply.bytes.len();
        self.task.decode(&reply.bytes, &call.reply)
            .map_err(|_| format!("ST320 invalid reply from {}", call.agent))
    }
}

/// Compile and run one local fixture. This path never configures a live adapter.
pub fn run_file(path: &Path) -> Result<String, String> {
    load(path)?.run_mock()
}

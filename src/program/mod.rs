//! Closed, typed programs. Source controls data flow and guards. Only the
//! trusted host can spend an independent approval on a managed operation.
mod builtins;
mod compiler;
mod guards;
mod guard_diagnostics;
pub use guard_diagnostics::{GuardLocation, GuardWarning, OutcomeCoverage};
mod scenarios;
pub use scenarios::ScenarioResult;
mod constraints;
mod domains;
pub use guards::{Guard, Screening};
mod modules;
pub use modules::package;
mod generic;
#[path = "../tasks/mod.rs"]
pub mod tasks;
#[path = "../application/mod.rs"]
pub mod application;
pub use modules::{archive, compile_archive, is_library, load, load_buffer, preview_buffers, lock, MAX_ARCHIVE_BYTES};
mod shapes;
mod decisions;
mod loans;
mod engine;
mod trace;
pub mod generated;
mod handoff;

pub use engine::{EvalError, TestResult};
pub use handoff::{Delivery, Handoff};
use engine::Engine;
mod expressions;
mod host;
mod typed;

pub(crate) use compiler::compile_tokens;
pub use host::{init_tools, run, Decision, Report};
pub use typed::{Data, Schema};

use crate::Diagnostic;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

type Map<T> = BTreeMap<String, T>;
type Symbols = Map<Type>;
type Values = Map<Value>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Type {
    Text,
    Int,
    Domain(String),
    Bool,
    Enum(String),
    AppliedEnum(String, Arc<[Type]>),
    Record(String),
    Applied(String, Arc<[Type]>),
    Parameter(usize),
    List(Arc<Type>),
    Optional(Arc<Type>),
    Result(Arc<Type>, Arc<Type>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Text(String),
    Int(i64),
    Domain(String, i64),
    Bool(bool),
    Variant(String, String),
    Tagged(Type, String, Option<Arc<Value>>),
    Record(Arc<Record>),
    // The element type survives even when a list is empty. Pass immutable
    // collections by shared ownership, including across calls and scopes.
    List(Type, Arc<[Value]>),
}

impl Value {
    fn ty(&self) -> Type {
        match self {
            Self::Text(_) => Type::Text,
            Self::Int(_) => Type::Int,
            Self::Domain(name, _) => Type::Domain(name.clone()),
            Self::Bool(_) => Type::Bool,
            Self::Variant(name, _) => Type::Enum(name.clone()),
            Self::Tagged(ty, _, _) => ty.clone(),
            Self::Record(r) => r.ty.clone(),
            Self::List(item, _) => Type::List(Arc::new(item.clone())),
        }
    }

    fn render(&self) -> Option<String> {
        let mut output = String::new();
        self.write_to(&mut output)?;
        Some(output)
    }

    // Stop while expanding a shared value. Checking only the final string
    // would materialise arbitrarily many copies of a nested list first.
    fn write_to(&self, out: &mut String) -> Option<()> {
        match self {
            Self::Text(s) => {
                out.push('"');
                for ch in s.chars() {
                    match ch {
                        '\\' => out.push_str("\\\\"),
                        '"' => out.push_str("\\\""),
                        '\n' => out.push_str("\\n"),
                        '\r' => out.push_str("\\r"),
                        '\t' => out.push_str("\\t"),
                        _ => out.push(ch),
                    }
                }
                out.push('"');
            }
            Self::Int(n) => out.push_str(&n.to_string()),
            Self::Domain(name, n) => out.push_str(&format!("{}({n})", short(name))),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Variant(name, variant) => out.push_str(&format!("{}.{variant}", short(name))),
            Self::Tagged(ty, label, payload) => {
                if let Type::Enum(name) | Type::AppliedEnum(name, _) = ty {
                    out.push_str(short(name));
                    out.push('.');
                }
                out.push_str(label);
                if let Some(value) = payload {
                    out.push('(');
                    value.write_to(out)?;
                    out.push(')');
                }
            }
            Self::Record(r) => r.write_to(out)?,
            Self::List(_, items) => {
                out.push('[');
                for (i, value) in items.iter().enumerate() {
                    if i != 0 { out.push_str(", "); }
                    value.write_to(out)?;
                }
                out.push(']');
            }
        }
        (out.len() <= crate::MAX_SOURCE_BYTES).then_some(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Record {
    ty: Type,
    fields: Map<Value>,
}

impl Record {
    // Byte-stable field order and unambiguous escaping across declaration orders.
    fn render(&self) -> Option<String> {
        let mut output = String::new();
        self.write_to(&mut output)?;
        Some(output)
    }

    fn write_to(&self, out: &mut String) -> Option<()> {
        out.push_str(&format!("new {} {{ ", self.ty.record_label()));
        for (i, (key, value)) in self.fields.iter().enumerate() {
            if i != 0 { out.push_str(", "); }
            out.push_str(key);
            out.push_str(": ");
            value.write_to(out)?;
        }
        out.push_str(" }");
        (out.len() <= crate::MAX_SOURCE_BYTES).then_some(())
    }

    fn text(&self, name: &str) -> Option<&str> {
        match self.fields.get(name)? {
            Value::Text(s) => Some(s),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Expr {
    Literal(Value),
    Local(String),
    Field(Box<Expr>, String),
    Call(String, Vec<Expr>, usize, Vec<Type>),
    Builtin(String, Vec<Expr>, usize),
    Domain(String, Box<Expr>, usize),
    Tag(Type, String, Box<Expr>),
    Construct(Make),
    List(Type, Vec<Expr>),
    Recover(Box<Expr>, Box<Expr>, usize),
    Not(Box<Expr>),
    Neg(Box<Expr>, usize),
    Binary(&'static str, Box<Expr>, Box<Expr>, usize),
    Satisfies(Box<Expr>, String, Option<Box<Expr>>, usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Make {
    ty: Type,
    // Evaluate initialisers in source order. Sort only the resulting data.
    fields: Vec<(String, Expr)>,
}

#[derive(Debug)]
struct Agent {
    param: String,
    input: String,
    result: Make,
}

#[derive(Debug)]
struct Tool {
    param: String,
    input: String,
    destination: String,
    operation: String,
    key: String,
    category: String,
    guards: Vec<Expr>,
}

#[derive(Debug)]
enum Step {
    Ask { result: String, role: String, argument: String },
    Bind(String, Expr),
    Assert(Expr, usize),
}

#[derive(Debug)]
struct Flow {
    param: String,
    input: String,
    policy: String,
    steps: Vec<Step>,
    tool: String,
    argument: String,
    input_budget: usize,
    output_budget: usize,
}

type Block = Vec<Statement>;

#[derive(Debug)]
enum Statement {
    Bind(String, Expr),
    Set(String, Expr),
    Release(String),
    For { name: String, items: Expr, limit: usize, body: Block, at: usize },
    If(Expr, Block, Block, usize),
    Match(Expr, Map<(Option<String>, Block)>, usize),
    Assert(Expr, usize),
    Return(Expr, usize),
}

#[derive(Debug)]
struct Function {
    params: Vec<(String, Type)>,
    output: Type,
    body: Block,
    workflow: bool,
}

#[derive(Debug)]
struct Test {
    scenario: bool,
    name: String,
    start: usize,
    body: Block,
}

#[derive(Debug, Default)]
pub struct Program {
    // The compiler resolves short names in one file at a time. The interpreter
    // only sees the resulting nominal keys, e.g. 'notices::Post'.
    scope: Map<String>,
    handoff: Option<Handoff>,
    guard: Option<Guard>,
    guard_sites: guard_diagnostics::Sites,
    constraints: Map<constraints::Constraint>,
    domains: Map<(i64, i64)>,
    checks: Map<constraints::Checks>,
    // An ephemeral input has no entry in the public record layout.
    sensitive: Option<(String, String)>,
    labels: BTreeSet<(String, String)>,
    exports: Map<BTreeSet<String>>,
    sources: modules::Sources,
    parameters: Vec<String>,
    templates: Map<(usize, Map<Type>)>,
    enum_arity: Map<usize>,
    generic_functions: Map<generic::Signature>,
    shape_checks: Option<generic::ShapeChecks>,
    types: Map<Map<Type>>,
    enums: Map<BTreeSet<String>>,
    payloads: Map<Map<Type>>,
    functions: Map<Function>,
    tests: Vec<Test>,
    agents: Map<Agent>,
    tools: Map<Tool>,
    flows: Map<Flow>,
}

fn short(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

impl Program {
    fn resolve(&self, name: String) -> String {
        self.scope.get(&name).cloned().unwrap_or(name)
    }

    // Only declarations in the application itself are host entry points.
    fn entry(&self, name: &str) -> Option<&Function> {
        if self.handoff.is_some() || name.contains("::") || self.generic_functions.contains_key(name) {
            return None;
        }
        self.functions.get(name)
    }

    pub fn workflows(&self) -> impl Iterator<Item = &str> {
        self.flows.keys().map(String::as_str).chain(self.functions.iter()
            .filter(|(_, f)| f.workflow).map(|(name, _)| name.as_str()))
    }

    /// Field annotations for a downstream adapter. Ordinary annotations are
    /// metadata. Only a guard with a screening removes the input from Data.
    pub fn sensitive_fields(&self) -> impl Iterator<Item = (&str, &str)> {
        self.labels.iter().map(|(record, field)| (record.as_str(), field.as_str()))
    }

    pub fn guard(&self) -> Option<&Guard> {
        self.guard.as_ref()
    }

    /// Dependency tests must pass too, but cannot take the place of an
    /// application testing its own policy with its actual field bindings.
    pub fn entry_test_count(&self) -> usize {
        self.tests.iter().filter(|t| t.start < modules::STRIDE).count()
    }

    pub fn scenario_count(&self) -> usize {
        self.tests.iter().filter(|t| t.scenario).count()
    }

    pub fn test_count(&self) -> usize {
        self.tests.len()
    }
}

pub fn compile(source: &[u8]) -> Result<Program, Diagnostic> {
    compile_source_tokens(&crate::source_tokens(source, true)?, source)
}

pub(crate) fn compile_source_tokens(tokens: &[crate::lexer::Token<'_>], source: &[u8]) -> Result<Program, Diagnostic> {
    let mut program = compile_tokens(tokens)?;
    program.record_memory_locations(source);
    Ok(program)
}

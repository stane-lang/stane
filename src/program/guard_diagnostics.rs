//! Analyse the checked guard in its original order. No source re-parsing,
//! evaluation or access to a register is needed for static findings.
use super::*;
use std::path::PathBuf;

#[derive(Debug, Default)]
pub(super) struct Sites {
    pub(super) facts: Map<usize>,
    pub(super) reasons: Map<usize>,
    memory: BTreeMap<usize, (usize, usize)>,
}

/// One-based line and Unicode scalar column, as in compiler errors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardLocation {
    pub path: PathBuf,
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardWarning {
    pub code: &'static str,
    pub message: String,
    pub location: GuardLocation,
    pub related: Option<GuardLocation>,
}

/// One row per exact decision. Multiple rules can emit the same decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutcomeCoverage {
    pub outcome: String,
    pub location: GuardLocation,
    pub expected: usize,
    pub passed: usize,
}

// Require and screening return on false. A hold-if returns on true.
struct Rule<'a> {
    at: usize,
    check: Option<(&'a Expr, bool)>,
    tag: &'a str,
    case: &'a str,
}

impl<'a> Rule<'a> {
    fn from(statement: &'a Statement) -> Option<Self> {
        let (at, check, returned) = match statement {
            Statement::If(expr, yes, no, at) => {
                (*at, Some((expr, yes.is_empty())), yes.first().or_else(|| no.first())?)
            }
            Statement::Return(_, at) => (*at, None, statement),
            _ => return None,
        };
        let Statement::Return(Expr::Tag(_, tag, value), _) = returned else { return None };
        let Expr::Literal(Value::Variant(_, case)) = value.as_ref() else { return None };
        Some(Self { at, check, tag, case })
    }

    fn outcome(&self) -> String { format!("{}({})", self.tag, self.case) }
}

impl Program {
    fn guard_body(&self) -> &[Statement] {
        let Some(guard) = self.guard() else { return &[] };
        &self.functions[&guard.name].body
    }

    // The byte-slice API need only keep coordinates, never the source buffer.
    pub(super) fn record_memory_locations(&mut self, source: &[u8]) {
        if self.guard().is_none() { return; }
        self.guard_sites.memory = self.guard_sites.facts.values().chain(self.guard_sites.reasons.values())
            .copied().chain(self.guard_body().iter().filter_map(Rule::from).map(|r| r.at))
            .chain(self.tests.iter().filter(|t| t.scenario).map(|t| t.start))
            .map(|at| (at, coordinates(at, source))).collect();
    }

    fn guard_location(&self, at: usize) -> GuardLocation {
        if let Some((path, source)) = self.sources.0.get(at / modules::STRIDE) {
            let (line, column) = coordinates(at % modules::STRIDE, source);
            GuardLocation { path: path.clone(), line, column }
        } else {
            let (line, column) = self.guard_sites.memory.get(&at).copied().unwrap_or((1, at + 1));
            GuardLocation { path: "<memory>".into(), line, column }
        }
    }

    /// Source locations in the same order as scenario_results().
    pub fn scenario_locations(&self) -> Vec<GuardLocation> {
        self.tests.iter().filter(|t| t.scenario).map(|t| self.guard_location(t.start)).collect()
    }

    /// Static list in declaration order. The location is the first rule
    /// producing this decision. No tests run here, so passed starts at zero.
    pub fn guard_outcomes(&self) -> Vec<OutcomeCoverage> {
        let mut counts = Map::<usize>::new();
        for test in self.tests.iter().filter(|t| t.scenario) {
            let (outcome, _) = scenarios::expectation(test);
            *counts.entry(outcome).or_default() += 1;
        }
        let mut seen = BTreeSet::new();
        self.guard_body().iter().filter_map(Rule::from).filter_map(|rule| {
            let outcome = rule.outcome();
            if !seen.insert(outcome.clone()) { return None; }
            Some(OutcomeCoverage {
                location: self.guard_location(rule.at),
                expected: counts.get(&outcome).copied().unwrap_or_default(),
                outcome,
                passed: 0,
            })
        }).collect()
    }

    /// Run the scenarios once and return counts alongside their results.
    /// A mismatch or an evaluation fault never covers an outcome.
    pub fn guard_coverage_with_results(&self) -> (Vec<OutcomeCoverage>, Vec<ScenarioResult>) {
        let mut outcomes = self.guard_outcomes();
        let results = self.scenario_results();
        for row in &mut outcomes {
            row.passed = results.iter().filter(|r| r.failure.is_none()
                && r.expected == row.outcome && r.actual.as_ref() == Some(&row.outcome)).count();
        }
        (outcomes, results)
    }

    pub fn guard_coverage(&self) -> Vec<OutcomeCoverage> {
        self.guard_coverage_with_results().0
    }

    /// Static warnings for the selected application. Never invokes the engine.
    pub fn guard_diagnostics(&self) -> Vec<GuardWarning> {
        let Some(guard) = self.guard() else { return vec![] };
        let mut warnings = Vec::new();
        let mut reads = Reads::default();
        let mut reasons = BTreeSet::new();
        let mut previous = Vec::new();
        let mut bindings = Map::new();
        if let Some(screen) = &guard.screening {
            if screen.record == "Facts" { reads.used.insert(screen.field.clone()); }
        }
        for statement in self.guard_body() {
            if let Statement::Bind(name, expr) = statement {
                if let Some(key) = binding(expr, &bindings) { bindings.insert(name.clone(), key); }
                continue;
            }
            let Some(rule) = Rule::from(statement) else { continue };
            let Some((expr, pass)) = rule.check else { continue };
            reasons.insert(rule.case);
            let condition = reads.predicate(self, expr, &bindings);
            let check = Predicate::new(self, &rule, condition, pass);
            if let Some((code, message, other)) = check.warning(&previous) {
                warnings.push(GuardWarning {
                    code, message, location: self.guard_location(rule.at),
                    related: Some(self.guard_location(other)),
                });
            }
            previous.push(check);
        }
        reads.follow_helpers(self);
        for (field, &at) in &self.guard_sites.facts {
            if !reads.used.contains(field) {
                warnings.push(GuardWarning {
                    code: "STW01", message: format!("No guard check reads Facts.{field}"),
                    location: self.guard_location(at), related: None,
                });
            }
        }
        for (case, &at) in &self.guard_sites.reasons {
            if !reasons.contains(case.as_str()) {
                warnings.push(GuardWarning {
                    code: "STW02", message: format!("No guard check returns Reason.{case}"),
                    location: self.guard_location(at), related: None,
                });
            }
        }
        for row in self.guard_outcomes().into_iter().filter(|o| o.expected == 0) {
            warnings.push(GuardWarning {
                code: "STW03", message: format!("No scenario expects {}", row.outcome),
                location: row.location, related: None,
            });
        }
        warnings.sort_by(|a, b| {
            let x = &a.location;
            let y = &b.location;
            (&x.path, x.line, x.column, a.code).cmp(&(&y.path, y.line, y.column, b.code))
        });
        warnings
    }
}

fn coordinates(at: usize, source: &[u8]) -> (usize, usize) {
    Diagnostic::new("", at, at, "").line_column(source)
}

// A Stane name cannot contain '$' or '.'. Keep the two field origins
// distinct even if a caller deliberately uses a register field's name.
const FACTS: &str = "$proposal.facts";

fn binding(expr: &Expr, names: &Map<String>) -> Option<String> {
    match expr {
        Expr::Local(name) if name == "$proposal" => Some(name.clone()),
        Expr::Local(name) => names.get(name).cloned(),
        Expr::Field(base, field) => Some(format!("{}.{field}", binding(base, names)?)),
        _ => None,
    }
}

#[derive(Default)]
struct Reads {
    used: BTreeSet<String>,
    forwarded: BTreeSet<(String, String)>,
}

impl Reads {
    fn predicate(&mut self, p: &Program, expr: &Expr, names: &Map<String>) -> Expr {
        // A library requirement receives its entire contract. Inspect the
        // predicate itself, substituting its bindings, to count actual reads.
        if let Expr::Call(name, args, _, _) = expr {
            if name.contains("::$check") {
                let function = &p.functions[name];
                let locals = function.params.iter().zip(args).filter_map(|((name, _), arg)| {
                    Some((name.clone(), binding(arg, names)?))
                }).collect();
                let [Statement::Return(body, _)] = function.body.as_slice()
                    else { unreachable!("generated library predicate") };
                let mut result = body.clone();
                self.resolve(p, &mut result, &locals);
                return result;
            }
        }
        let mut result = expr.clone();
        self.resolve(p, &mut result, names);
        result
    }

    // Work on a copy so the interpreter keeps its exact expressions, bindings
    // and trace positions. Ignore offsets when comparing otherwise equal rules.
    fn resolve(&mut self, p: &Program, expr: &mut Expr, names: &Map<String>) {
        if let Some(key) = binding(expr, names) {
            if let Some(field) = key.strip_prefix("$proposal.facts.") {
                self.used.insert(field.strip_suffix(".value").unwrap_or(field).into());
            }
            *expr = Expr::Local(key);
            return;
        }
        match expr {
            Expr::Local(_) | Expr::Literal(_) => {}
            Expr::Field(inner, _) | Expr::Not(inner) | Expr::Tag(_, _, inner) =>
                self.resolve(p, inner, names),
            Expr::Neg(inner, at) | Expr::Domain(_, inner, at) => {
                *at = 0;
                self.resolve(p, inner, names);
            }
            Expr::Call(name, args, at, _) => {
                *at = 0;
                for (arg, (param, _)) in args.iter_mut().zip(&p.functions[name.as_str()].params) {
                    self.resolve(p, arg, names);
                    if matches!(arg, Expr::Local(key) if key.as_str() == FACTS) {
                        self.forwarded.insert((name.clone(), param.clone()));
                    }
                }
            }
            Expr::Builtin(_, args, at) => {
                *at = 0;
                for arg in args { self.resolve(p, arg, names); }
            }
            Expr::List(_, items) => {
                for item in items { self.resolve(p, item, names); }
            }
            Expr::Construct(make) => {
                for (_, value) in &mut make.fields { self.resolve(p, value, names); }
            }
            Expr::Binary("==" | "!=", a, b, at) => {
                *at = 0;
                self.resolve(p, a, names);
                self.resolve(p, b, names);
                // Structural equality compares the fields of the public record.
                if [a.as_ref(), b.as_ref()].iter().any(|side| matches!(side, Expr::Local(key) if key.as_str() == FACTS)) {
                    self.used.extend(p.types["Facts"].keys().cloned());
                }
            }
            Expr::Recover(a, b, at) | Expr::Binary(_, a, b, at) => {
                *at = 0;
                self.resolve(p, a, names);
                self.resolve(p, b, names);
            }
            Expr::Satisfies(value, _, evidence, at) => {
                *at = 0;
                self.resolve(p, value, names);
                if let Some(fact) = evidence { self.resolve(p, fact, names); }
            }
        }
    }

    // Follow each whole-record parameter once. The worklist avoids expanding
    // a shared helper tree once per call path.
    fn follow_helpers(&mut self, p: &Program) {
        let mut visited = BTreeSet::new();
        while let Some(pair) = self.forwarded.pop_first() {
            if !visited.insert(pair.clone()) { continue; }
            let (function, parameter) = pair;
            let names = Map::from([(parameter, FACTS.to_owned())]);
            self.block(p, &p.functions[&function].body, names);
        }
    }

    fn block(&mut self, p: &Program, body: &Block, mut names: Map<String>) {
        for statement in body {
            let expr = match statement {
                Statement::Bind(name, expr) | Statement::Set(name, expr) => {
                    if binding(expr, &names).as_deref() == Some(FACTS) {
                        names.insert(name.clone(), FACTS.into());
                    }
                    expr
                }
                Statement::If(expr, yes, no, _) => {
                    self.block(p, yes, names.clone());
                    self.block(p, no, names.clone());
                    expr
                }
                Statement::For { items, body, .. } => {
                    self.block(p, body, names.clone());
                    items
                }
                Statement::Match(expr, cases, _) => {
                    for (_, arm) in cases.values() { self.block(p, arm, names.clone()); }
                    expr
                }
                Statement::Return(expr, _) | Statement::Assert(expr, _) => expr,
                Statement::Release(name) => { names.remove(name); continue; }
            };
            self.resolve(p, &mut expr.clone(), &names);
        }
    }
}

// Bounds describe the inputs that can continue past a rule. Use i128 for
// strict endpoints so a comparison against either i64 extreme cannot wrap.
struct Bound {
    key: String,
    low: i128,
    high: i128,
}

const MIN: i128 = i64::MIN as i128;
const MAX: i128 = i64::MAX as i128;

impl Bound {
    fn disjoint(&self, other: &Self) -> bool {
        self.key == other.key && (self.high < other.low || self.low > other.high)
    }

    // Return true when these bounds alone imply the entire condition. A
    // register equality can narrow an interval, never prove it sufficient.
    fn collect(p: &Program, expr: &Expr, pass: bool, bounds: &mut Vec<Self>) -> bool {
        match expr {
            Expr::Not(e) => Self::collect(p, e, !pass, bounds),
            Expr::Binary(op, a, b, _) if (*op == "&&" && pass) || (*op == "||" && !pass) => {
                let left = Self::collect(p, a, pass, bounds);
                let right = Self::collect(p, b, pass, bounds);
                left && right
            }
            Expr::Satisfies(value, name, evidence, _) if pass => {
                let Expr::Local(key) = value.as_ref() else { return false };
                let rule = &p.constraints[name];
                bounds.push(Self {
                    key: key.clone(), low: i128::from(rule.minimum), high: i128::from(rule.maximum),
                });
                evidence.is_none()
            }
            Expr::Binary(op, a, b, _) => {
                let (key, value, comparison) = match (a.as_ref(), b.as_ref()) {
                    (Expr::Local(k), Expr::Literal(Value::Int(n) | Value::Domain(_, n))) => (k, i128::from(*n), *op),
                    (Expr::Literal(Value::Int(n) | Value::Domain(_, n)), Expr::Local(k)) => (k, i128::from(*n), match *op {
                        "<" => ">", ">" => "<", "<=" => ">=", ">=" => "<=", other => other,
                    }),
                    _ => return false,
                };
                let (low, high) = match (comparison, pass) {
                    (">=", true) | ("<", false) => (value, MAX),
                    ("<=", true) | (">", false) => (MIN, value),
                    (">", true) | ("<=", false) => (value + 1, MAX),
                    ("<", true) | (">=", false) => (MIN, value - 1),
                    ("==", true) | ("!=", false) => (value, value),
                    _ => return false,
                };
                bounds.push(Self { key: key.clone(), low, high });
                true
            }
            _ => false,
        }
    }
}

struct Predicate {
    at: usize,
    outcome: String,
    expr: Expr,
    pass: bool,
    bounds: Vec<Bound>,
    complete: bool,
}

impl Predicate {
    fn new(p: &Program, rule: &Rule<'_>, mut expr: Expr, mut pass: bool) -> Self {
        while let Expr::Not(inner) = expr { expr = *inner; pass = !pass; }
        let mut bounds = Vec::new();
        let complete = Bound::collect(p, &expr, pass, &mut bounds);
        Self { at: rule.at, outcome: rule.outcome(), expr, pass, bounds, complete }
    }

    fn warning(&self, previous: &[Self]) -> Option<(&'static str, String, usize)> {
        let shadowed = |earlier: &Self| ("STW04", format!(
            "An earlier check for {} shadows {}", earlier.outcome, self.outcome
        ), earlier.at);
        let conflict = |at| ("STW05", "Conflicting requirements prevent the operation".to_owned(), at);
        if let Some(earlier) = previous.iter().find(|other| other.expr == self.expr) {
            return Some(if earlier.pass == self.pass { shadowed(earlier) } else { conflict(earlier.at) });
        }
        for (index, bound) in self.bounds.iter().enumerate() {
            if bound.low > bound.high || self.bounds[..index].iter().any(|b| bound.disjoint(b)) {
                return Some(conflict(self.at));
            }
            for earlier in previous {
                if earlier.bounds.iter().any(|b| bound.disjoint(b)) {
                    return Some(conflict(earlier.at));
                }
            }
        }
        if self.complete {
            for earlier in previous {
                // Show one earlier check that proves the entire later check.
                // A shared subset of a condition is insufficient.
                if self.bounds.iter().all(|needed| {
                    let mut low = MIN;
                    let mut high = MAX;
                    let mut found = false;
                    for known in &earlier.bounds {
                        if known.key == needed.key {
                            low = low.max(known.low);
                            high = high.min(known.high);
                            found = true;
                        }
                    }
                    found && low <= high && low >= needed.low && high <= needed.high
                }) {
                    return Some(shadowed(earlier));
                }
            }
        }
        None
    }
}

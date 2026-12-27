//! The decision evaluator has no broker, filesystem or transport handle.
use super::compiler::{error, Check, Cursor};
use super::*;

/// Distinguish malformed caller data from a fault in the reviewed module.
#[derive(Debug)]
pub enum EvalError {
    Input(Diagnostic),
    Program(Diagnostic),
}

#[derive(Debug)]
pub struct TestResult {
    pub name: String,
    pub failure: Option<Diagnostic>,
}

impl Make {
    // The literal parser never produces nested expressions. Keep that boundary
    // explicit rather than evaluating a caller-supplied expression tree.
    pub(super) fn into_data(self) -> Option<Record> {
        let fields = self.fields.into_iter().map(|(key, expr)| {
            if let Expr::Literal(v) = expr { Some((key, v)) } else { None }
        }).collect::<Option<Map<_>>>()?;
        Some(Record { ty: self.ty, fields })
    }
}

impl Program {
    fn argument(&self, data: &[u8], ty: &Type) -> Check<Value> {
        let tokens = crate::source_tokens(data, true)?;
        let mut c = Cursor(&tokens);
        let value = c.data(self, ty)?;
        if !c.end() {
            return Err(error(c.cur(), "ST101", "unexpected text after input"));
        }
        Ok(value)
    }

    /// Evaluate a zero-argument function or a single-input function or decision
    /// workflow. Inputs are literal Stane data. There is no tool dispatch path.
    pub fn evaluate(&self, name: &str, input: Option<&[u8]>) -> Result<String, EvalError> {
        let output = self.evaluate_with(name, input, &mut Engine::new(self))?;
        output.render().ok_or_else(|| EvalError::Program(Diagnostic::new(
            "ST130", 0, 0, "rendered output exceeds 65,536 bytes",
        )))
    }

    pub(super) fn evaluate_with(
        &self, name: &str, input: Option<&[u8]>, engine: &mut Engine<'_>,
    ) -> Result<Value, EvalError> {
        let f = self.entry(name).ok_or_else(|| EvalError::Program(
            Diagnostic::new("ST110", 0, 0, format!("unknown pure entry {name}"))
        ))?;
        let args = match (f.params.as_slice(), input) {
            ([], None) => Vec::new(),
            ([(_, ty)], Some(bytes)) => vec![self.argument(bytes, ty).map_err(EvalError::Input)?],
            _ => return Err(EvalError::Input(Diagnostic::new(
                "ST120", 0, 0, "eval takes zero or one literal matching the entry signature",
            ))),
        };
        engine.call(name, args, 0).map_err(EvalError::Program)
    }

    /// Each test gets its own environment and evaluation limit.
    pub fn run_tests(&self) -> Vec<TestResult> {
        self.results(false)
    }

    /// Run only native guard scenarios, with no application authority.
    pub fn run_scenarios(&self) -> Vec<TestResult> { self.results(true) }

    fn results(&self, scenarios: bool) -> Vec<TestResult> {
        self.tests.iter().filter(|t| !scenarios || t.scenario).map(|test| {
            let failure = Engine::new(self).test_failure(test);
            TestResult { name: test.name.clone(), failure }
        }).collect()
    }
}

pub(super) struct Engine<'a> {
    program: &'a Program,
    remaining: usize,
    depth: usize,
    assertions: usize,
    position: usize,
    type_args: Vec<Type>,
    pub(super) trace: Option<trace::Trace>,
    pub(super) scenario: Option<scenarios::Observation>,
}

impl<'a> Engine<'a> {
    pub(super) fn new(program: &'a Program) -> Self {
        Self { program, remaining: 16_384, depth: 0, assertions: 0, position: 0, type_args: vec![], trace: None, scenario: None }
    }

    pub(super) fn test_failure(&mut self, test: &Test) -> Option<Diagnostic> {
        match self.block(&test.body, &mut Values::new()) {
            Err(d) => Some(d),
            Ok(_) if self.assertions == 0 => Some(Diagnostic::new(
                "ST201", test.start, test.start + 1, "test ran no assertions",
            )),
            Ok(_) => None,
        }
    }

    fn fault(&self, message: &str) -> Diagnostic {
        Diagnostic::new("ST200", self.position, self.position + 1, message)
    }

    fn charge(&mut self) -> Check<()> {
        if self.remaining == 0 || self.depth >= 64 {
            return Err(self.fault("decision evaluation limit exceeded"));
        }
        self.remaining -= 1;
        Ok(())
    }

    pub(super) fn call(&mut self, name: &str, args: Vec<Value>, at: usize) -> Check<Value> {
        self.note(at, "Call", name);
        let f = &self.program.functions[name];
        let mut env = f.params.iter().map(|(k, _)| k.clone()).zip(args).collect();
        let old = std::mem::replace(&mut self.position, at);
        let result = self.block(&f.body, &mut env)?;
        self.position = old;
        result.ok_or_else(|| self.fault("missing function return"))
    }

    fn block(&mut self, body: &Block, env: &mut Values) -> Check<Option<Value>> {
        self.charge()?;
        self.depth += 1;
        // The compiler forbids shadowing. Drop only bindings introduced by
        // this block. Updates to variables in the parent scope must survive.
        let mut locals = Vec::new();
        let result = self.statements(body, env, &mut locals);
        for name in locals {
            env.remove(name);
        }
        self.depth -= 1;
        result
    }

    fn statements<'b>(
        &mut self, body: &'b Block, env: &mut Values, locals: &mut Vec<&'b str>,
    ) -> Check<Option<Value>> {
        for stmt in body {
            self.charge()?;
            let branch = match stmt {
                Statement::Return(e, at) => {
                    let value = self.eval(e, env)?;
                    if self.trace.is_some() {
                        self.note(*at, "Return", &trace::label(&value));
                    }
                    return Ok(Some(value));
                }
                Statement::Bind(k, e) => {
                    let value = self.eval(e, env)?;
                    env.insert(k.clone(), value);
                    locals.push(k.as_str());
                    continue;
                }
                Statement::Release(name) => {
                    env.remove(name).ok_or_else(|| self.fault("missing read view"))?;
                    continue;
                }
                Statement::Set(k, e) => {
                    let value = self.eval(e, env)?;
                    let target = env.get_mut(k).ok_or_else(|| self.fault("missing variable"))?;
                    *target = value;
                    continue;
                }
                Statement::For { name, items, limit, body, at } => {
                    // Take one immutable snapshot and check its entire length
                    // before evaluating any statements, even an early return.
                    let Value::List(_, list) = self.eval(items, env)? else {
                        return Err(self.fault("expected list"));
                    };
                    if list.len() > *limit {
                        return Err(Diagnostic::new(
                            "ST203", *at, *at + 3,
                            format!("{} items exceed loop limit {limit}", list.len()),
                        ));
                    }
                    self.note(*at, "Loop", "Within limit");
                    for item in list.iter() {
                        env.insert(name.clone(), item.clone());
                        let old = std::mem::replace(&mut self.position, *at);
                        let result = self.block(body, env);
                        self.position = old;
                        env.remove(name);
                        if let Some(value) = result? {
                            return Ok(Some(value));
                        }
                    }
                    continue;
                }
                Statement::Assert(e, at) => {
                    self.assertions += 1;
                    if !self.truth(e, env)? {
                        return Err(Diagnostic::new("ST201", *at, *at + 6, "assertion failed"));
                    }
                    self.note(*at, "Assert", "Passed");
                    continue;
                }
                Statement::If(cond, yes, no, at) => {
                    let taken = self.truth(cond, env)?;
                    self.note(*at, "If", if taken { "true" } else { "false" });
                    if taken { yes } else { no }
                }
                Statement::Match(e, arms, at) => {
                    let (label, payload) = match self.eval(e, env)? {
                        Value::Variant(_, label) => (label, None),
                        Value::Tagged(_, label, value) => (label, value),
                        _ => return Err(self.fault("expected a case value")),
                    };
                    self.note(*at, "Match", &label);
                    let (binding, code) = arms.get(&label)
                        .ok_or_else(|| self.fault("missing match arm"))?;
                    if let Some(key) = binding {
                        let value = payload.ok_or_else(|| self.fault("missing case payload"))?;
                        env.insert(key.clone(), value.as_ref().clone());
                    }
                    let result = self.block(code, env);
                    if let Some(key) = binding { env.remove(key); }
                    if let Some(value) = result? { return Ok(Some(value)); }
                    continue;
                }
            };
            if let Some(value) = self.block(branch, env)? {
                return Ok(Some(value));
            }
        }
        Ok(None)
    }

    pub(super) fn make(&mut self, make: &Make, env: &Values) -> Check<Record> {
        let mut fields = Map::new();
        for (k, expr) in &make.fields {
            fields.insert(k.clone(), self.eval(expr, env)?);
        }
        Ok(Record { ty: make.ty.substitute(&self.type_args), fields })
    }

    pub(super) fn truth(&mut self, expr: &Expr, env: &Values) -> Check<bool> {
        match self.eval(expr, env)? {
            Value::Bool(b) => Ok(b),
            _ => Err(self.fault("expected Bool")),
        }
    }

    pub(super) fn eval(&mut self, expr: &Expr, env: &Values) -> Check<Value> {
        self.charge()?;
        self.depth += 1;
        let result = self.value(expr, env);
        self.depth -= 1;
        result
    }

    // Charge every visited node. Two very small source expressions may
    // denote records that share large subtrees many times.
    fn equal(&mut self, a: &Value, b: &Value) -> Check<bool> {
        self.charge()?;
        match (a, b) {
            (Value::List(_, x), Value::List(_, y)) => {
                if x.len() != y.len() { return Ok(false); }
                for (a, b) in x.iter().zip(y.iter()) {
                    if !self.equal(a, b)? { return Ok(false); }
                }
                Ok(true)
            }
            (Value::Record(x), Value::Record(y)) => {
                // Identical static types guarantee identical keys in sorted order.
                for (a, b) in x.fields.values().zip(y.fields.values()) {
                    if !self.equal(a, b)? { return Ok(false); }
                }
                Ok(true)
            }
            (Value::Tagged(_, x, a), Value::Tagged(_, y, b)) if x == y => {
                match (a, b) {
                    (Some(a), Some(b)) => self.equal(a, b),
                    (None, None) => Ok(true),
                    _ => Ok(false),
                }
            }
            (Value::Tagged(..), _) | (_, Value::Tagged(..)) => Ok(false),
            _ => Ok(a == b),
        }
    }

    fn value(&mut self, expr: &Expr, env: &Values) -> Check<Value> {
        use Value::{Bool, Int};
        let (op, a, b, at) = match expr {
            Expr::Literal(Value::Tagged(ty, name, None)) =>
                return Ok(Value::Tagged(ty.substitute(&self.type_args), name.clone(), None)),
            Expr::Literal(x) => return Ok(x.clone()),
            Expr::Local(name) => return Ok(env[name].clone()),
            Expr::Field(base, key) => {
                return match self.eval(base, env)? {
                    Value::Record(r) => Ok(r.fields[key].clone()),
                    Value::Domain(_, n) if key == "value" => Ok(Int(n)),
                    _ => Err(self.fault("invalid field")),
                };
            }
            Expr::Domain(name, expr, at) => {
                let Int(n) = self.eval(expr, env)? else { return Err(self.fault("expected Int")) };
                return self.program.checked_domain(name, n, *at);
            }
            Expr::Satisfies(value, name, evidence, at) => {
                let Int(n) = self.eval(value, env)? else { return Err(self.fault("expected Int")) };
                let rule = &self.program.constraints[name];
                let mut pass = n >= rule.minimum && n <= rule.maximum;
                if let Some(field) = evidence {
                    let Int(trusted) = self.eval(field, env)? else {
                        return Err(self.fault("expected trusted Int"));
                    };
                    pass &= n == trusted;
                }
                self.note(*at, "Constraint", if pass { "Pass" } else { "Fail" });
                return Ok(Bool(pass));
            }
            Expr::Call(name, args, at, types) => {
                // Evaluate arguments in the caller's type environment. Only the
                // callee's constructors should see the newly supplied bindings.
                let values = args.iter().map(|e| self.eval(e, env)).collect::<Check<Vec<_>>>()?;
                let resolved = types.iter().map(|t| t.substitute(&self.type_args)).collect();
                let caller = std::mem::replace(&mut self.type_args, resolved);
                let result = self.call(name, values, *at);
                self.type_args = caller;
                return result;
            }
            Expr::Builtin(name, args, at) => {
                let values = args.iter().map(|e| self.eval(e, env)).collect::<Check<Vec<_>>>()?;
                return builtins::apply(name, &values, *at);
            }
            Expr::Tag(ty, name, expr) => {
                let payload = Arc::new(self.eval(expr, env)?);
                return Ok(Value::Tagged(ty.substitute(&self.type_args), name.clone(), Some(payload)));
            }
            Expr::Construct(make) => return Ok(Value::Record(Arc::new(self.make(make, env)?))),
            Expr::List(ty, items) => {
                let values = items.iter().map(|e| self.eval(e, env)).collect::<Check<Vec<_>>>()?;
                return Ok(Value::List(ty.substitute(&self.type_args), values.into()));
            }
            Expr::Recover(attempt, fallback, at) => {
                // Only explicit typed absence/failure is recoverable. Errors from
                // evaluating either expression, including budget faults, propagate.
                let Value::Tagged(_, tag, payload) = self.eval(attempt, env)? else {
                    return Err(self.fault("invalid recovery operand"));
                };
                self.note(*at, "Recover", &tag);
                return match (tag.as_str(), payload) {
                    ("Some" | "Ok", Some(v)) => Ok(v.as_ref().clone()),
                    ("None" | "Err", _) => self.eval(fallback, env),
                    _ => Err(self.fault("invalid recovery tag")),
                };
            }
            Expr::Not(x) => return Ok(Bool(!self.truth(x, env)?)),
            Expr::Neg(x, at) => {
                let Int(n) = self.eval(x, env)? else { return Err(self.fault("expected Int")); };
                return n.checked_neg().map(Int)
                    .ok_or_else(|| Diagnostic::new("ST202", *at, *at + 1, "integer overflow"));
            }
            Expr::Binary("&&", a, b, _) => return Ok(Bool(self.truth(a, env)? && self.truth(b, env)?)),
            Expr::Binary("||", a, b, _) => return Ok(Bool(self.truth(a, env)? || self.truth(b, env)?)),
            Expr::Binary(op, a, b, at) => (*op, self.eval(a, env)?, self.eval(b, env)?, *at),
        };
        if matches!(op, "==" | "!=") {
            let equal = self.equal(&a, &b)?;
            if let Some(observation) = &mut self.scenario {
                observation.compared(at, &a);
            }
            return Ok(Bool(if op == "==" { equal } else { !equal }));
        }
        if let (Int(x), Int(y)) = (&a, &b) {
            if matches!(op, "/" | "%") && *y == 0 {
                return Err(Diagnostic::new("ST202", at, at + 1, "zero divisor"));
            }
            let result = match op {
                "+" => Some(x.checked_add(*y)),
                "-" => Some(x.checked_sub(*y)),
                "*" => Some(x.checked_mul(*y)),
                "/" => Some(x.checked_div(*y)),
                "%" => Some(x.checked_rem(*y)),
                _ => None,
            };
            if let Some(checked) = result {
                return checked.map(Int)
                    .ok_or_else(|| Diagnostic::new("ST202", at, at + 1, "integer overflow"));
            }
        }
        let (a, b) = match (a, b) {
            (Int(x), Int(y)) => (x, y),
            (Value::Domain(first, x), Value::Domain(second, y)) if first == second => (x, y),
            _ => return Err(self.fault("invalid comparison")),
        };
        Ok(Bool(match op {
            "<" => a < b,
            ">" => a > b,
            "<=" => a <= b,
            ">=" => a >= b,
            _ => return Err(self.fault("invalid comparison")),
        }))
    }
}

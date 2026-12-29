//! Opt-in classification of a single trusted input and its derived outputs.
//! A host chooses the verified origin and the actual receiver out of band.
use super::compiler::{error, Check, Cursor};
use super::*;

#[derive(Debug)]
pub struct Handoff {
    pub function: String,
    pub source: String,
    pub destination: String,
    pub input: String,
    pub output: String,
    sensitive: BTreeSet<String>,
}

impl Handoff {
    pub(super) fn public_output(&self) -> bool { self.sensitive.is_empty() }
}

/// Keep the checked source and receiver with the result. No transport occurs.
pub struct Delivery<'a> {
    route: &'a Handoff,
    value: Data,
}

impl std::fmt::Debug for Delivery<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Delivery").field("route", self.route).finish_non_exhaustive()
    }
}

impl Delivery<'_> {
    pub fn route(&self) -> &Handoff { self.route }
    pub fn data(&self) -> &Data { &self.value }
    pub fn sensitive_fields(&self) -> impl Iterator<Item = &str> {
        self.route.sensitive.iter().map(String::as_str)
    }

    // Only drop the route metadata for a fully public guard argument.
    pub(super) fn into_public_data(self) -> Option<Data> {
        self.route.public_output().then_some(self.value)
    }
}

impl Program {
    pub fn handoff(&self) -> Option<&Handoff> { self.handoff.as_ref() }

    /// Expose both concrete schemas without making the private helpers callable.
    pub fn handoff_signature(&self) -> Option<(Schema, Schema)> {
        let route = self.handoff()?;
        let function = self.functions.get(&route.function)?;
        Some((self.schema(&function.params[0].1), self.schema(&function.output)))
    }

    /// Use only authenticated host metadata, never strings from an agent's payload.
    /// Reject mismatches before inspecting input. No ordinary eval or trace entry
    /// is exposed by a handoff program, including its private helper functions.
    pub fn handoff_data(
        &self, function: &str, source: &str, destination: &str, input: Data,
    ) -> Result<Delivery<'_>, EvalError> {
        let route = self.handoff().filter(|route| {
            route.function == function && route.source == source && route.destination == destination
        }).ok_or_else(|| EvalError::Input(Diagnostic::new(
            "ST342", 0, 0, "handoff does not match the approved source, function and destination",
        )))?;
        let value = self.evaluate_unary(function, &self.functions[function], input)?;
        Ok(Delivery { route, value })
    }
}

pub(super) fn check(c: &mut Cursor<'_>, p: &Program) -> Check<Handoff> {
    let site = c.cur();
    let function = c.name()?;
    c.expect("from")?;
    let source = c.name()?;
    c.expect("to")?;
    let destination = c.name()?;
    if !c.end() {
        return Err(error(c.cur(), "ST340", "the handoff must be the final declaration"));
    }
    if !p.agents.is_empty() || !p.tools.is_empty() || !p.flows.is_empty()
        || p.functions.values().any(|f| f.workflow)
    {
        return Err(error(site, "ST340", "a handoff cannot include agents, tools or workflows"));
    }
    let f = p.entry(&function)
        .ok_or_else(|| error(site, "ST340", "unknown handoff function"))?;
    let ([(param, Type::Record(input))], Type::Record(output)) = (f.params.as_slice(), &f.output) else {
        return Err(error(site, "ST340", "handoff requires one record input and a record output"));
    };
    let fields: Map<bool> = p.types[input].iter().map(|(name, ty)| {
        (name.clone(), marked(p, input, name) || classified(p, ty))
    }).collect();
    // A receiver consumes top-level labels. Never let an unlabelled envelope
    // hide a sensitive member, even when the value originated in a literal.
    let mut sensitive = BTreeSet::new();
    for (field, ty) in &p.types[output] {
        if marked(p, output, field) {
            sensitive.insert(field.clone());
        } else if classified(p, ty) {
            return Err(error(site, "ST341",
                format!("{output}.{field} contains sensitive fields, mark the outer field sensitive")));
        }
    }
    let route = Handoff {
        function, source, destination, input: input.clone(), output: output.clone(), sensitive,
    };
    let locals = Map::from([(param.clone(), fields.values().any(|v| *v))]);
    FlowCheck { param, fields, route: &route, site: site.start }.block(&f.body, locals, false)?;
    Ok(route)
}

fn marked(p: &Program, record: &str, field: &str) -> bool {
    p.labels.contains(&(record.to_owned(), field.to_owned()))
}

// Nested ingress records are one unit, including inside an enum or a list.
// Shape checking bounds this walk before a function can be declared.
fn classified(p: &Program, ty: &Type) -> bool {
    match ty {
        Type::Record(name) | Type::Applied(name, _) => p.record_schema(ty).iter()
            .any(|(field, inner)| marked(p, name, field) || classified(p, inner)),
        Type::Enum(_) | Type::AppliedEnum(..) => p.cases(ty).is_none_or(|cases|
            cases.values().flatten().any(|inner| classified(p, inner))),
        Type::List(item) | Type::Optional(item) => classified(p, item),
        Type::Result(ok, err) => classified(p, ok) || classified(p, err),
        Type::Text | Type::Bool | Type::Int | Type::Domain(_) => false,
        Type::Parameter(_) => true,
    }
}

struct FlowCheck<'a> {
    param: &'a str,
    fields: Map<bool>,
    route: &'a Handoff,
    site: usize,
}

impl FlowCheck<'_> {
    // Only a direct projection from the immutable original input can split a
    // mixed record. All other aggregates, aliases and calls join their inputs.
    // Helpers are closed pure functions with no other source of host data.
    fn secret(&self, expr: &Expr, locals: &Map<bool>) -> bool {
        let secret = |e: &Expr| self.secret(e, locals);
        match expr {
            Expr::Literal(_) => false,
            Expr::Local(name) => locals.get(name).copied().unwrap_or(true),
            Expr::Field(value, field) if matches!(value.as_ref(), Expr::Local(n) if n == self.param) =>
                self.fields.get(field).copied().unwrap_or(true),
            Expr::Domain(_, value, _) | Expr::Field(value, _) | Expr::Tag(_, _, value)
                | Expr::Neg(value, _) | Expr::Not(value) => secret(value),
            Expr::Call(_, args, ..) | Expr::Builtin(_, args, _) | Expr::List(_, args) =>
                args.iter().any(secret),
            Expr::Construct(make) => make.fields.iter().any(|(_, expr)| secret(expr)),
            Expr::Recover(a, b, _) | Expr::Binary(_, a, b, _) => secret(a) || secret(b),
            Expr::Satisfies(value, _, evidence, _) => secret(value) || evidence.as_deref().is_some_and(secret),
        }
    }

    fn block(&self, block: &Block, mut locals: Map<bool>, mut control: bool) -> Check<()> {
        for stmt in block {
            match stmt {
                Statement::Bind(name, value) => {
                    locals.insert(name.clone(), control || self.secret(value, &locals));
                }
                Statement::Release(name) => { locals.remove(name); }
                Statement::Set(..) | Statement::For { .. } => {
                    return Err(Diagnostic::new("ST340", self.site, self.site + 1,
                        "move mutation and loops into a pure helper with explicit inputs"));
                }
                Statement::Assert(value, at) => {
                    if control || self.secret(value, &locals) {
                        return Err(Diagnostic::new("ST341", *at, *at + 1,
                            "a sensitive condition cannot control a handoff assertion"));
                    }
                }
                Statement::If(value, yes, no, _) => {
                    // A branch can return early. Keep control dependence on fallthrough.
                    control |= self.secret(value, &locals);
                    self.block(yes, locals.clone(), control)?;
                    self.block(no, locals.clone(), control)?;
                }
                Statement::Match(value, arms, _) => {
                    control |= self.secret(value, &locals);
                    for (binding, body) in arms.values() {
                        let mut arm = locals.clone();
                        if let Some(name) = binding { arm.insert(name.clone(), control); }
                        self.block(body, arm, control)?;
                    }
                }
                Statement::Return(value, at) => {
                    let Expr::Construct(make) = value else {
                        return Err(Diagnostic::new("ST340", *at, *at + 1,
                            "construct the handoff result explicitly with return new"));
                    };
                    for (name, expr) in &make.fields {
                        if !self.route.sensitive.contains(name) && (control || self.secret(expr, &locals)) {
                            return Err(Diagnostic::new("ST341", *at, *at + 1,
                                format!("sensitive input can reach {}.{name}, mark the field sensitive or remove the dependency", self.route.output)));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

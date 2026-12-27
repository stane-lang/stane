use super::*;
use crate::lexer::{Kind, Token};

pub(super) type Check<T> = Result<T, Diagnostic>;
pub(super) struct Cursor<'a>(pub(super) &'a [Token<'a>]);

pub(super) fn error(t: Token<'_>, code: &'static str, msg: impl Into<String>) -> Diagnostic {
    Diagnostic::new(code, t.start, t.end, msg)
}

impl<'a> Cursor<'a> {
    pub(super) fn cur(&self) -> Token<'a> {
        self.0[0] // The lexer always appends EOF. No method consumes it.
    }

    pub(super) fn take(&mut self, text: &str) -> bool {
        if self.cur().text != text || self.cur().kind == Kind::Eof {
            return false;
        }
        self.0 = &self.0[1..];
        true
    }

    pub(super) fn expect(&mut self, word: &str) -> Check<()> {
        if !self.take(word) {
            return Err(error(self.cur(), "ST101", format!("expected {word}")));
        }
        Ok(())
    }

    pub(super) fn end(&self) -> bool {
        self.cur().kind == Kind::Eof
    }

    pub(super) fn token(&mut self, kind: Kind, label: &str) -> Check<Token<'a>> {
        let t = self.cur();
        if t.kind != kind || kind == Kind::Eof {
            return Err(error(t, "ST101", format!("expected {label}")));
        }
        self.0 = &self.0[1..];
        Ok(t)
    }

    pub(super) fn name(&mut self) -> Check<String> {
        let t = self.token(Kind::Ident, "identifier")?;
        if matches!(t.text, "type" | "workflow" | "tool" | "new" | "managed" | "policy"
            | "assert" | "perform" | "Int" | "Bool" | "Receipt"
            | "fn" | "enum" | "if" | "else" | "match"
            | "Option" | "Result" | "Some" | "None" | "Ok" | "Err"
            | "List" | "for" | "in" | "var" | "set" | "and" | "or" | "not")
        {
            return Err(error(t, "ST110", "reserved name"));
        }
        Ok(t.text.to_owned())
    }

    fn record_type(&mut self, p: &Program) -> Check<String> {
        let t = self.cur();
        let name = p.resolve(self.name()?);
        if !p.types.contains_key(&name) {
            return Err(error(t, "ST110", format!("unknown record type {name}")));
        }
        Ok(name)
    }

    fn signature(&mut self, p: &Program) -> Check<(String, String)> {
        self.expect("(")?;
        let param = self.name()?;
        self.expect(":")?;
        let ty = self.record_type(p)?;
        self.expect(")")?;
        self.expect("->")?;
        Ok((param, ty))
    }

    fn fields(&mut self, p: &mut Program, owner: &str) -> Check<Map<Type>> {
        self.expect("{")?;
        let mut fields = Map::new();
        loop {
            let t = self.cur();
            let marked = self.cur().text == "sensitive"
                && self.0.get(1).is_some_and(|t| t.text != ":");
            if marked { self.expect("sensitive")?; }
            let name = self.name()?;
            if owner == "Facts" { p.guard_sites.facts.insert(name.clone(), t.start); }
            self.expect(":")?;
            let ty = self.ty(p)?;
            if marked { p.labels.insert((owner.to_owned(), name.clone())); }
            if fields.insert(name, ty).is_some() {
                return Err(error(t, "ST110", "duplicate field"));
            }
            if fields.len() > 32 {
                return Err(error(t, "ST130", "at most 32 fields per record"));
            }
            if self.take("}") {
                return Ok(fields);
            }
            self.expect(",")?;
        }
    }

    fn agent(&mut self, p: &Program) -> Check<Agent> {
        let (param, input) = self.signature(p)?;
        let output = self.record_type(p)?;
        self.expect("{")?;
        self.expect("return")?;
        let vars = Symbols::from([(param.clone(), Type::Record(input.clone()))]);
        let t = self.cur();
        let result = self.make(p, Some(&vars))?;
        if result.ty != Type::Record(output) {
            return Err(error(t, "ST120", "wrong agent return type"));
        }
        self.expect("}")?;
        Ok(Agent { param, input, result })
    }

    fn tool(&mut self, p: &Program) -> Check<Tool> {
        let (param, input) = self.signature(p)?;
        for word in ["Receipt", "=", "managed", "("] {
            self.expect(word)?;
        }
        let route = self.token(Kind::Str, "logical destination/operation")?;
        let path = &route.text[1..route.text.len() - 1];
        let valid = |s: &str| (1..=48).contains(&s.len())
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        let (dest, op) = path.split_once('/').filter(|(d, o)| valid(d) && valid(o))
            .ok_or_else(|| error(route, "ST110", "expected two simple binding components"))?;
        self.expect(")")?;
        self.expect("key")?;
        let t = self.cur();
        let key = self.name()?;
        self.expect("category")?;
        let category = self.name()?;
        let fields = &p.types[&input];
        if key == category || fields.get(&key) != Some(&Type::Text)
            || fields.get(&category) != Some(&Type::Text)
        {
            return Err(error(t, "ST120", "key and category require distinct Text fields"));
        }
        let mut guards = Vec::new();
        if self.take("{") {
            let vars = Symbols::from([(param.clone(), Type::Record(input.clone()))]);
            loop {
                self.expect("requires")?;
                guards.push(self.condition(p, &vars)?);
                if self.take("}") {
                    break;
                }
            }
        }
        Ok(Tool {
            param, input, key, category, guards,
            destination: dest.to_owned(), operation: op.to_owned(),
        })
    }

    pub(super) fn limit(&mut self, label: &str, max: usize) -> Check<usize> {
        self.expect(label)?;
        let t = self.token(Kind::Uint, "positive integer limit")?;
        t.text.parse().ok().filter(|v| (1..=max).contains(v))
            .ok_or_else(|| error(t, "ST130", format!("{label} must be in 1..={max}")))
    }

    fn rights(&mut self, p: &Program) -> Check<BTreeSet<String>> {
        self.expect("allow")?;
        self.expect("{")?;
        let mut allowed = BTreeSet::new();
        loop {
            let t = self.cur();
            let name = self.name()?;
            if p.agents.contains_key(&name) {
                self.expect(".")?;
                self.expect("ask")?;
            } else if !p.tools.contains_key(&name) {
                return Err(error(t, "ST110", "unknown agent or tool"));
            }
            if !allowed.insert(name) {
                return Err(error(t, "ST110", "duplicate permission"));
            }
            if self.take("}") {
                return Ok(allowed);
            }
            self.expect(",")?;
        }
    }

    fn flow(&mut self, p: &Program, param: String, input: String) -> Check<Flow> {
        self.expect("Receipt")?;
        self.expect("{")?;
        self.expect("policy")?;
        let policy = self.name()?;
        let allowed = self.rights(p)?;
        let mut used = BTreeSet::new();
        self.expect("budget")?;
        self.expect("{")?;
        let mut calls = self.limit("calls", 16)?;
        let input_budget = self.limit("input", 65_536)?;
        let output_budget = self.limit("output", 65_536)?;
        self.expect("}")?;

        // Single assignment, no loops or branches. Every call is statically known.
        let mut vars = Symbols::from([(param.clone(), Type::Record(input.clone()))]);
        let mut steps = Vec::new();
        let (tool, argument) = loop {
            let start = self.cur();
            if steps.len() >= 64 {
                return Err(error(start, "ST130", "at most 64 steps including perform"));
            }
            if self.take("assert") {
                steps.push(Step::Assert(self.condition(p, &vars)?, start.start));
                continue;
            }
            self.expect("let")?;
            let t = self.cur();
            let result = self.name()?;
            if vars.contains_key(&result) {
                return Err(error(t, "ST110", "duplicate local binding"));
            }
            self.expect("=")?;
            if !matches!(self.cur().text, "ask" | "perform") {
                let (ty, expr) = self.expr(p, &vars)?;
                vars.insert(result.clone(), ty);
                steps.push(Step::Bind(result, expr));
                continue;
            }
            let ask = self.take("ask");
            if !ask {
                self.expect("perform")?;
            }
            let name_token = self.cur();
            let name = self.name()?;
            if !allowed.contains(&name) {
                return Err(error(name_token, "ST130", "missing permission for effect"));
            }
            used.insert(name.clone());
            calls = calls.checked_sub(1)
                .ok_or_else(|| error(name_token, "ST130", "call budget exhausted"))?;
            let (expected, output) = if ask {
                let agent = p.agents.get(&name)
                    .ok_or_else(|| error(name_token, "ST120", "expected agent"))?;
                self.expect("<")?;
                let ty = self.cur();
                let label = self.record_type(p)?;
                if Type::Record(label.clone()) != agent.result.ty {
                    return Err(error(ty, "ST120", "wrong ask result type"));
                }
                self.expect(">")?;
                (&agent.input, Some(label))
            } else {
                let tool = p.tools.get(&name)
                    .ok_or_else(|| error(name_token, "ST120", "expected tool"))?;
                if p.types[&input].get(&tool.key) != Some(&Type::Text) {
                    return Err(error(name_token, "ST120", "workflow input needs the tool's Text key"));
                }
                (&tool.input, None)
            };
            self.expect("(")?;
            let t = self.cur();
            let arg = self.name()?;
            if vars.get(&arg) != Some(&Type::Record(expected.clone())) {
                return Err(error(t, "ST120", format!("expected a value of type {expected}")));
            }
            self.expect(")")?;
            if let Some(label) = output {
                vars.insert(result.clone(), Type::Record(label));
                steps.push(Step::Ask { result, role: name, argument: arg });
            } else {
                self.expect("return")?;
                self.expect(&result)?;
                self.expect("}")?;
                break (name, arg);
            }
        };
        if used != allowed {
            return Err(error(self.cur(), "ST130", "unused permission in workflow"));
        }
        Ok(Flow { param, input, policy, steps, tool, argument, input_budget, output_budget })
    }
}

pub(crate) fn compile_tokens(tokens: &[Token<'_>]) -> Check<Program> {
    let mut c = Cursor(tokens);
    c.expect("stane")?;
    if !c.take("\"next\"") {
        return Err(error(c.cur(), "ST102", "typed programs require edition \"next\""));
    }
    if matches!(c.cur().text, "import" | "module") {
        return Err(error(c.cur(), "ST140", "modules need a file path, use program::load"));
    }
    let mut p = Program::default();
    declarations(&mut c, &mut p, "", false, false)?;
    Ok(p)
}

// Compile each file exactly once, after its dependencies. The caller fills
// scope with the explicitly imported names. Only published names leave here.
pub(super) fn declarations(
    c: &mut Cursor<'_>, p: &mut Program, owner: &str, modular: bool, task_prefix: bool,
) -> Check<BTreeSet<String>> {
    let library = !owner.is_empty();
    let mut exports = BTreeSet::new();
    let before = p.functions.len() + p.flows.len() + p.tests.len();
    while !c.end() {
        let t = c.cur();
        if p.domains.len() + p.constraints.len() + p.checks.len() + p.types.len() + p.templates.len() + p.enums.len() + p.functions.len() + p.agents.len()
            + p.tools.len() + p.flows.len() + p.tests.len() >= 128
        {
            return Err(error(t, "ST130", "at most 128 declarations including tests"));
        }
        if c.take("test") {
            let test = c.test_case(p, owner)?;
            p.tests.push(test);
            continue;
        }
        if !library && c.take("scenario") {
            let test = c.scenario(p)?;
            p.tests.push(test);
            continue;
        }
        if p.guard.is_some() {
            return Err(error(t, "ST180", "only tests or scenarios may follow a guard"));
        }
        if c.take("handoff") {
            if modular || task_prefix {
                return Err(error(t, "ST340", "a handoff needs a stand-alone pure program"));
            }
            p.handoff = Some(handoff::check(c, p)?);
            break;
        }
        let public = library && c.take("pub");
        let t = c.cur();
        if library && !matches!(t.text, "unit" | "type" | "enum" | "fn" | "constraint" | "guard") {
            return Err(error(t, "ST140", "libraries may export pure definitions, constraints and guard checks"));
        }
        if modular && matches!(t.text, "agent" | "tool") {
            return Err(error(t, "ST140", "imports cannot grant an agent or tool"));
        }
        if !matches!(t.text, "unit" | "type" | "enum" | "fn" | "agent" | "tool" | "workflow" | "guard" | "constraint") {
            return Err(error(t, "ST101", "expected a declaration, constraint, guard, test or scenario"));
        }
        c.take(t.text);
        let id = c.cur();
        let name = c.name()?;
        if builtins::known(&name) {
            return Err(error(id, "ST110", "built-in function name is reserved"));
        }
        if p.scope.contains_key(&name) {
            return Err(error(id, "ST110", "duplicate declaration or import"));
        }
        let local = name;
        let name = if library { format!("{owner}::{local}") } else { local.clone() };
        if public { exports.insert(local.clone()); }
        p.scope.insert(local, name.clone());
        match t.text {
            "unit" => {
                p.domains.insert(name, (i64::MIN, i64::MAX));
            }
            "type" if c.take("=") => {
                p.domains.insert(name, c.domain_bounds()?);
            }
            "type" if c.take("<") => {
                p.parameters = c.parameters(p)?;
                let fields = c.fields(p, &name)?;
                let count = p.parameters.len();
                p.parameters.clear();
                p.templates.insert(name, (count, fields));
            }
            "type" => {
                let fields = c.fields(p, &name)?;
                p.types.insert(name.clone(), fields);
                p.check_shape(&Type::Record(name), id)?;
            }
            "enum" => {
                if c.take("<") { p.parameters = c.parameters(p)?; }
                let (variants, payloads) = c.variants(p, &name)?;
                let count = p.parameters.len();
                p.parameters.clear();
                p.enums.insert(name.clone(), variants);
                if !payloads.is_empty() {
                    p.payloads.insert(name.clone(), payloads);
                }
                let ty = if count == 0 {
                    Type::Enum(name)
                } else {
                    p.enum_arity.insert(name.clone(), count);
                    Type::AppliedEnum(name, (0..count).map(Type::Parameter).collect())
                };
                p.check_shape(&ty, id)?;
            }
            "constraint" => {
                let constraint = c.constraint()?;
                p.constraints.insert(name, constraint);
            }
            "guard" if library => {
                if !public { return Err(error(id, "ST220", "a library guard must be public")); }
                c.library_guard(p, name)?;
            }
            "guard" => c.guard(p, name, id)?,
            "fn" => c.define_function(p, name)?,
            "agent" => {
                let agent = c.agent(p)?;
                p.agents.insert(name, agent);
            }
            "tool" => {
                let tool = c.tool(p)?;
                p.tools.insert(name, tool);
            }
            _ => {
                let (param, input) = c.signature(p)?;
                if c.cur().text == "Receipt" {
                    if modular {
                        return Err(error(c.cur(), "ST140", "managed workflows require a single file"));
                    }
                    let flow = c.flow(p, param, input)?;
                    p.flows.insert(name, flow);
                } else {
                    let f = c.pure_workflow(p, param, input)?;
                    p.functions.insert(name, f);
                }
            }
        }
    }
    if !p.labels.is_empty() && (!p.tools.is_empty() || !p.agents.is_empty() || !p.flows.is_empty()) {
        return Err(error(c.cur(), "ST190", "managed tools cannot carry sensitive annotations"));
    }
    if library && exports.is_empty() {
        return Err(error(c.cur(), "ST140", "library must publish at least one declaration"));
    }
    if !library && !task_prefix && p.functions.len() + p.flows.len() + p.tests.len() == before {
        return Err(error(c.cur(), "ST101", "program requires a function, workflow or test"));
    }
    // An importing task still has signatures and pure calls to resolve.
    if !task_prefix { p.scope.clear(); }
    Ok(exports)
}

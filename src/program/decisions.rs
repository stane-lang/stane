//! Type checking for the tool-free subset. Only earlier pure functions and
//! decision workflows are in the call table. No broker capability is available.
use super::compiler::{error, Check, Cursor};
use super::loans::Loans;
use super::*;
use crate::lexer::Kind;

impl Cursor<'_> {
    pub(super) fn ty(&mut self, p: &Program) -> Check<Type> {
        let at = self.cur();
        let ty = self.nested_type(p, 1)?;
        p.check_shape(&ty, at)?;
        Ok(ty)
    }

    pub(super) fn nested_type(&mut self, p: &Program, depth: usize) -> Check<Type> {
        if depth > 12 {
            return Err(error(self.cur(), "ST130", "type nesting exceeds 12"));
        }
        let name = self.cur().text;
        if matches!(name, "List" | "Option" | "Result") {
            self.take(name);
            self.expect("<")?;
            let item = Arc::new(self.nested_type(p, depth + 1)?);
            let ty = match name {
                "List" => Type::List(item),
                "Option" => Type::Optional(item),
                _ => {
                    self.expect(",")?;
                    Type::Result(item, Arc::new(self.nested_type(p, depth + 1)?))
                }
            };
            self.expect(">")?;
            return Ok(ty);
        }
        self.item_type(p, depth)
    }

    fn item_type(&mut self, p: &Program, depth: usize) -> Check<Type> {
        let t = self.cur();
        if self.take("Text") {
            return Ok(Type::Text);
        }
        if self.take("Int") {
            return Ok(Type::Int);
        }
        if self.take("Bool") {
            return Ok(Type::Bool);
        }
        let local = self.name()?;
        if let Some(slot) = p.parameters.iter().position(|s| *s == local) {
            return Ok(Type::Parameter(slot));
        }
        let name = p.resolve(local);
        if p.types.contains_key(&name) || p.templates.contains_key(&name) {
            self.record_instance(p, name, depth)
        } else if p.enums.contains_key(&name) {
            self.enum_instance(p, name, depth)
        } else if p.domains.contains_key(&name) {
            Ok(Type::Domain(name))
        } else {
            Err(error(t, "ST120", format!("unknown type {name}")))
        }
    }

    pub(super) fn variants(&mut self, p: &mut Program, owner: &str) -> Check<(BTreeSet<String>, Map<Type>)> {
        let mut payloads = Map::new();
        self.expect("{")?;
        let mut names = BTreeSet::new();
        loop {
            let t = self.cur();
            let label = self.case_name()?;
            if owner == "Reason" { p.guard_sites.reasons.insert(label.clone(), t.start); }
            if !names.insert(label.clone()) {
                return Err(error(t, "ST110", "duplicate enum variant"));
            }
            if self.take("(") {
                payloads.insert(label, self.ty(p)?);
                self.expect(")")?;
            }
            if names.len() > 64 {
                return Err(error(t, "ST130", "more than 64 variants"));
            }
            if self.take("}") { break; }
            self.expect(",")?;
            if self.take("}") { break; }
        }
        Ok((names, payloads))
    }

    pub(super) fn function(&mut self, p: &Program) -> Check<Function> {
        self.expect("(")?;
        let mut params = Vec::new();
        let mut vars = Symbols::new();
        if !self.take(")") {
            loop {
                let t = self.cur();
                let name = self.name()?;
                self.expect(":")?;
                let ty = self.ty(p)?;
                if vars.insert(name.clone(), ty.clone()).is_some() {
                    return Err(error(t, "ST110", "duplicate parameter"));
                }
                params.push((name, ty));
                if params.len() > 16 {
                    return Err(error(t, "ST130", "more than 16 parameters"));
                }
                if self.take(")") { break; }
                self.expect(",")?;
            }
        }
        self.expect("->")?;
        let output = self.ty(p)?;
        self.pure_body(p, params, vars, output, false)
    }

    pub(super) fn pure_workflow(
        &mut self, p: &Program, param: String, input: String,
    ) -> Check<Function> {
        let at = self.cur();
        let output = self.ty(p)?;
        if !matches!(output, Type::Enum(_) | Type::AppliedEnum(..)) {
            return Err(error(at, "ST120", "a decision workflow must return an enum"));
        }
        let arg = (param, Type::Record(input));
        self.pure_body(p, vec![arg.clone()], Symbols::from([arg]), output, true)
    }

    fn pure_body(
        &mut self, p: &Program, params: Vec<(String, Type)>, vars: Symbols,
        output: Type, workflow: bool,
    ) -> Check<Function> {
        let start = self.cur();
        let (body, complete) = self.block(p, vars, BTreeSet::new(), Some(&output), 0, &mut Loans::default())?;
        if !complete {
            return Err(error(start, "ST120", "every path must return a value"));
        }
        Ok(Function { params, output, body, workflow })
    }

    pub(super) fn test_case(&mut self, p: &Program, owner: &str) -> Check<Test> {
        let at = self.cur();
        let name = self.string()?;
        if name.trim().is_empty() || name.len() > 160 || name.chars().any(char::is_control) {
            return Err(error(at, "ST110", "expected a single-line test name of 1–160 bytes"));
        }
        let name = if owner.is_empty() { name } else { format!("{owner}::{name}") };
        if p.tests.iter().any(|t| t.name == name) {
            return Err(error(at, "ST110", "duplicate test name"));
        }
        let (body, _) = self.block(p, Symbols::new(), BTreeSet::new(), None, 0, &mut Loans::default())?;
        Ok(Test { scenario: false, name, start: at.start, body })
    }

    // The second result denotes a guaranteed return on all paths through this block.
    fn block(
        &mut self, p: &Program, mut vars: Symbols, mut mutable: BTreeSet<String>,
        output: Option<&Type>, depth: usize, loans: &mut Loans,
    ) -> Check<(Block, bool)> {
        if depth > 16 {
            return Err(error(self.cur(), "ST130", "block nesting exceeds 16"));
        }
        self.expect("{")?;
        let mut body = Block::new();
        let mut complete = false;
        loop {
            let at = self.cur();
            if self.take("}") {
                loans.check_exit(at, Some(depth))?;
                break;
            }
            if complete {
                return Err(error(at, "ST130", "unreachable statement after return"));
            }
            if body.len() >= 128 {
                return Err(error(at, "ST130", "more than 128 statements in one block"));
            }
            let stmt = if self.take("borrow") {
                loans.borrow(self, &mut vars, depth)?
            } else if self.take("release") {
                loans.release(self, &mut vars)?
            } else if self.take("let") || self.take("var") {
                let name = self.name()?;
                let annotation = if self.take(":") { Some(self.ty(p)?) } else { None };
                self.expect("=")?;
                let (ty, value) = self.expr_expected(p, &vars, annotation.as_ref())?;
                if annotation.as_ref().is_some_and(|declared| *declared != ty) {
                    return Err(error(at, "ST120", "local type does not match its value"));
                }
                if vars.insert(name.clone(), ty).is_some() {
                    return Err(error(at, "ST110", "duplicate or shadowed binding"));
                }
                if at.text == "var" {
                    mutable.insert(name.clone());
                }
                Statement::Bind(name, value)
            } else if self.take("set") {
                let target = self.cur();
                let name = self.name()?;
                let ty = vars.get(&name)
                    .ok_or_else(|| error(target, "ST110", "unknown assignment target"))?;
                loans.check_update(target, &name)?;
                if !mutable.contains(&name) {
                    return Err(error(target, "ST120", "only a var binding can be reassigned"));
                }
                self.expect("=")?;
                let (actual, value) = self.expr_expected(p, &vars, Some(ty))?;
                if &actual != ty {
                    return Err(error(target, "ST120", "assignment changes the variable's type"));
                }
                Statement::Set(name, value)
            } else if self.take("for") {
                let binding = self.cur();
                let name = self.name()?;
                self.expect("in")?;
                let (ty, items) = self.expr(p, &vars)?;
                let Type::List(element) = ty else {
                    return Err(error(at, "ST120", "for requires a list"));
                };
                let limit = self.limit("limit", 65_536)?;
                let mut locals = vars.clone();
                if locals.insert(name.clone(), element.as_ref().clone()).is_some() {
                    return Err(error(binding, "ST110", "loop variable shadows an existing binding"));
                }
                // Even a nonempty literal does not make a loop a guaranteed return.
                let mut iteration = loans.clone();
                let (body, returns) = self.block(p, locals, mutable.clone(), output, depth + 1, &mut iteration)?;
                // The zero-iteration path keeps every outside loan. Each back
                // edge must leave exactly that state for the next iteration.
                if !returns && iteration != *loans {
                    return Err(error(at, "ST185", "a loop cannot consume an outer loan on a continuing path"));
                }
                Statement::For { name, items, limit, body, at: at.start }
            } else if self.take("return") {
                let expected = output.ok_or_else(|| error(at, "ST120", "tests cannot return"))?;
                loans.check_exit(at, None)?;
                let (actual, expr) = self.expr_expected(p, &vars, Some(expected))?;
                if actual != *expected {
                    return Err(error(at, "ST120", format!("expected {expected:?}, got {actual:?}")));
                }
                complete = true;
                Statement::Return(expr, at.start)
            } else if self.take("assert") {
                Statement::Assert(self.condition(p, &vars)?, at.start)
            } else if self.take("if") {
                let (stmt, returns) = self.branch(p, &mut vars, &mutable, output, depth + 1, loans)?;
                complete = returns;
                stmt
            } else if self.take("match") {
                let (ty, value) = self.expr(p, &vars)?;
                let mut remaining = p.cases(&ty).ok_or_else(||
                    error(at, "ST120", "match requires an enum, Option or Result"))?;
                self.expect("{")?;
                let mut arms = Map::new();
                let mut joined = None;
                complete = true;
                while !self.take("}") {
                    let arm = self.cur();
                    if let Type::Enum(name) | Type::AppliedEnum(name, _) = &ty {
                        if p.resolve(self.name()?) != *name {
                            return Err(error(arm, "ST120", format!("expected variant of {name}")));
                        }
                        self.expect(".")?;
                    }
                    let case = self.case_name()?;
                    let field = remaining.remove(&case)
                        .ok_or_else(|| error(arm, "ST110", "unknown or repeated match arm"))?;
                    let mut scope = vars.clone();
                    let binding = if let Some(item) = field {
                        self.expect("(")?;
                        let local = self.name()?;
                        if scope.insert(local.clone(), item).is_some() {
                            return Err(error(arm, "ST110", "case binding shadows a local"));
                        }
                        self.expect(")")?;
                        Some(local)
                    } else {
                        None
                    };
                    self.expect("=>")?;
                    let mut path = loans.clone();
                    let (code, returns) = self.block(p, scope, mutable.clone(), output, depth + 1, &mut path)?;
                    Loans::join(arm, &mut joined, path, returns)?;
                    complete &= returns;
                    arms.insert(case, (binding, code));
                    self.take(",");
                }
                if let Some(missing) = remaining.keys().next() {
                    let prefix = if let Type::Enum(name) | Type::AppliedEnum(name, _) = &ty { format!("{name}.") } else { String::new() };
                    return Err(error(at, "ST120", format!("missing match arm {prefix}{missing}")));
                }
                loans.resume(joined, &mut vars);
                Statement::Match(value, arms, at.start)
            } else {
                let msg = if at.kind == Kind::Eof { "expected }" } else {
                    "expected let, var, borrow, release, set, for, if, match, assert or return in a pure block"
                };
                return Err(error(at, "ST101", msg));
            };
            body.push(stmt);
        }
        Ok((body, complete))
    }

    fn branch(
        &mut self, p: &Program, vars: &mut Symbols, mutable: &BTreeSet<String>,
        output: Option<&Type>, depth: usize, loans: &mut Loans,
    ) -> Check<(Statement, bool)> {
        let at = self.cur();
        let condition = self.condition(p, vars)?;
        let mut taken = loans.clone();
        let (yes, a) = self.block(p, vars.clone(), mutable.clone(), output, depth, &mut taken)?;
        let mut skipped = loans.clone();
        let (no, b) = if !self.take("else") {
            (Vec::new(), false)
        } else if self.take("if") {
            let (nested, returns) = self.branch(p, &mut vars.clone(), mutable, output, depth + 1, &mut skipped)?;
            (vec![nested], returns)
        } else {
            self.block(p, vars.clone(), mutable.clone(), output, depth, &mut skipped)?
        };
        let mut joined = None;
        Loans::join(at, &mut joined, taken, a)?;
        Loans::join(at, &mut joined, skipped, b)?;
        loans.resume(joined, vars);
        Ok((Statement::If(condition, yes, no, at.start), a && b))
    }
}

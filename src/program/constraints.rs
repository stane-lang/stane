//! Integer constraints and reusable, non-authorising guard checks.
//! Public library checks cannot pick a destination, register or lifetime.
use super::compiler::{error, Check, Cursor};
use super::*;

#[derive(Debug)]
pub(super) struct Constraint {
    pub(super) minimum: i64,
    pub(super) maximum: i64,
    pub(super) equal: Option<String>,
}

#[derive(Debug)]
pub(super) struct Checks {
    pub(super) args: Symbols,
    pub(super) facts: Symbols,
    pub(super) rules: Vec<Rule>,
}

#[derive(Debug)]
pub(super) struct Rule {
    pub(super) predicate: String,
    pub(super) tag: String,
    pub(super) reason: String,
    pub(super) at: usize,
}

impl Cursor<'_> {
    pub(super) fn constraint(&mut self) -> Check<Constraint> {
        self.expect("{")?;
        let start = self.cur();
        let (mut low, mut high, mut equal) = (None, None, None);
        while !self.take("}") {
            let at = self.cur();
            if low.is_none() && self.take("minimum") {
                low = Some(self.bound()?);
            } else if high.is_none() && self.take("maximum") {
                high = Some(self.bound()?);
            } else if equal.is_none() && self.take("must") {
                self.expect("equal")?;
                equal = Some(self.name()?);
            } else {
                return Err(error(at, "ST210", "expected a single minimum, maximum or must equal"));
            }
        }
        if low.is_none() && high.is_none() && equal.is_none() {
            return Err(error(start, "ST210", "empty constraint"));
        }
        let minimum = low.unwrap_or(i64::MIN);
        let maximum = high.unwrap_or(i64::MAX);
        if minimum > maximum { return Err(error(start, "ST210", "minimum exceeds maximum")); }
        Ok(Constraint { minimum, maximum, equal })
    }

    fn contract_fields(&mut self, p: &Program) -> Check<Symbols> {
        let mut fields = Map::new();
        self.expect("{")?;
        loop {
            let at = self.cur();
            let key = self.name()?;
            self.expect(":")?;
            let ty = if self.take("Int") { Type::Int }
                else if self.take("Bool") { Type::Bool }
                else if self.take("Text") { Type::Text }
                else {
                    let at = self.cur();
                    let name = p.resolve(self.name()?);
                    if !p.domains.contains_key(&name) {
                        return Err(error(at, "ST220", "guard inputs must be Int, Bool, Text or an integer domain"));
                    }
                    Type::Domain(name)
                };
            if key == "approved" || fields.insert(key, ty).is_some() || fields.len() > 32 {
                return Err(error(at, "ST220", "expected up to 32 distinct fields other than approved"));
            }
            if self.take("}") { return Ok(fields); }
            self.expect(",")?;
        }
    }

    pub(super) fn library_guard(&mut self, p: &mut Program, name: String) -> Check<()> {
        self.expect("{")?;
        let at = self.cur();
        let args = if self.take("request") { self.contract_fields(p)? } else { Map::new() };
        let facts = if self.take("facts") { self.contract_fields(p)? } else { Map::new() };
        if (args.is_empty() && facts.is_empty()) || args.keys().any(|key| facts.contains_key(key)) {
            return Err(error(at, "ST220", "declare distinct request and fact fields for this guard"));
        }
        let mut vars = args.clone();
        vars.extend(facts.clone());
        let mut rules = Vec::new();
        while self.take("require") {
            let at = self.cur();
            if rules.len() >= 16 {
                return Err(error(at, "ST130", "at most 16 requirements per library guard"));
            }
            // Resolve free names here in the defining module. At use sites
            // arguments are extracted from their declared source by name.
            let predicate = self.guard_condition(p, &vars, "", &facts)?;
            self.expect("else")?;
            let tag = self.cur().text;
            if !(self.take("Hold") || self.take("Reject")) {
                return Err(error(self.cur(), "ST220", "a check may only hold or reject"));
            }
            self.expect("(")?;
            let reason = self.case_name()?;
            self.expect(")")?;
            // A dollar sign cannot occur in a source identifier. In particular, a
            // nested module called like this guard cannot replace a check.
            let key = format!("{name}::$check{}", rules.len() + 1);
            if p.domains.len() + p.functions.len() + p.templates.len() + p.enums.len() + p.types.len()
                + p.checks.len() + p.constraints.len() + p.tests.len() + 1 >= 128 {
                return Err(error(at, "ST130", "too many declarations including guard checks"));
            }
            let params = args.iter().chain(&facts).map(|(k,t)| (k.clone(), t.clone())).collect();
            p.functions.insert(key.clone(), Function {
                params, output: Type::Bool, workflow: false,
                body: vec![Statement::Return(predicate, at.start)],
            });
            rules.push(Rule { predicate: key, tag: tag.into(), reason, at: at.start });
        }
        if rules.is_empty() { return Err(error(at, "ST220", "expected a library guard requirement")); }
        self.expect("}")?;
        p.checks.insert(name, Checks { args, facts, rules });
        Ok(())
    }
}

//! Guard declarations lower to pure, testable decisions. Authority stays
//! with the writer. Neither a loan nor a sensitive reading is a Stane value.
use super::compiler::{error, Check, Cursor};
use super::*;
use crate::lexer::{Kind, Token};

#[derive(Debug)]
pub struct Guard {
    pub name: String,
    pub register: String,
    pub destination: String,
    pub operation: String,
    pub seconds: i64,
    pub screening: Option<Screening>,
}

#[derive(Debug)]
pub struct Screening {
    pub record: String,
    pub field: String,
    pub low: i64,
    pub high: i64,
    pub purpose: String,
}

fn outcome(tag: &str, variant: String, at: usize) -> Statement {
    let ty = if tag == "Apply" { "Operation" } else { "Reason" };
    let value = Expr::Literal(Value::Variant(ty.into(), variant));
    Statement::Return(Expr::Tag(Type::Enum("Decision".into()), tag.into(), Box::new(value)), at)
}

fn field(record: &str, name: &str) -> Expr {
    Expr::Field(Box::new(Expr::Local(record.into())), name.into())
}

// Grant names are deliberately absent from Symbols. They cannot be copied,
// fabricated by a function or returned in a test result.
#[derive(Default)]
struct Authority {
    owner: Option<String>,
    readers: BTreeSet<String>,
    used: BTreeSet<String>,
}

impl Authority {
    fn fresh(&mut self, c: &mut Cursor<'_>) -> Check<String> {
        let at = c.cur();
        let name = c.name()?;
        if !self.used.insert(name.clone()) {
            return Err(error(at, "ST181", "binding already used in this guard"));
        }
        Ok(name)
    }

    fn owner(&self, c: &mut Cursor<'_>) -> Check<()> {
        if !self.owner.as_ref().is_some_and(|name| c.take(name)) {
            return Err(error(c.cur(), "ST181", "expected the validation for this request"));
        }
        Ok(())
    }

    fn consume(&self, c: &mut Cursor<'_>) -> Check<Option<String>> {
        if let Some(view) = self.readers.first() {
            return Err(error(c.cur(), "ST181", format!("release {view} before acquiring a write")));
        }
        if self.owner.is_none() {
            c.expect("permit")?;
            return Ok(None);
        }
        c.expect("acquire")?;
        self.owner(c)?;
        c.expect("as")?;
        let at = c.cur();
        let writer = c.name()?;
        if self.used.contains(&writer) {
            return Err(error(at, "ST181", "the exclusive writer needs a fresh name"));
        }
        c.expect("perform")?;
        Ok(Some(writer))
    }
}

impl Cursor<'_> {
    fn guard_reason(&mut self, p: &Program) -> Check<String> {
        let t = self.cur();
        let reason = self.case_name()?;
        if !p.enums["Reason"].contains(&reason) {
            return Err(error(t, "ST170", "expected a declared Reason variant"));
        }
        Ok(reason)
    }

    fn otherwise(&mut self, p: &Program) -> Check<Statement> {
        let at = self.cur();
        self.expect("else")?;
        let tag = self.cur().text;
        if !(self.take("Hold") || self.take("Reject")) {
            return Err(error(self.cur(), "ST170", "a failed check must Hold or Reject"));
        }
        self.expect("(")?;
        let reason = self.guard_reason(p)?;
        self.expect(")")?;
        Ok(outcome(tag, reason, at.start))
    }

    pub(super) fn bound(&mut self) -> Check<i64> {
        let at = self.cur();
        match self.literal()? {
            Value::Int(value) => Ok(value),
            _ => Err(error(at, "ST191", "expected a fixed Int bound")),
        }
    }

    fn screening(&mut self, p: &Program, body: &mut Block) -> Check<Option<Screening>> {
        let at = self.cur();
        let Some((record, field)) = &p.sensitive else {
            if at.text == "check" { return Err(error(at, "ST190", "mark the field sensitive first")); }
            return Ok(None);
        };
        if !self.take("check") || !self.take(field) {
            return Err(error(at, "ST191", "sensitive input needs one named check before the write"));
        }
        let (low, high) = if self.take("within") {
            let low = self.bound()?;
            self.expect("to")?;
            (low, self.bound()?)
        } else {
            self.expect("is")?;
            if !self.take("at") {
                return Err(error(at, "ST191", "use a range, equality would disclose the input on a pass"));
            }
            if self.take("least") { (self.bound()?, i64::MAX) }
            else { self.expect("most")?; (i64::MIN, self.bound()?) }
        };
        let width = i128::from(high) - i128::from(low) + 1;
        if width < 2 || (1_i128 << 64) - width < 2 {
            return Err(error(at, "ST191", "both outcomes must leave multiple possible integers"));
        }
        self.expect("once")?;
        self.expect("for")?;
        let purpose = self.string()?;
        if purpose.trim().is_empty() || purpose.len() > 160 || purpose.chars().any(char::is_control) {
            return Err(error(at, "ST191", "provide a single-line purpose of 1 to 160 bytes"));
        }
        let failure = self.otherwise(p)?;
        body.push(Statement::If(field_passed(), vec![], vec![failure], at.start));
        Ok(Some(Screening { record: record.clone(), field: field.clone(), low, high, purpose }))
    }

    pub(super) fn guard(&mut self, p: &mut Program, name: String, id: Token<'_>) -> Check<()> {
        if p.domains.len() + p.functions.len() + p.templates.len() + p.enums.len() + p.types.len()
            + p.checks.len() + p.constraints.len() + p.tests.len() + 4 > 128 {
            return Err(error(id, "ST130", "guard requires space for its three generated types"));
        }
        if !p.tools.is_empty() || !p.agents.is_empty() || p.workflows().next().is_some()
            || !p.enums.contains_key("Reason") || p.payloads.contains_key("Reason") || p.enum_arity.contains_key("Reason")
            || ["Operation", "Decision", "Proposal"].iter().any(|key| p.scope.contains_key(*key))
            || !p.types.contains_key("Args") || !p.types.contains_key("Facts")
        {
            return Err(error(id, "ST170",
                "guard needs Args, Facts and unit Reason cases. It defines Proposal, Operation and Decision"));
        }
        if let Some((record, key)) = p.labels.first().cloned() {
            // Elide the slot before type-checking any executable code. No
            // earlier function can retain a projection of the old layout.
            if p.labels.len() != 1 || !matches!(record.as_str(), "Args" | "Facts")
                || !p.functions.is_empty() || !p.tests.is_empty()
                || p.types.get_mut(&record).and_then(|fields| fields.remove(&key)) != Some(Type::Int)
            {
                return Err(error(id, "ST190",
                    "guard needs one sensitive Int on Args or Facts and no preceding functions or tests"));
            }
            p.sensitive = Some((record, key));
        }
        self.expect("(")?;
        let request = self.name()?;
        self.expect(":")?;
        self.expect("Args")?;
        self.expect(")")?;
        self.expect("{")?;
        self.expect("facts")?;
        let evidence = self.name()?;
        self.expect(":")?;
        self.expect("Facts")?;
        self.expect("from")?;
        let register = self.name()?;
        let mut vars = Symbols::new();
        let mut body = Block::new();
        let mut authority = Authority::default();
        for (binding, key, ty) in [
            (&request[..], "args", Type::Record("Args".into())),
            (&evidence[..], "facts", Type::Record("Facts".into())),
            ("approved", "approved", Type::Bool),
        ] {
            if !authority.used.insert(binding.to_owned()) {
                return Err(error(id, "ST170", "distinct names required for request, facts and approval"));
            }
            vars.insert(binding.to_owned(), ty);
            body.push(Statement::Bind(binding.to_owned(), field("$proposal", key)));
        }
        if let Some((_, key)) = &p.sensitive {
            if !authority.used.insert(key.clone()) || p.types["Args"].contains_key(key)
                || p.types["Facts"].contains_key(key) {
                return Err(error(id, "ST190", "sensitive field must be unambiguous"));
            }
        }
        // Only unique field names get shorthand. Both records remain usable
        // explicitly when the same field appears on both sides of a check.
        for (source, here, other) in [(&request, "Args", "Facts"), (&evidence, "Facts", "Args")] {
            for (key, ty) in &p.types[here] {
                if !matches!(ty, Type::Text | Type::Int | Type::Bool | Type::Domain(_))
                    || (p.sensitive.is_some() && *ty != Type::Bool) {
                    return Err(error(id, "ST190", "guard fields are scalar. Sensitive runs allow only Bool siblings"));
                }
                if p.types[other].contains_key(key) || !authority.used.insert(key.clone()) { continue; }
                vars.insert(key.clone(), ty.clone());
                body.push(Statement::Bind(key.clone(), field(source, key)));
            }
        }
        if self.take("let") {
            let owner = authority.fresh(self)?;
            self.expect("=")?;
            self.expect("validate")?;
            self.expect("(")?;
            self.expect(&request)?;
            self.expect(")")?;
            authority.owner = Some(owner);
        }
        let mut conditions = 0;
        let mut included = BTreeSet::new();
        loop {
            let at = self.cur();
            if body.len() > 128 {
                return Err(error(at, "ST130", "guard exceeds 128 bindings and conditions"));
            }
            if self.take("borrow") {
                authority.owner(self)?;
                self.expect("as")?;
                let key = authority.fresh(self)?;
                authority.readers.insert(key.clone());
                vars.insert(key.clone(), Type::Record("Facts".into()));
                body.push(Statement::Bind(key, Expr::Local(evidence.clone())));
            } else if self.take("release") {
                let key = self.name()?;
                if !authority.readers.remove(&key) {
                    return Err(error(at, "ST181", "no live read loan with that name"));
                }
                vars.remove(&key);
                body.push(Statement::Release(key));
            } else if self.take("use") {
                let key = p.resolve(self.name()?);
                let checks = p.checks.get(&key)
                    .ok_or_else(|| error(at, "ST221", "expected an imported library guard"))?;
                if !included.insert(key) || body.len() + checks.rules.len() > 128 {
                    return Err(error(at, "ST221", "duplicate guard or too many expanded checks"));
                }
                for (record, fields) in [("Args", &checks.args), ("Facts", &checks.facts)] {
                    for (field, ty) in fields {
                        if p.types[record].get(field) != Some(ty) {
                            return Err(error(at, "ST221", format!("expected {record}.{field} of type {ty:?}")));
                        }
                    }
                }
                for rule in &checks.rules {
                    if !p.enums["Reason"].contains(&rule.reason) {
                        return Err(error(at, "ST221", format!("declare Reason.{} for this guard", rule.reason)));
                    }
                    let args = checks.args.keys().map(|k| field(&request, k))
                        .chain(checks.facts.keys().map(|k| field(&evidence, k))).collect();
                    let ok = Expr::Call(rule.predicate.clone(), args, rule.at, vec![]);
                    let failure = outcome(&rule.tag, rule.reason.clone(), rule.at);
                    body.push(Statement::If(ok, vec![], vec![failure], rule.at));
                    conditions += 1;
                }
            } else if self.take("require") {
                let ok = self.guard_condition(p, &vars, &evidence, &p.types["Facts"])?;
                let failure = self.otherwise(p)?;
                body.push(Statement::If(ok, vec![], vec![failure], at.start));
                conditions += 1;
            } else if self.take("hold") {
                self.expect("if")?;
                let stop = self.guard_condition(p, &vars, &evidence, &p.types["Facts"])?;
                self.expect("{")?;
                self.expect("reason")?;
                let reason = self.guard_reason(p)?;
                self.expect("}")?;
                body.push(Statement::If(stop, vec![outcome("Hold", reason, at.start)], vec![], at.start));
                conditions += 1;
            } else { break; }
        }
        let screening = self.screening(p, &mut body)?;
        if body.len() >= 128 {
            return Err(error(id, "ST130", "expanded guard exceeds 128 statements"));
        }
        if conditions == 0 && screening.is_none() {
            return Err(error(id, "ST170", "guard needs at least one condition"));
        }
        let at = self.cur();
        let writer = authority.consume(self)?;
        let operation = self.name()?;
        self.expect("on")?;
        let destination = self.name()?;
        if let Some(key) = writer {
            self.expect("using")?;
            if !self.take(&key) {
                return Err(error(self.cur(), "ST182", "use the exclusive writer for this request"));
            }
        }
        self.expect("once")?;
        self.expect("expires")?;
        let ttl = self.token(Kind::Dur, "grant duration in seconds")?;
        let seconds = ttl.text.trim_end_matches('s').parse::<i64>().ok()
            .filter(|n| (1..=300).contains(n))
            .ok_or_else(|| error(ttl, "ST170", "expiry must be 1s to 300s"))?;
        if matches!(self.cur().text, "permit" | "perform" | "acquire" | "borrow") {
            return Err(error(self.cur(), "ST182", "this authority has already been spent"));
        }
        self.expect("audit")?;
        self.expect("DecisionRecord")?;
        self.expect("}")?;

        let mut shape = Map::from([("args".into(), Type::Record("Args".into())),
            ("facts".into(), Type::Record("Facts".into())), ("approved".into(), Type::Bool)]);
        if screening.is_some() { shape.insert("passed".into(), Type::Bool); }
        p.types.insert("Proposal".into(), shape);
        p.enums.insert("Operation".into(), BTreeSet::from([operation.clone()]));
        let tags = Map::from([("Apply".into(), Type::Enum("Operation".into())),
            ("Hold".into(), Type::Enum("Reason".into())), ("Reject".into(), Type::Enum("Reason".into()))]);
        p.enums.insert("Decision".into(), tags.keys().cloned().collect());
        p.payloads.insert("Decision".into(), tags);
        body.push(outcome("Apply", operation.clone(), at.start));
        p.functions.insert(name.clone(), Function {
            params: vec![("$proposal".into(), Type::Record("Proposal".into()))],
            output: Type::Enum("Decision".into()), body, workflow: false,
        });
        p.guard = Some(Guard { name, register, destination, operation, seconds, screening });
        Ok(())
    }
}

fn field_passed() -> Expr { field("$proposal", "passed") }

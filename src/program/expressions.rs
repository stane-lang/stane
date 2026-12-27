use super::compiler::{error, Check, Cursor};
use super::*;
use crate::lexer::Kind;

struct Expression<'a> {
    program: &'a Program,
    vars: &'a Symbols,
    evidence: Option<(&'a str, &'a Symbols)>,
    remaining: usize,
}

// Larger numbers bind more tightly. Word "not" encloses a comparison,
// while symbolic "!" and integer negation apply to a single operand.
const NOT: u8 = 3;
const COMPARE: u8 = 4;
const UNARY: u8 = 7;

impl Expression<'_> {
    fn list(
        &mut self,
        c: &mut Cursor<'_>,
        depth: usize,
        expected: Option<&Type>,
    ) -> Check<(Type, Expr)> {
        let at = c.cur();
        c.expect("[")?;
        let mut items = Vec::new();
        let element = if c.take("]") {
            let Some(Type::List(element)) = expected else {
                return Err(error(at, "ST120", "empty list needs a known List element type"));
            };
            element.as_ref().clone()
        } else {
            // Keep a single term budget across all items in the literal.
            let hint = match expected {
                Some(Type::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let (first, item) = self.parse(c, 1, depth + 1, hint)?;
            items.push(item);
            while c.take(",") {
                let pos = c.cur();
                let (actual, item) = self.parse(c, 1, depth + 1, Some(&first))?;
                if actual != first {
                    return Err(error(pos, "ST120", format!("expected {first:?} list item")));
                }
                items.push(item);
            }
            c.expect("]")?;
            first
        };
        let ty = Type::List(Arc::new(element.clone()));
        self.program.check_shape(&ty, at)?;
        Ok((ty, Expr::List(element, items)))
    }

    fn builtin(&mut self, c: &mut Cursor<'_>, depth: usize) -> Check<(Type, Expr)> {
        let at = c.cur();
        c.take(at.text);
        c.expect("(")?;
        let mut types = Vec::new();
        let mut args = Vec::new();
        if !c.take(")") {
            loop {
                let (ty, value) = self.parse(c, 1, depth + 1, None)?;
                types.push(ty);
                args.push(value);
                if c.take(")") { break; }
                c.expect(",")?;
            }
        }
        let output = builtins::signature(at.text, &types)
            .ok_or_else(|| error(at, "ST120", format!("wrong arguments to {}", at.text)))?;
        self.program.check_shape(&output, at)?;
        Ok((output, Expr::Builtin(at.text.into(), args, at.start)))
    }

    fn wrapper(
        &mut self, c: &mut Cursor<'_>, depth: usize, hint: Option<&Type>,
    ) -> Check<(Type, Expr)> {
        let at = c.cur();
        let label = at.text;
        c.take(label);
        let inner = match (label, hint) {
            ("None", Some(ty @ Type::Optional(_))) => {
                return Ok((ty.clone(), Expr::Literal(Value::Tagged(ty.clone(), "None".into(), None))));
            }
            ("Some", Some(Type::Optional(t))) | ("Ok", Some(Type::Result(t, _)))
                | ("Err", Some(Type::Result(_, t))) => Some(t.as_ref()),
            ("Some", _) => None,
            _ => return Err(error(at, "ST120", "None needs Option<T>, Ok and Err need Result<T, E> context")),
        };
        c.expect("(")?;
        let (actual, value) = self.parse(c, 1, depth + 1, inner)?;
        c.expect(")")?;
        if inner.is_some_and(|t| *t != actual) {
            return Err(error(at, "ST120", format!("wrong payload for {label}")));
        }
        let ty = if label == "Some" {
            Type::Optional(Arc::new(actual))
        } else {
            hint.cloned().ok_or_else(|| error(at, "ST120", "expected Result<T, E>"))?
        };
        self.program.check_shape(&ty, at)?;
        Ok((ty.clone(), Expr::Tag(ty, label.into(), Box::new(value))))
    }

    fn variant(&mut self, c: &mut Cursor<'_>, name: String, depth: usize) -> Check<(Type, Expr)> {
        let start = c.cur();
        let ty = c.enum_instance(self.program, name.clone(), 1)?;
        self.program.check_shape(&ty, start)?;
        c.expect(".")?;
        let at = c.cur();
        let label = c.case_name()?;
        let expected = self.program.payload(&ty, &label)
            .ok_or_else(|| error(at, "ST110", format!("unknown variant {name}.{label}")))?;
        if let Some(expected) = expected {
            c.expect("(")?;
            let (actual, item) = self.parse(c, 1, depth + 1, Some(&expected))?;
            c.expect(")")?;
            if actual != expected {
                return Err(error(at, "ST120", format!("wrong payload for {name}.{label}")));
            }
            Ok((ty.clone(), Expr::Tag(ty, label, Box::new(item))))
        } else if matches!(ty, Type::AppliedEnum(..)) {
            Ok((ty.clone(), Expr::Literal(Value::Tagged(ty, label, None))))
        } else {
            Ok((ty, Expr::Literal(Value::Variant(name, label))))
        }
    }

    fn parse(
        &mut self,
        c: &mut Cursor<'_>,
        min: u8,
        depth: usize,
        expected: Option<&Type>,
    ) -> Check<(Type, Expr)> {
        let t = c.cur();
        if self.remaining == 0 || depth > 16 {
            return Err(error(t, "ST130", "expression exceeds 48 terms or depth 16"));
        }
        self.remaining -= 1;
        let (mut ty, mut left) = if c.take("!") || c.take("not") {
            if t.text == "not" && min > NOT {
                return Err(error(t, "ST101", "parenthesise not in this expression"));
            }
            let prec = if t.text == "not" { NOT } else { UNARY };
            let (ty, sub) = self.parse(c, prec, depth + 1, None)?;
            if ty != Type::Bool {
                return Err(error(t, "ST120", format!("expected Bool after {}", t.text)));
            }
            (ty, Expr::Not(Box::new(sub)))
        } else if t.text == "-" && !c.0.get(1).is_some_and(|n| n.kind == Kind::Uint) {
            // Leave signed literals to literal() so i64::MIN remains expressible.
            c.expect("-")?;
            let (ty, sub) = self.parse(c, UNARY, depth + 1, None)?;
            if ty != Type::Int {
                return Err(error(t, "ST120", "expected Int after unary -"));
            }
            (ty, Expr::Neg(Box::new(sub), t.start))
        } else if c.take("(") {
            let sub = self.parse(c, 1, depth + 1, expected)?;
            c.expect(")")?;
            sub
        } else if t.text == "[" {
            self.list(c, depth, expected)?
        } else if t.text == "new" {
            let make = c.constructor(self.program, Some(self.vars), depth + 1)?;
            (make.ty.clone(), Expr::Construct(make))
        } else if matches!(t.text, "Some" | "None" | "Ok" | "Err") {
            self.wrapper(c, depth, expected)?
        } else if t.text == "recover" && c.0.get(1).is_some_and(|n| n.text == "(") {
            c.take("recover");
            c.expect("(")?;
            let (wrapped, attempt) = self.parse(c, 1, depth + 1, None)?;
            let (Type::Result(item, _) | Type::Optional(item)) = wrapped else {
                return Err(error(t, "ST120", "recover needs a Result or Option"));
            };
            c.expect(",")?;
            let (actual, fallback) = self.parse(c, 1, depth + 1, Some(&item))?;
            c.expect(")")?;
            if actual != *item {
                return Err(error(t, "ST120", "recovery value must match the success type"));
            }
            (actual, Expr::Recover(Box::new(attempt), Box::new(fallback), t.start))
        } else if builtins::known(t.text) && c.0.get(1).is_some_and(|n| n.text == "(") {
            self.builtin(c, depth)?
        } else if t.kind == Kind::Ident && c.0.get(1).is_some_and(|n| n.text == "(")
            && self.program.domains.contains_key(&self.program.resolve(t.text.into())) {
            let name = self.program.resolve(c.name()?);
            c.expect("(")?;
            let (ty, expr) = self.parse(c, 1, depth + 1, Some(&Type::Int))?;
            c.expect(")")?;
            self.program.domain_expr(t, name, ty, expr)?
        } else if t.kind == Kind::Ident {
            let name = c.name()?;
            let resolved = self.program.resolve(name.clone());
            // Preserve angle comparisons on locals, even if a function
            // with the same name exists in the outer declaration scope.
            if c.cur().text == "(" || (c.cur().text == "<" && !self.vars.contains_key(&name)
                && self.program.generic_functions.contains_key(&resolved)) {
                let name = resolved;
                let types = c.call_types(self.program, &name, t)?;
                c.expect("(")?;
                let f = self.program.functions.get(&name)
                    .ok_or_else(|| error(t, "ST110", format!("unknown pure function {name}")))?;
                let mut args = Vec::new();
                if !c.take(")") {
                    loop {
                        let pos = c.cur();
                        let Some((_, expected)) = f.params.get(args.len()) else {
                            return Err(error(pos, "ST120", format!("too many arguments for {name}")));
                        };
                        let expected = expected.substitute(&types);
                        let (actual, expr) = self.parse(c, 1, depth + 1, Some(&expected))?;
                        if actual != expected {
                            return Err(error(pos, "ST120", format!("expected {expected:?} in {name}")));
                        }
                        args.push(expr);
                        if c.take(")") { break; }
                        c.expect(",")?;
                    }
                }
                if args.len() != f.params.len() {
                    return Err(error(t, "ST120", format!("missing argument for {name}")));
                }
                (f.output.substitute(&types), Expr::Call(name, args, t.start, types))
            } else if let Some(ty) = self.vars.get(&name) {
                (ty.clone(), Expr::Local(name))
            } else {
                let name = self.program.resolve(name);
                if !self.program.enums.contains_key(&name) {
                    return Err(error(t, "ST110", format!("unknown local name {name}")));
                }
                self.variant(c, name, depth)?
            }
        } else {
            let value = c.literal()?;
            (value.ty(), Expr::Literal(value))
        };
        while c.take(".") {
            let at = c.cur();
            if self.remaining == 0 {
                return Err(error(at, "ST130", "too many field selections"));
            }
            self.remaining -= 1;
            let field = c.name()?;
            if matches!(ty, Type::Domain(_)) && field == "value" {
                left = Expr::Field(Box::new(left), field);
                ty = Type::Int;
                continue;
            }
            if !matches!(ty, Type::Record(_) | Type::Applied(..)) {
                return Err(error(at, "ST120", "field selection needs a record"));
            }
            ty = self.program.record_schema(&ty).get(&field).cloned()
                .ok_or_else(|| error(at, "ST110", format!("unknown field {field}")))?;
            left = Expr::Field(Box::new(left), field);
        }
        let mut compared = false;
        loop {
            let token = c.cur();
            let (prec, op) = match token.text {
                "||" | "or" => (1, "||"),
                "&&" | "and" => (2, "&&"),
                "satisfies" => (COMPARE, "satisfies"),
                "is" => (COMPARE, "is"),
                "==" => (COMPARE, "=="), "!=" => (COMPARE, "!="),
                "<" => (COMPARE, "<"), ">" => (COMPARE, ">"),
                "<=" => (COMPARE, "<="), ">=" => (COMPARE, ">="),
                "+" => (5, "+"), "-" => (5, "-"),
                "*" => (6, "*"), "/" => (6, "/"), "%" => (6, "%"),
                _ => break,
            };
            if prec < min {
                break;
            }
            if prec == COMPARE && compared {
                return Err(error(token, "ST101", "comparisons cannot be chained"));
            }
            compared = prec == COMPARE;
            c.take(token.text);
            if op == "satisfies" {
                let at = c.cur();
                let name = self.program.resolve(c.name()?);
                let rule = self.program.constraints.get(&name)
                    .ok_or_else(|| error(at, "ST211", "unknown or unimported constraint"))?;
                if ty != Type::Int {
                    return Err(error(token, "ST211", "satisfies requires an Int"));
                }
                let evidence = if let Some(field) = &rule.equal {
                    let Some((source, fields)) = self.evidence else {
                        return Err(error(at, "ST211", "must equal needs guard evidence"));
                    };
                    if fields.get(field) != Some(&Type::Int) {
                        return Err(error(at, "ST211", format!("expected trusted Int fact {field}")));
                    }
                    // No lookup in request fields, locals or caller parameters.
                    Some(Box::new(if source.is_empty() {
                        Expr::Local(field.clone())
                    } else {
                        Expr::Field(Box::new(Expr::Local(source.into())), field.clone())
                    }))
                } else { None };
                left = Expr::Satisfies(Box::new(left), name, evidence, token.start);
                ty = Type::Bool;
                continue;
            }
            let op = if op == "is" { c.comparison_after_is() } else { op };
            let hint = if matches!(op, "==" | "!=") && matches!(ty, Type::Optional(_) | Type::Result(_, _) | Type::List(_)) {
                Some(&ty)
            } else { None };
            let (rhs, right) = self.parse(c, prec + 1, depth + 1, hint)?;
            let valid = match op {
                "&&" | "||" => ty == Type::Bool,
                "==" | "!=" => true,
                "<" | ">" | "<=" | ">=" => matches!(ty, Type::Int | Type::Domain(_)),
                _ => ty == Type::Int,
            };
            if ty != rhs || !valid {
                if matches!(ty, Type::Domain(_)) || matches!(rhs, Type::Domain(_)) {
                    return Err(error(token, "ST120", format!(
                        "incompatible operands {} and {} for {}", ty.label(), rhs.label(), token.text)));
                }
                return Err(error(token, "ST120", format!("incompatible operands for {}", token.text)));
            }
            left = Expr::Binary(op, Box::new(left), Box::new(right), token.start);
            ty = if prec > COMPARE { Type::Int } else { Type::Bool };
        }
        Ok((ty, left))
    }
}

impl Cursor<'_> {
    // Only inspect the suffix after an infix "is" has bound at comparison
    // precedence. A standalone "at" can still be the right operand of equality.
    fn comparison_after_is(&mut self) -> &'static str {
        let mut tail = Cursor(self.0);
        let op = if tail.take("not") {
            "!="
        } else if tail.take("above") {
            ">"
        } else if tail.take("below") {
            "<"
        } else if tail.take("at") {
            if tail.take("least") {
                ">="
            } else if tail.take("most") {
                "<="
            } else {
                return "==";
            }
        } else {
            return "==";
        };
        *self = tail;
        op
    }

    pub(super) fn string(&mut self) -> Check<String> {
        let token = self.token(Kind::Str, "quoted text")?;
        let mut value = String::new();
        let mut chars = token.text[1..token.text.len()-1].chars();
        while let Some(ch) = chars.next() {
            value.push(if ch == '\\' {
                match chars.next() {
                    Some('n') => '\n', Some('r') => '\r', Some('t') => '\t',
                    Some('"') => '"', Some('\\') => '\\',
                    _ => return Err(error(token, "ST100", "invalid escape")),
                }
            } else {
                ch
            });
        }
        if value.len() > 1024 {
            return Err(error(token, "ST130", "text exceeds 1,024 UTF-8 bytes"));
        }
        Ok(value)
    }

    pub(super) fn literal(&mut self) -> Check<Value> {
        let t = self.cur();
        if self.take("true") {
            return Ok(Value::Bool(true));
        }
        if self.take("false") {
            return Ok(Value::Bool(false));
        }
        if t.kind == Kind::Str {
            return self.string().map(Value::Text);
        }
        let negative = self.take("-");
        let n = self.token(Kind::Uint, "literal Text, Int or Bool")?;
        let digits = if negative { format!("-{}", n.text) } else { n.text.to_owned() };
        digits.parse::<i64>().map(Value::Int)
            .map_err(|_| error(t, "ST120", "integer is outside the signed 64-bit range"))
    }

    pub(super) fn expr(&mut self, p: &Program, vars: &Symbols) -> Check<(Type, Expr)> {
        self.expr_expected(p, vars, None)
    }

    // Expected types disambiguate empty list literals. The caller still checks
    // the type of the complete expression against its declaration.
    pub(super) fn expr_expected(
        &mut self,
        p: &Program,
        vars: &Symbols,
        expected: Option<&Type>,
    ) -> Check<(Type, Expr)> {
        Expression { program: p, vars, evidence: None, remaining: 48 }.parse(self, 1, 0, expected)
    }

    pub(super) fn guard_condition(
        &mut self, p: &Program, vars: &Symbols, source: &str, facts: &Symbols,
    ) -> Check<Expr> {
        let at = self.cur();
        let (ty, expr) = Expression {
            program: p, vars, evidence: Some((source, facts)), remaining: 48,
        }.parse(self, 1, 0, None)?;
        if ty != Type::Bool { return Err(error(at, "ST120", "guard condition must have type Bool")); }
        Ok(expr)
    }

    pub(super) fn condition(&mut self, p: &Program, vars: &Symbols) -> Check<Expr> {
        let start = self.cur();
        let (ty, expr) = self.expr(p, vars)?;
        if ty != Type::Bool {
            return Err(error(start, "ST120", "condition must have type Bool"));
        }
        Ok(expr)
    }

    pub(super) fn make(&mut self, p: &Program, vars: Option<&Symbols>) -> Check<Make> {
        self.constructor(p, vars, 0)
    }

    // Data files share the schema check but only accept literals. Nested source
    // constructors retain the caller's parse depth even across field boundaries.
    fn constructor(&mut self, p: &Program, vars: Option<&Symbols>, depth: usize) -> Check<Make> {
        self.expect("new")?;
        let t = self.cur();
        let name = p.resolve(self.name()?);
        let ty = self.record_instance(p, name, 1)?;
        p.check_shape(&ty, t)?;
        self.record_fields(p, vars, depth, ty)
    }

    pub(super) fn record_fields(
        &mut self, p: &Program, vars: Option<&Symbols>, depth: usize,
        ty: Type,
    ) -> Check<Make> {
        let t = self.cur();
        let schema = p.record_schema(&ty);
        // The only field may be a sensitive input supplied out of band.
        let label = ty.record_label();
        self.expect("{")?;
        let mut fields = Vec::new();
        if schema.is_empty() && self.take("}") { return Ok(Make { ty, fields }); }
        let mut seen = BTreeSet::new();
        loop {
            let at = self.cur();
            let name = self.name()?;
            let expected = schema.get(&name)
                .ok_or_else(|| error(at, "ST110", format!("unknown field {label}.{name}")))?;
            self.expect(":")?;
            let (actual, value) = if let Some(vars) = vars {
                Expression { program: p, vars, evidence: None, remaining: 48 }.parse(self, 1, depth, Some(expected))?
            } else {
                let v = self.data(p, expected)?;
                (v.ty(), Expr::Literal(v))
            };
            if *expected != actual {
                return Err(error(at, "ST120", format!("expected {expected:?} for {label}.{name}")));
            }
            if !seen.insert(name.clone()) {
                return Err(error(at, "ST110", "duplicate field value"));
            }
            fields.push((name, value));
            if self.take("}") {
                break;
            }
            self.expect(",")?;
        }
        if let Some(missing) = schema.keys().find(|k| !seen.contains(*k)) {
            return Err(error(t, "ST120", format!("missing field {label}.{missing}")));
        }
        Ok(Make { ty, fields })
    }
}

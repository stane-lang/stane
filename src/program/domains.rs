//! Integers with nominal identity. Every ingress path uses the same bounds.
use super::compiler::{error, Check, Cursor};
use super::*;
use crate::lexer::Token;

impl Cursor<'_> {
    pub(super) fn domain_bounds(&mut self) -> Check<(i64, i64)> {
        self.expect("Int")?;
        self.expect("within")?;
        let at = self.cur();
        let low = self.bound()?;
        self.expect(".")?;
        self.expect(".")?;
        let high = self.bound()?;
        if low > high {
            return Err(error(at, "ST230", "domain minimum exceeds maximum"));
        }
        Ok((low, high))
    }
}

impl Program {
    pub(super) fn checked_domain(&self, name: &str, value: i64, at: usize) -> Check<Value> {
        let (minimum, maximum) = self.domains[name];
        if !(minimum..=maximum).contains(&value) {
            // The number may come from a private request. Report the declared
            // contract and never repeat the rejected number in the diagnostic.
            return Err(Diagnostic::new("ST231", at, at + 1,
                format!("{name} requires an Int within {minimum}..{maximum}")));
        }
        Ok(Value::Domain(name.to_owned(), value))
    }

    pub(super) fn domain_expr(
        &self, token: Token<'_>, name: String, ty: Type, expr: Expr,
    ) -> Check<(Type, Expr)> {
        if ty != Type::Int {
            return Err(error(token, "ST120", format!("{name} requires an explicit Int")));
        }
        let result = Type::Domain(name.clone());
        let value = match expr {
            Expr::Literal(Value::Int(n)) => Expr::Literal(self.checked_domain(&name, n, token.start)?),
            other => Expr::Domain(name, Box::new(other), token.start),
        };
        Ok((result, value))
    }
}

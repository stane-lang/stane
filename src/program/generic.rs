//! Parameterised records. Templates hold type trees, never source text.
//! Substitute only one layer of fields at a time so check_shape can stop
//! expansion before visiting an oversized tree.
use super::compiler::{error, Check, Cursor};
use super::*;
use std::borrow::Cow;

impl Cursor<'_> {
    pub(super) fn parameters(&mut self, p: &Program) -> Check<Vec<String>> {
        let mut params = Vec::new();
        loop {
            let t = self.cur();
            let name = self.name()?;
            if params.len() == 4 {
                return Err(error(t, "ST130", "at most four type parameters"));
            }
            if params.contains(&name) || p.scope.contains_key(&name) || builtins::known(&name) {
                return Err(error(t, "ST110", "duplicate or shadowed type parameter"));
            }
            params.push(name);
            if self.take(">") { return Ok(params); }
            self.expect(",")?;
        }
    }

    pub(super) fn record_instance(
        &mut self, p: &Program, name: String, depth: usize,
    ) -> Check<Type> {
        if p.types.contains_key(&name) { return Ok(Type::Record(name)); }
        let Some((arity, _)) = p.templates.get(&name) else {
            return Err(error(self.cur(), "ST110", format!("unknown record {name}")));
        };
        self.expect("<")?;
        let mut args = Vec::new();
        for i in 0..*arity {
            if i > 0 { self.expect(",")?; }
            args.push(self.nested_type(p, depth + 1)?);
        }
        self.expect(">")?;
        Ok(Type::Applied(name, args.into()))
    }
}

impl Type {
    fn substitute(&self, args: &[Type]) -> Self {
        match self {
            Self::Parameter(i) => args[*i].clone(),
            Self::Optional(t) => Self::Optional(Arc::new(t.substitute(args))),
            Self::List(t) => Self::List(Arc::new(t.substitute(args))),
            Self::Result(t, e) => Self::Result(Arc::new(t.substitute(args)), Arc::new(e.substitute(args))),
            Self::Applied(name, params) => Self::Applied(name.clone(),
                params.iter().map(|t| t.substitute(args)).collect()),
            _ => self.clone(),
        }
    }

    // Data literals take their type arguments from the checked entry signature.
    pub(super) fn record_label(&self) -> &str {
        match self {
            Self::Applied(n, _) | Self::Record(n) => short(n),
            _ => unreachable!("only records have field initialisers"),
        }
    }

    pub(super) fn label(&self) -> String {
        match self {
            Self::Int => "Int".into(),
            Self::Text => "Text".into(),
            Self::Bool => "Bool".into(),
            Self::List(t) => format!("List<{}>", t.label()),
            Self::Optional(t) => format!("Option<{}>", t.label()),
            Self::Result(t, e) => format!("Result<{}, {}>", t.label(), e.label()),
            Self::Applied(n, args) => format!("{n}<{}>", args.iter().map(Type::label).collect::<Vec<_>>().join(", ")),
            Self::Record(n) | Self::Enum(n) | Self::Domain(n) => n.clone(),
            Self::Parameter(_) => unreachable!("unresolved parameter in a concrete type"),
        }
    }
}

impl Program {
    pub(super) fn record_schema<'a>(&'a self, ty: &Type) -> Cow<'a, Map<Type>> {
        match ty {
            Type::Record(n) => Cow::Borrowed(&self.types[n]),
            Type::Applied(n, args) => Cow::Owned(self.templates[n].1.iter()
                .map(|(k, t)| (k.clone(), t.substitute(args))).collect()),
            _ => unreachable!("compiler checked record type"),
        }
    }
}

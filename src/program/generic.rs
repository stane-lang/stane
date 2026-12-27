//! Parameterised definitions. Templates hold type trees, never source text.
//! Substitute only one layer of fields at a time so check_shape can stop
//! expansion before visiting an oversized tree.
use super::compiler::{error, Check, Cursor};
use super::*;
use std::borrow::Cow;
use crate::lexer::Token;

// Record type obligations during checking only. A nested generic call
// contributes its substituted obligations, including types which never
// appear in the function signature. This checks the entire call chain
// without expanding or duplicating bodies or retaining compiler state.
pub(super) type ShapeChecks = std::sync::Mutex<BTreeSet<Type>>;

#[derive(Debug)]
pub(super) struct Signature {
    pub(super) params: Vec<String>,
    shapes: BTreeSet<Type>,
}

impl Program {
    pub(super) fn require_shape(&self, ty: &Type, at: Token<'_>) -> Check<()> {
        if let Some(checks) = &self.shape_checks {
            if ty.has_parameter() {
                // Only the single-threaded compiler owns an active set.
                // The finished Program remains shareable across threads.
                let mut checks = checks.lock().expect("compiler shape checks");
                checks.insert(ty.clone());
                if checks.len() > 128 {
                    return Err(error(at, "ST130", "more than 128 distinct generic shapes in a function"));
                }
            }
        }
        Ok(())
    }
}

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
        let args = self.type_arguments(p, *arity, depth)?;
        Ok(Type::Applied(name, args.into()))
    }

    pub(super) fn enum_instance(&mut self, p: &Program, name: String, depth: usize) -> Check<Type> {
        let Some(arity) = p.enum_arity.get(&name) else { return Ok(Type::Enum(name)); };
        let args = self.type_arguments(p, *arity, depth)?;
        Ok(Type::AppliedEnum(name, args.into()))
    }

    fn type_arguments(&mut self, p: &Program, arity: usize, depth: usize) -> Check<Vec<Type>> {
        self.expect("<")?;
        let mut args = Vec::new();
        for i in 0..arity {
            if i > 0 { self.expect(",")?; }
            args.push(self.nested_type(p, depth + 1)?);
        }
        self.expect(">")?;
        Ok(args)
    }

    pub(super) fn define_function(&mut self, p: &mut Program, name: String) -> Check<()> {
        let generic = self.take("<");
        if generic {
            p.parameters = self.parameters(p)?;
            p.shape_checks = Some(ShapeChecks::default());
        }
        // Delayed publication also rules out polymorphic recursion.
        let function = self.function(p)?;
        if let Some(checks) = p.shape_checks.take() {
            p.generic_functions.insert(name.clone(), Signature {
                params: std::mem::take(&mut p.parameters),
                shapes: checks.into_inner().expect("compiler shape checks"),
            });
        }
        p.functions.insert(name, function);
        Ok(())
    }

    pub(super) fn call_types(
        &mut self, p: &Program, name: &str, at: Token<'_>,
    ) -> Check<Vec<Type>> {
        let Some(sig) = p.generic_functions.get(name) else { return Ok(Vec::new()); };
        let args = self.type_arguments(p, sig.params.len(), 0)?;
        for ty in &args { p.check_shape(ty, at)?; }
        for template in &sig.shapes {
            p.check_shape(&template.substitute(&args), at)?;
        }
        Ok(args)
    }
}

impl Type {
    fn has_parameter(&self) -> bool {
        match self {
            Self::Parameter(_) => true,
            Self::Optional(t) | Self::List(t) => t.has_parameter(),
            Self::Result(t, e) => t.has_parameter() || e.has_parameter(),
            Self::Applied(_, args) | Self::AppliedEnum(_, args) => args.iter().any(Self::has_parameter),
            _ => false,
        }
    }

    pub(super) fn substitute(&self, args: &[Type]) -> Self {
        if args.is_empty() { return self.clone(); }
        match self {
            Self::Parameter(i) => args[*i].clone(),
            Self::Optional(t) => Self::Optional(Arc::new(t.substitute(args))),
            Self::List(t) => Self::List(Arc::new(t.substitute(args))),
            Self::Result(t, e) => Self::Result(Arc::new(t.substitute(args)), Arc::new(e.substitute(args))),
            Self::AppliedEnum(name, params) => Self::AppliedEnum(name.clone(),
                params.iter().map(|t| t.substitute(args)).collect()),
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
            Self::Applied(n, args) | Self::AppliedEnum(n, args) =>
                format!("{n}<{}>", args.iter().map(Type::label).collect::<Vec<_>>().join(", ")),
            Self::Record(n) | Self::Enum(n) | Self::Domain(n) => n.clone(),
            Self::Parameter(slot) => format!("type parameter {}", slot + 1),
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

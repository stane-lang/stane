//! Data-only interface for embedding the interpreter. The selected, compiled
//! entry supplies the nominal types. The caller supplies values, never source.
use super::compiler::Check;
use super::{Diagnostic, Engine, EvalError, Function, Program, Record, Type, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Host values. Use Variant for ordinary enums that have only unit cases.
/// All other cases use Tagged, including generic enums and unit cases in
/// mixed enums. Labels are unqualified. Reject duplicate fields before
/// constructing a record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data {
    Int(i64),
    /// The exact domain name from Schema, including its module if any.
    Domain { name: String, value: i64 },
    Bool(bool),
    Text(String),
    Variant(String),
    Tagged(String, Option<Box<Data>>),
    Record(BTreeMap<String, Data>),
    List(Vec<Data>),
}

/// A copy of a checked type. Fields and variants are in lexical order.
/// Each tagged case declares either a required payload or no payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Schema {
    Int,
    /// Both endpoints are inclusive. Units span the full signed Int range.
    Domain { name: String, minimum: i64, maximum: i64 },
    Bool,
    Text,
    Enum { name: String, variants: Vec<String> },
    Tagged { name: String, variants: BTreeMap<String, Option<Schema>> },
    Record { name: String, fields: BTreeMap<String, Schema> },
    List(Box<Schema>),
}

impl Program {
    fn unary(&self, name: &str) -> Option<&Function> {
        self.entry(name).filter(|f| f.params.len() == 1)
    }

    /// Only single-argument functions and pure workflows have host signatures.
    /// The embedding host still decides which of those entries to expose.
    pub fn signature(&self, name: &str) -> Option<(Schema, Schema)> {
        let f = self.unary(name)?;
        Some((self.schema(&f.params[0].1), self.schema(&f.output)))
    }

    fn tagged_enum(&self, name: &str) -> bool {
        self.payloads.get(name).is_some_and(|cases| !cases.is_empty())
    }

    pub(super) fn schema(&self, ty: &Type) -> Schema {
        match ty {
            Type::Int => Schema::Int,
            Type::Domain(name) => {
                let (minimum, maximum) = self.domains[name];
                Schema::Domain { name: name.clone(), minimum, maximum }
            }
            Type::Bool => Schema::Bool,
            Type::Text => Schema::Text,
            Type::Optional(item) => Schema::Tagged {
                name: "Option".into(),
                variants: BTreeMap::from([
                    ("None".into(), None),
                    ("Some".into(), Some(self.schema(item))),
                ]),
            },
            Type::Result(ok, err) => Schema::Tagged {
                name: "Result".into(),
                variants: BTreeMap::from([
                    ("Ok".into(), Some(self.schema(ok))),
                    ("Err".into(), Some(self.schema(err))),
                ]),
            },
            Type::AppliedEnum(..) => Schema::Tagged {
                name: ty.label(),
                variants: self.cases(ty).expect("declared enum").into_iter().map(|(label, item)|
                    (label, item.as_ref().map(|t| self.schema(t)))
                ).collect(),
            },
            Type::Enum(name) if self.tagged_enum(name) => Schema::Tagged {
                name: name.clone(),
                variants: self.enums[name].iter().map(|label| {
                    let payload = self.payloads[name].get(label).map(|ty| self.schema(ty));
                    (label.clone(), payload)
                }).collect(),
            },
            Type::Enum(name) => Schema::Enum {
                name: name.clone(),
                variants: self.enums[name].iter().cloned().collect(),
            },
            Type::Parameter(_) => unreachable!("unbound generic in a checked entry"),
            Type::Record(_) | Type::Applied(..) => Schema::Record {
                name: ty.label(),
                fields: self.record_schema(ty).iter()
                    .map(|(key, field)| (key.clone(), self.schema(field)))
                    .collect(),
            },
            Type::List(item) => Schema::List(Box::new(self.schema(item))),
        }
    }

    /// Run a pure entry with one checked host argument and a fresh evaluator.
    /// Each input and output has a separate 65,536-unit conversion budget:
    /// one per value plus UTF-8 bytes in text, domain names, variants and field names.
    /// The evaluator's work and depth limits still apply independently.
    pub fn evaluate_data(&self, name: &str, input: Data) -> Result<Data, EvalError> {
        let f = self.unary(name).ok_or_else(|| EvalError::Program(
            Diagnostic::new("ST110", 0, 0, "expected a single-input pure entry"),
        ))?;
        self.evaluate_unary(name, f, input)
    }

    pub(super) fn evaluate_unary(&self, name: &str, f: &Function, input: Data) -> Result<Data, EvalError> {
        let argument = self.import(input, &f.params[0].1, &mut Budget::new())
            .map_err(EvalError::Input)?;
        let value = Engine::new(self).call(name, vec![argument], 0)
            .map_err(EvalError::Program)?;
        export(self, &value, &mut Budget::new()).map_err(EvalError::Program)
    }

    // Recurse only through declared types. Untrusted data cannot introduce
    // additional levels of nesting or choose another nominal record type.
    fn import(&self, data: Data, ty: &Type, budget: &mut Budget) -> Check<Value> {
        budget.charge(1)?;
        match (data, ty) {
            (Data::Int(n), Type::Int) => Ok(Value::Int(n)),
            (Data::Domain { name, value }, Type::Domain(expected)) => {
                budget.charge(name.len())?;
                if &name != expected {
                    return Err(Diagnostic::new("ST120", 0, 0, "wrong integer domain"));
                }
                self.checked_domain(expected, value, 0)
            }
            (Data::Bool(b), Type::Bool) => Ok(Value::Bool(b)),
            (Data::Text(s), Type::Text) => {
                if s.len() > 1024 {
                    return Err(Diagnostic::new("ST130", 0, 0, "text exceeds 1,024 UTF-8 bytes"));
                }
                if s.bytes().any(|b| matches!(b, 0..=8 | 11 | 12 | 14..=31 | 127)) {
                    return Err(Diagnostic::new("ST100", 0, 0, "invalid text control character"));
                }
                budget.charge(s.len())?;
                Ok(Value::Text(s))
            }
            (Data::Variant(label), Type::Enum(name)) if !self.tagged_enum(name) => {
                budget.charge(label.len())?;
                if !self.enums[name].contains(&label) {
                    return Err(Diagnostic::new("ST110", 0, 0, "unknown enum variant"));
                }
                Ok(Value::Variant(name.clone(), label))
            }
            (Data::Tagged(label, payload), ty) => {
                budget.charge(label.len())?;
                if matches!(ty, Type::Enum(name) if !self.tagged_enum(name)) {
                    return Err(Diagnostic::new("ST110", 0, 0, "expected a unit enum label"));
                }
                let expected = self.payload(ty, &label)
                    .ok_or_else(|| Diagnostic::new("ST110", 0, 0, "unknown tagged case"))?;
                let value = match (expected, payload) {
                    (Some(inner), Some(item)) => Some(Arc::new(self.import(*item, &inner, budget)?)),
                    (None, None) => {
                        // Match and equality use the same unit value as a source literal.
                        if let Type::Enum(name) = ty {
                            return Ok(Value::Variant(name.clone(), label));
                        }
                        None
                    }
                    _ => return Err(Diagnostic::new("ST120", 0, 0, "wrong case payload")),
                };
                Ok(Value::Tagged(ty.clone(), label, value))
            }
            (Data::Record(data), Type::Record(_) | Type::Applied(..)) => {
                let schema = self.record_schema(ty);
                if data.len() != schema.len() {
                    return Err(Diagnostic::new("ST120", 0, 0, "wrong number of record fields"));
                }
                let mut fields = BTreeMap::new();
                for (key, item) in data {
                    budget.charge(key.len())?;
                    let field = schema.get(&key)
                        .ok_or_else(|| Diagnostic::new("ST110", 0, 0, "unknown record field"))?;
                    fields.insert(key, self.import(item, field, budget)?);
                }
                Ok(Value::Record(Arc::new(Record { ty: ty.clone(), fields })))
            }
            (Data::List(items), Type::List(element)) => {
                if items.len() > budget.remaining {
                    return Err(Budget::exceeded());
                }
                let values = items.into_iter()
                    .map(|item| self.import(item, element, budget))
                    .collect::<Check<Vec<_>>>()?;
                Ok(Value::List(element.as_ref().clone(), values.into()))
            }
            _ => Err(Diagnostic::new("ST120", 0, 0, "value does not match the declared type")),
        }
    }
}

// Charge before cloning so repeated references to a large value cannot
// multiply into an unbounded host result.
pub(super) fn export_data(program: &Program, value: &Value) -> Check<Data> {
    export(program, value, &mut Budget::new())
}

fn export(program: &Program, value: &Value, budget: &mut Budget) -> Check<Data> {
    budget.charge(1)?;
    match value {
        Value::Int(n) => Ok(Data::Int(*n)),
        Value::Domain(name, value) => {
            budget.charge(name.len())?;
            Ok(Data::Domain { name: name.clone(), value: *value })
        }
        Value::Bool(b) => Ok(Data::Bool(*b)),
        Value::Text(s) => {
            budget.charge(s.len())?;
            Ok(Data::Text(s.clone()))
        }
        Value::Variant(name, label) => {
            budget.charge(label.len())?;
            if program.tagged_enum(name) {
                Ok(Data::Tagged(label.clone(), None))
            } else {
                Ok(Data::Variant(label.clone()))
            }
        }
        Value::Tagged(_, label, item) => {
            budget.charge(label.len())?;
            let payload = item.as_deref()
                .map(|item| export(program, item, budget).map(Box::new))
                .transpose()?;
            Ok(Data::Tagged(label.clone(), payload))
        }
        Value::Record(record) => {
            let mut fields = BTreeMap::new();
            for (key, item) in &record.fields {
                budget.charge(key.len())?;
                fields.insert(key.clone(), export(program, item, budget)?);
            }
            Ok(Data::Record(fields))
        }
        Value::List(_, items) => {
            if items.len() > budget.remaining {
                return Err(Budget::exceeded());
            }
            let data = items.iter().map(|item| export(program, item, budget))
                .collect::<Check<Vec<_>>>()?;
            Ok(Data::List(data))
        }
    }
}

struct Budget {
    remaining: usize,
}

impl Budget {
    fn new() -> Self {
        Self { remaining: 65_536 }
    }

    fn exceeded() -> Diagnostic {
        Diagnostic::new("ST130", 0, 0, "typed data exceeds 65,536 units")
    }

    fn charge(&mut self, units: usize) -> Check<()> {
        self.remaining = self.remaining.checked_sub(units).ok_or_else(Self::exceeded)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::compile;

    fn tagged(label: &str, payload: Option<Data>) -> Data {
        Data::Tagged(label.into(), payload.map(Box::new))
    }

    #[test]
    fn mixed_enum_unit_cases_round_trip_and_compare_like_source_literals() {
        let p = compile(br#"stane "next"
            enum Decision { Accept, Hold(Text) }
            fn echo(d: Decision) -> Decision { return d }
            fn accepted(d: Decision) -> Bool { return d == Decision.Accept }
        "#).unwrap();
        let schema = Schema::Tagged {
            name: "Decision".into(),
            variants: BTreeMap::from([
                ("Accept".into(), None),
                ("Hold".into(), Some(Schema::Text)),
            ]),
        };
        assert_eq!(p.signature("echo"), Some((schema.clone(), schema)));
        for (value, expected) in [
            (tagged("Accept", None), true),
            (tagged("Hold", Some(Data::Text("review".into()))), false),
        ] {
            assert_eq!(p.evaluate_data("echo", value.clone()).unwrap(), value);
            assert_eq!(p.evaluate_data("accepted", value).unwrap(), Data::Bool(expected));
        }
        for bad in [
            Data::Variant("Accept".into()),
            Data::Variant("Hold".into()),
            tagged("Decision.Accept", None),
            tagged("Accept", Some(Data::Text("review".into()))),
            tagged("Hold", None),
            tagged("Hold", Some(Data::Int(1))),
        ] {
            assert!(matches!(p.evaluate_data("echo", bad), Err(EvalError::Input(_))));
        }
    }

    #[test]
    fn nested_options_results_and_unit_only_enums_have_distinct_encodings() {
        let p = compile(br#"stane "next"
            enum Fault { Missing }
            type Row { scores: List<Int> }
            type Batch { row: Row, status: Result<Option<Bool>, Fault> }
            fn echo(b: Batch) -> Batch { return b }
        "#).unwrap();
        let batch = |status| Data::Record(BTreeMap::from([
            ("row".into(), Data::Record(BTreeMap::from([
                ("scores".into(), Data::List(vec![Data::Int(42)])),
            ]))),
            ("status".into(), status),
        ]));
        for status in [
            tagged("Ok", Some(tagged("Some", Some(Data::Bool(false))))),
            tagged("Ok", Some(tagged("None", None))),
            tagged("Err", Some(Data::Variant("Missing".into()))),
        ] {
            let value = batch(status);
            assert_eq!(p.evaluate_data("echo", value.clone()).unwrap(), value);
        }
        for bad in [
            tagged("Ok", None),
            tagged("Err", Some(tagged("Missing", None))),
            tagged("Ok", Some(tagged("Some", None))),
            tagged("Ok", Some(tagged("None", Some(Data::Bool(true))))),
            tagged("Ok", Some(tagged("Some", Some(Data::Int(0))))),
        ] {
            assert!(matches!(p.evaluate_data("echo", batch(bad)), Err(EvalError::Input(_))));
        }
    }

    #[test]
    fn case_labels_and_payloads_share_the_conversion_budget() {
        let p = compile(br#"stane "next"
            fn echo(xs: List<Option<Text>>) -> List<Option<Text>> { return xs }
        "#).unwrap();
        // Each Some costs 1 + 4 for the tag and 1 + 251 for the text.
        let value = tagged("Some", Some(Data::Text("x".repeat(251))));
        let exact = Data::List(vec![value.clone(); 255]);
        assert_eq!(p.evaluate_data("echo", exact.clone()).unwrap(), exact);
        let over = Data::List(vec![value; 256]);
        assert!(matches!(p.evaluate_data("echo", over), Err(EvalError::Input(d)) if d.code == "ST130"));
    }
}

//! Bound the expanded shape before exporting a host schema. A short chain
//! of records can reference the same earlier type many times.
use super::compiler::{error, Check, Cursor};
use super::*;
use crate::lexer::Token;

impl Program {
    pub(super) fn check_shape(&self, ty: &Type, at: Token<'_>) -> Check<()> {
        if !self.fits(ty, 1, &mut 512) {
            return Err(error(at, "ST130", "type exceeds depth 12 or 512 expanded nodes"));
        }
        self.require_shape(ty, at)
    }

    fn fits(&self, ty: &Type, depth: usize, left: &mut usize) -> bool {
        if depth > 12 || *left == 0 { return false; }
        *left -= 1;
        match ty {
            Type::Applied(_, args) => {
                args.iter().all(|t| self.fits(t, depth + 1, left))
                    && self.record_schema(ty).values().all(|t| self.fits(t, depth + 1, left))
            }
            Type::Record(n) => self.types[n].values().all(|t| self.fits(t, depth + 1, left)),
            Type::Enum(n) | Type::AppliedEnum(n, _) => {
                let args: &[Type] = match ty {
                    Type::AppliedEnum(_, args) => args.as_ref(),
                    _ => &[],
                };
                if !args.iter().all(|t| self.fits(t, depth + 1, left)) { return false; }
                // Count the labels as well as their possible payloads.
                let Some(rest) = left.checked_sub(self.enums[n].len()) else { return false };
                *left = rest;
                self.payloads.get(n).is_none_or(|cases|
                    cases.values().all(|t| self.fits(&t.substitute(args), depth + 1, left)))
            }
            Type::List(t) | Type::Optional(t) => self.fits(t, depth + 1, left),
            Type::Result(a, b) => self.fits(a, depth + 1, left) && self.fits(b, depth + 1, left),
            _ => true,
        }
    }

    // Only match checking needs the entire set. A data literal looks up
    // its own label without copying other cases for each element.
    pub(super) fn payload(&self, ty: &Type, label: &str) -> Option<Option<Type>> {
        Some(match (ty, label) {
            (Type::Optional(_), "None") => None,
            (Type::Optional(t), "Some") | (Type::Result(t, _), "Ok")
                | (Type::Result(_, t), "Err") => Some(t.as_ref().clone()),
            (Type::Enum(name), _) if self.enums[name].contains(label) =>
                self.payloads.get(name).and_then(|m| m.get(label)).cloned(),
            (Type::AppliedEnum(name, args), _) if self.enums[name].contains(label) =>
                self.payloads.get(name).and_then(|m| m.get(label)).map(|t| t.substitute(args)),
            _ => return None,
        })
    }

    pub(super) fn cases(&self, ty: &Type) -> Option<Map<Option<Type>>> {
        Some(match ty {
            Type::Enum(n) | Type::AppliedEnum(n, _) => self.enums[n].iter().map(|label| {
                let payload = self.payload(ty, label).expect("declared case");
                (label.clone(), payload)
            }).collect(),
            Type::Optional(item) => Map::from([
                ("None".into(), None), ("Some".into(), Some(item.as_ref().clone())),
            ]),
            Type::Result(ok, err) => Map::from([
                ("Ok".into(), Some(ok.as_ref().clone())),
                ("Err".into(), Some(err.as_ref().clone())),
            ]),
            _ => return None,
        })
    }
}

impl Cursor<'_> {
    // Qualified labels remain unambiguous even when named e.g. State.None.
    pub(super) fn case_name(&mut self) -> Check<String> {
        let t = self.cur();
        if matches!(t.text, "Some" | "None" | "Ok" | "Err") {
            self.take(t.text);
            return Ok(t.text.into());
        }
        self.name()
    }

    // Decode only data literals. Never call the expression parser, including
    // when a record, list or payload is nested inside another value.
    pub(super) fn data(&mut self, p: &Program, expected: &Type) -> Check<Value> {
        let at = self.cur();
        match expected {
            Type::Domain(name) => {
                self.expect(short(name))?;
                self.expect("(")?;
                let n = self.bound()?;
                self.expect(")")?;
                p.checked_domain(name, n, at.start)
            }
            Type::Record(name) | Type::Applied(name, _) => {
                if self.0.get(1).map(|t| t.text) != Some(short(name)) {
                    return Err(error(at, "ST120", format!("expected new {name}")));
                }
                // Checking the name first ensures descent follows the finite
                // declared type, even if the input repeats a constructor.
                self.expect("new")?;
                self.expect(short(name))?;
                let value = self.record_fields(p, None, 0, expected.clone())?.into_data()
                    .ok_or_else(|| error(at, "ST120", "invalid record literal"))?;
                Ok(Value::Record(Arc::new(value)))
            }
            Type::List(item) => {
                self.expect("[")?;
                let mut values = Vec::new();
                if !self.take("]") {
                    loop {
                        values.push(self.data(p, item)?);
                        if self.take("]") { break; }
                        self.expect(",")?;
                    }
                }
                Ok(Value::List(item.as_ref().clone(), values.into()))
            }
            Type::Enum(_) | Type::AppliedEnum(..) | Type::Optional(_) | Type::Result(_, _) => {
                if let Type::Enum(name) | Type::AppliedEnum(name, _) = expected {
                    self.expect(short(name))?;
                    self.expect(".")?;
                }
                let label = self.case_name()?;
                let payload = p.payload(expected, &label)
                    .ok_or_else(|| error(at, "ST120", "unknown case for this input type"))?;
                if let Some(item) = payload {
                    self.expect("(")?;
                    let value = self.data(p, &item)?;
                    self.expect(")")?;
                    Ok(Value::Tagged(expected.clone(), label, Some(Arc::new(value))))
                } else if let Type::Enum(name) = expected {
                    Ok(Value::Variant(name.clone(), label))
                } else {
                    Ok(Value::Tagged(expected.clone(), label, None))
                }
            }
            _ => {
                let value = self.literal()?;
                if &value.ty() != expected {
                    return Err(error(at, "ST120", format!("expected {expected:?} literal")));
                }
                Ok(value)
            }
        }
    }
}

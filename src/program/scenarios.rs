//! A scenario is a typed, literal fixture and one ordinary assertion. It
//! exercises the same guard entry as the host, without any writer authority.
use super::compiler::{error, Check, Cursor};
use super::*;

const PREFIX: &str = "scenario: ";

/// A pure guard check. Titles and decision labels are visible to the caller.
/// Request fields, register facts and simulated private inputs are omitted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScenarioResult {
    pub name: String,
    pub expected: String,
    /// A mismatch retains the observed decision. A runtime fault leaves it absent.
    pub actual: Option<String>,
    pub failure: Option<Diagnostic>,
}

// Only the compiler-generated Decision and its unit case can be displayed.
pub(super) fn decision(value: &Value) -> Option<String> {
    let Value::Tagged(Type::Enum(name), tag, Some(payload)) = value else { return None };
    if name != "Decision" { return None; }
    let Value::Variant(_, case) = payload.as_ref() else { return None };
    Some(format!("{tag}({case})"))
}

pub(super) struct Observation {
    site: usize,
    actual: Option<String>,
}

impl Observation {
    // Other comparisons inside the guard may involve private values.
    pub(super) fn compared(&mut self, at: usize, value: &Value) {
        if at == self.site {
            self.actual = decision(value);
        }
    }
}

// The compiler creates a single equality assertion for each scenario.
// Reading its expected decision is independent of executing the assertion.
pub(super) fn expectation(test: &Test) -> (String, usize) {
    let [Statement::Assert(Expr::Binary("==", _, rhs, site), _)] = test.body.as_slice()
        else { unreachable!("compiled scenario assertion") };
    let Expr::Literal(expected) = rhs.as_ref() else { unreachable!("scenario expectation") };
    (decision(expected).expect("compiled guard expectation"), *site)
}

impl Program {
    /// Run each compiled scenario once using the same assertions, limits and
    /// diagnostics as `run_scenarios`. This never calls a tool or a writer.
    pub fn scenario_results(&self) -> Vec<ScenarioResult> {
        self.tests.iter().filter(|t| t.scenario).map(|test| {
            let (expected, site) = expectation(test);
            let mut engine = Engine::new(self);
            engine.scenario = Some(Observation { site, actual: None });
            let failure = engine.test_failure(test);
            ScenarioResult {
                name: test.name[PREFIX.len()..].to_owned(),
                expected,
                actual: engine.scenario.and_then(|o| o.actual),
                failure,
            }
        }).collect()
    }
}

impl Cursor<'_> {
    pub(super) fn scenario(&mut self, p: &Program) -> Check<Test> {
        let at = self.cur();
        let guard = p.guard().ok_or_else(|| error(at, "ST170", "declare a guard before its scenarios"))?;
        let title = self.string()?;
        if title.trim().is_empty() || title.len() > 160 || title.chars().any(char::is_control) {
            return Err(error(at, "ST110", "expected a single-line scenario name of 1–160 bytes"));
        }
        let name = format!("{PREFIX}{title}");
        if p.tests.iter().any(|test| test.name == name) {
            return Err(error(at, "ST110", "duplicate scenario name"));
        }

        // Use the generated public record. The sensitive slot never appears
        // here, even for a test. Only a simulated predicate result may enter.
        self.expect("{")?;
        let shape = &p.types["Proposal"];
        let mut fields = Map::new();
        for (label, key) in [
            ("request", "args"), ("facts", "facts"), ("approved", "approved"), ("passed", "passed"),
        ] {
            if key == "passed" && guard.screening.is_none() { continue; }
            self.expect(label)?;
            let value = self.data(p, &shape[key]).map_err(|mut d| {
                // Never echo untrusted fixture fields or values into a report.
                d.message = format!("expected a literal matching the guard's {label} type");
                d
            })?;
            fields.insert(key.to_owned(), value);
        }
        let proposal = Value::Record(Arc::new(Record { ty: Type::Record("Proposal".into()), fields }));
        let call = Expr::Call(guard.name.clone(), vec![Expr::Literal(proposal)], at.start, vec![]);
        let site = self.cur();
        self.expect("expect")?;
        let tag = self.cur();
        let payload = match tag.text {
            "Apply" => "Operation",
            "Hold" | "Reject" => "Reason",
            _ => return Err(error(tag, "ST170", "expected Apply, Hold or Reject")),
        };
        self.take(tag.text);
        self.expect("(")?;
        let variant_at = self.cur();
        let variant = self.case_name()?;
        if !p.enums[payload].contains(&variant) {
            return Err(error(variant_at, "ST170", format!("expected a declared {payload} case")));
        }
        self.expect(")")?;
        self.expect("}")?;

        let value = Value::Variant(payload.into(), variant);
        let expected = Value::Tagged(Type::Enum("Decision".into()), tag.text.into(), Some(Arc::new(value)));
        let equal = Expr::Binary("==", Box::new(call), Box::new(Expr::Literal(expected)), site.start);
        Ok(Test { scenario: true, name, start: at.start, body: vec![Statement::Assert(equal, site.start)] })
    }
}

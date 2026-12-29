//! Bounded differential tests for standalone, non-sensitive guards.
//! Every proposal passes through the regular literal decoder and pure evaluator.
use super::{compile, scenarios, Engine, Program, Type};
use crate::lexer::Kind;
use std::collections::BTreeSet;

const MAX_FIELDS: usize = 8;
const MAX_FLAGS: usize = 4;
const MAX_POINTS: usize = 32;
const MIXED_CASES: usize = 64;

type Check<T> = Result<T, &'static str>;

/// The search stops at the first decision change or the end of the sample.
pub struct Report {
    pub cases: usize,
    pub difference: Option<Difference>,
}

/// Only the decision labels are meant for logs. The replay contains candidate
/// source and a single synthetic scenario, so keep it with the reviewed sources.
pub struct Difference {
    pub expected: String,
    pub observed: String,
    pub reductions: usize,
    pub replay: String,
}

// Skip comments and existing tests, including their titles and literals. Test
// offsets are the compiler's title positions. Strings are single lexer tokens.
fn declarations(source: &[u8], program: &Program, mut points: Option<&mut BTreeSet<i64>>) -> Check<String> {
    let tokens = crate::source_tokens(source, true).map_err(|_| "invalid source")?;
    let text = std::str::from_utf8(source).map_err(|_| "invalid source")?;
    let mut titles = program.tests.iter().map(|test| test.start).peekable();
    let mut result = String::new();
    let mut end = 0;
    let mut i = 0;
    while i + 1 < tokens.len() {
        if titles.peek() == Some(&tokens[i + 1].start) {
            titles.next();
            i += 3; // test or scenario, title, opening brace
            let mut depth = 1;
            while depth > 0 {
                match tokens.get(i).ok_or("invalid fixture")?.text {
                    "{" => depth += 1,
                    "}" => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
            end = tokens[i - 1].end;
            result.push('\n');
            continue;
        }
        let t = tokens[i];
        let space = &text[end..t.start];
        result.push_str(if space.contains("//") { "\n" } else { space });
        result.push_str(t.text);
        end = t.end;
        if let (Kind::Uint, Some(points)) = (t.kind, points.as_deref_mut()) {
            let n = t.text.parse::<i128>().map_err(|_| "invalid threshold")?;
            // '-' can mean subtraction or a negative literal. Cover both
            // readings and discard neighbours outside the signed range.
            for point in [Some(n), (tokens[i - 1].text == "-").then_some(-n)].into_iter().flatten() {
                for v in [point - 1, point, point + 1] {
                    if let Ok(value) = i64::try_from(v) {
                        points.insert(value);
                    }
                }
            }
            if points.len() > MAX_POINTS {
                return Err("more than 32 boundary values");
            }
        }
        i += 1;
    }
    Ok(result)
}

struct Field<'a> {
    name: &'a str,
    ty: &'a Type,
    low: i64,
    high: i64,
}

struct Layout<'a> {
    fields: Vec<Field<'a>>,
    split: usize,
    flags: usize,
}

impl<'a> Layout<'a> {
    fn new(p: &'a Program) -> Check<Self> {
        let mut fields = Vec::new();
        let mut flags = 1; // approved
        for (name, ty) in p.types["Args"].iter().chain(&p.types["Facts"]) {
            let (low, high) = match ty {
                Type::Int => (i64::MIN, i64::MAX),
                Type::Domain(unit) => p.domains[unit],
                Type::Bool => {
                    flags += 1;
                    (0, 1)
                }
                _ => return Err("expected only Int, integer domain or Bool fields"),
            };
            fields.push(Field { name, ty, low, high });
        }
        fields.push(Field { name: "approved", ty: &Type::Bool, low: 0, high: 1 });
        if fields.len() > MAX_FIELDS || (flags != fields.len() && flags > MAX_FLAGS) {
            return Err("at most eight fields including approval, with up to four flags in a numeric guard");
        }
        Ok(Self { fields, split: p.types["Args"].len(), flags })
    }

    fn records(&self, values: &[i64]) -> (String, String, bool) {
        let render = |start, end| {
            self.fields[start..end]
                .iter()
                .zip(&values[start..end])
                .map(|(field, n)| {
                    let value = match field.ty {
                        Type::Domain(unit) => format!("{unit}({n})"),
                        Type::Bool => (*n != 0).to_string(),
                        _ => n.to_string(),
                    };
                    format!("{}: {value}", field.name)
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let last = values.len() - 1;
        (
            format!("new Args {{ {} }}", render(0, self.split)),
            format!("new Facts {{ {} }}", render(self.split, last)),
            values[last] != 0,
        )
    }
}

struct Comparison<'a> {
    layout: Layout<'a>,
    old: &'a Program,
    new: &'a Program,
    entry: &'a str,
}

impl Comparison<'_> {
    fn decisions(&self, values: &[i64]) -> Check<(String, String)> {
        let (args, facts, approved) = self.layout.records(values);
        let proposal = format!("new Proposal {{ args: {args}, facts: {facts}, approved: {approved} }}");
        let decide = |p: &Program| {
            let result = p
                .evaluate_with(self.entry, Some(proposal.as_bytes()), &mut Engine::new(p))
                .map_err(|_| "guard evaluation failed during generation")?;
            scenarios::decision(&result).ok_or("invalid guard result")
        };
        Ok((decide(self.old)?, decide(self.new)?))
    }

    // Try the legal value closest to zero, then bisect towards the original
    // value. Preserve both decisions, including each reason. At most 65 trials
    // per field, even for i64::MIN. This is a greedy reduction, not a proof.
    fn reduce(&self, values: &mut [i64], failure: &(String, String)) -> Check<usize> {
        let mut changes = 0;
        for (i, field) in self.layout.fields.iter().enumerate() {
            let original = values[i];
            let mut target = 0i64.clamp(field.low, field.high);
            if target == original {
                continue;
            }
            let mut keep = original;
            values[i] = target;
            if &self.decisions(values)? == failure {
                keep = target;
            } else {
                while keep.abs_diff(target) > 1 {
                    let trial = keep.midpoint(target);
                    values[i] = trial;
                    if &self.decisions(values)? == failure {
                        keep = trial;
                    } else {
                        target = trial;
                    }
                }
            }
            values[i] = keep;
            changes += usize::from(keep != original);
        }
        Ok(changes)
    }
}

// A fixed generator and explicit u64 arithmetic keep seeds portable. Only
// synthetic probe order and values depend on this state.
struct Seed(u64);
impl Seed {
    fn pick(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 32) % n as u64) as usize
    }
}

/// Compare two guard revisions without reading clocks, files or host data.
/// A successful search without a witness only covers the generated cases.
pub fn compare(reference: &[u8], candidate: &[u8], seed: u64) -> Check<Report> {
    let old = compile(reference).map_err(|_| "expected a valid standalone reference guard")?;
    let new = compile(candidate).map_err(|_| "expected a valid standalone candidate guard")?;
    let a = old.guard().ok_or("expected a reference guard")?;
    let b = new.guard().ok_or("expected a candidate guard")?;
    if a.screening.is_some() || b.screening.is_some() || !old.labels.is_empty() || !new.labels.is_empty() {
        return Err("cannot generate cases for sensitive guards");
    }
    if a.name != b.name
        || a.register != b.register
        || a.destination != b.destination
        || a.operation != b.operation
        || a.seconds != b.seconds
        || old.signature(&a.name) != new.signature(&b.name)
    {
        return Err("guard routes, expiry and signatures must match");
    }
    let layout = Layout::new(&old)?;
    let flags_only = layout.flags == layout.fields.len();
    let comparison = Comparison { old: &old, new: &new, entry: &a.name, layout };
    let mut points = BTreeSet::from([-1, 0, 1]);
    if !flags_only {
        declarations(reference, &old, Some(&mut points))?;
    }
    let body = declarations(candidate, &new, (!flags_only).then_some(&mut points))?;
    let mut points = points.into_iter().collect::<Vec<_>>();
    let mut rng = Seed(seed);
    for i in (1..points.len()).rev() {
        let j = rng.pick(i + 1);
        points.swap(i, j);
    }
    let masks = 1 << comparison.layout.flags;
    let sweep = points.len() * masks;
    // Boolean-only layouts have at most 256 inputs. Visit each exactly once.
    let cases = if flags_only { masks } else { sweep + MIXED_CASES };
    for index in 0..cases {
        // First cover every boundary under every flag combination, including
        // matched request/fact pairs. Then vary the fields independently.
        let mut mask = (index % masks) ^ (masks >> 1);
        let mut values = Vec::new();
        for field in &comparison.layout.fields {
            let n = if field.ty == &Type::Bool {
                let bit = mask & 1;
                mask >>= 1;
                bit as i64
            } else if index < sweep {
                points[index / masks]
            } else {
                points[rng.pick(points.len())]
            };
            values.push(n.clamp(field.low, field.high));
        }
        let decisions = comparison.decisions(&values)?;
        if decisions.0 == decisions.1 {
            continue;
        }
        let reductions = comparison.reduce(&mut values, &decisions)?;
        let (args, facts, approved) = comparison.layout.records(&values);
        let replay = format!("{}\n\nscenario \"generated seed {seed}\" {{\n    request {args}\n    facts {facts}\n    approved {approved}\n    expect {}\n}}\n",
            body.trim(), decisions.0);
        let verified = compile(replay.as_bytes()).map_err(|_| "cannot compile reduced replay")?;
        let results = verified.scenario_results();
        if results.len() != 1
            || results[0].expected != decisions.0
            || results[0].actual.as_ref() != Some(&decisions.1)
            || results[0].failure.as_ref().is_none_or(|d| d.code != "ST201")
        {
            return Err("could not reproduce the decision change");
        }
        let difference = Difference { expected: decisions.0, observed: decisions.1, reductions, replay };
        return Ok(Report { cases: index + 1, difference: Some(difference) });
    }
    Ok(Report { cases, difference: None })
}

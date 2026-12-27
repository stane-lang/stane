//! Optional, bounded trace of the actual interpreter. No input bytes, record
//! fields or literal values enter the report. Branches can still be sensitive.
use super::*;
use std::fmt::Write;

// The Rust renderer emits a standalone, script-free document at runtime.
const REPORT_HEADER: &str = r###"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<title>Stane decision trace</title>
<style>
*{box-sizing:border-box}
body{margin:0;background:#101722;color:#f0f5fc;font:16px/1.45 system-ui,sans-serif}
main{max-width:820px;margin:0 auto;padding:6vh 5vw}
header,footer{border-block:1px solid #35445b;padding:1.25rem 0}
span{letter-spacing:.16em;font-size:.78rem;color:#9fdecf;font-weight:bold}
h1{font:600 clamp(1.65rem,5vw,2.6rem)/1.2 system-ui;margin:.6em 0 .2em;overflow-wrap:anywhere}
p,small,footer{color:#b4c2d6;margin:.4rem 0}
ol{list-style:none;padding:0;margin:2rem 0;counter-reset:step}
li{position:relative;margin:0 0 0 1rem;padding:0 0 1.35rem 2.25rem;display:grid;grid-template-columns:6rem 1fr auto;align-items:baseline;gap:.4rem;counter-increment:step}
li:before{content:counter(step);position:absolute;left:-1rem;top:0;width:2rem;text-align:center;border-radius:1rem;color:#a9efda;background:#203842;font:14px/2rem monospace}
li:not(:last-child):after{content:"";position:absolute;left:-1px;top:2rem;bottom:0;border-left:2px solid #345361}
code,small{font:14px/1.5 ui-monospace,monospace;overflow-wrap:anywhere}
code{color:#a9efda}footer{font-size:.85rem}
@media(max-width:620px){li{grid-template-columns:1fr;gap:.1rem}small{margin:0}}
@media print{body,li:before{background:white}body,code,span,small,footer,p,li:before{color:#111}}
</style></head><body><main>
"###;

#[derive(Default)]
pub(super) struct Trace {
    steps: Vec<(usize, &'static str, String)>,
    truncated: bool,
}

impl Engine<'_> {
    pub(super) fn note(&mut self, at: usize, kind: &'static str, detail: &str) {
        if let Some(trace) = self.trace.as_mut() {
            if trace.steps.len() < 256 {
                trace.steps.push((at, kind, detail.to_owned()));
            } else {
                trace.truncated = true;
            }
        }
    }
}

pub(super) fn label(value: &Value) -> String {
    match value {
        Value::Variant(_, case) => case.clone(),
        Value::Tagged(_, case, Some(v)) if matches!(v.as_ref(), Value::Variant(..) | Value::Tagged(..)) =>
            format!("{case} / {}", label(v)),
        Value::Tagged(_, case, _) => case.clone(),
        Value::Text(_) => "Text".to_owned(),
        Value::Int(_) => "Int".to_owned(),
        Value::Domain(name, _) => short(name).to_owned(),
        Value::Bool(_) => "Bool".to_owned(),
        Value::List(..) => "List".to_owned(),
        Value::Record(r) => r.ty.record_label().to_owned(),
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        .replace('"', "&quot;").replace('\'', "&#39;")
}

impl Program {
    /// Inspection uses the compiler's symbol tables, with no test or entry execution.
    pub fn inspect(&self) -> String {
        let mut report = String::new();
        for path in self.source_files() {
            let _ = writeln!(report, "source {}", path.display());
        }
        for (owner, names) in &self.exports {
            let names = names.iter().map(String::as_str).collect::<Vec<_>>().join(", ");
            let _ = writeln!(report, "module {owner} exports {names}");
        }
        for (name, (low, high)) in &self.domains {
            if let Some((owner, key)) = name.rsplit_once("::") {
                if !self.exports.get(owner).is_some_and(|names| names.contains(key)) { continue; }
            }
            let _ = writeln!(report, "domain {name} within {low}..{high}");
        }
        for (name, rule) in &self.constraints {
            if let Some((owner, key)) = name.rsplit_once("::") {
                if !self.exports.get(owner).is_some_and(|names| names.contains(key)) { continue; }
            }
            let _ = writeln!(report, "constraint {name} within {} to {}{}", rule.minimum, rule.maximum,
                rule.equal.as_ref().map(|k| format!(" matching trusted {k}")).unwrap_or_default());
        }
        for (name, group) in &self.checks {
            let _ = writeln!(report, "library guard {name} with {} requirements", group.rules.len());
        }
        if self.scenario_count() > 0 {
            let _ = writeln!(report, "{} scenarios", self.scenario_count());
        }
        for (record, field) in self.sensitive_fields() {
            let _ = writeln!(report, "sensitive {record}.{field}");
        }
        if let Some(route) = self.handoff() {
            let _ = writeln!(report, "handoff {} from {} to {}", route.function, route.source, route.destination);
        }
        if let Some(g) = self.guard() {
            let _ = writeln!(report, "guard {} from {} permits {} on {} once for {}s",
                g.name, g.register, g.operation, g.destination, g.seconds);
            if let Some(s) = &g.screening {
                let _ = writeln!(report, "check {}.{} within {} to {} once, purpose {}",
                    s.record, s.field, s.low, s.high, s.purpose);
            }
        }
        for (name, f) in &self.functions {
            if name.contains("::") { continue; }
            if let Some(generic) = self.generic_functions.get(name) {
                let _ = writeln!(report, "generic fn {name}<{}>", generic.params.join(", "));
                continue;
            }
            let args = f.params.iter().map(|(_, t)| t.label()).collect::<Vec<_>>().join(", ");
            let _ = writeln!(report, "pure {name}({args}) -> {}", f.output.label());
        }
        for (name, flow) in &self.flows {
            let _ = writeln!(report, "managed {name} requires {} via {}", flow.policy, flow.tool);
        }
        let _ = writeln!(report, "{} native tests", self.test_count());
        report
    }

    /// Evaluate once, with the normal data decoder, call limits and engine.
    pub fn trace_html(&self, entry: &str, input: Option<&[u8]>) -> Result<String, EvalError> {
        let mut engine = Engine::new(self);
        engine.trace = Some(Trace::default());
        let result = self.evaluate_with(entry, input, &mut engine)?;
        if result.render().is_none() {
            return Err(EvalError::Program(Diagnostic::new("ST130", 0, 0, "result exceeds output limit")));
        }
        let trace = engine.trace.unwrap();
        let mut html = String::from(REPORT_HEADER);
        let _ = write!(html, "<header><span>STANE &nbsp; / &nbsp; PURE DECISION</span><h1>{}</h1><p>Entry · {}</p></header><ol>",
            escape(&label(&result)), escape(entry));
        for (at, kind, detail) in trace.steps {
            let mut location = String::new();
            if let Some((path, data)) = self.sources.0.get(at / modules::STRIDE) {
                let local = Diagnostic::new("", at % modules::STRIDE, 0, "");
                let (line, column) = local.line_column(data);
                let file = path.file_name().unwrap_or_default().to_string_lossy();
                location = if at == 0 && kind == "Call" {
                    escape(&file)
                } else {
                    format!("{}:{line}:{column}", escape(&file))
                };
            }
            let _ = write!(html, "<li><strong>{kind}</strong><code>{}</code><small>{location}</small></li>",
                escape(&detail));
        }
        html.push_str("</ol>");
        if trace.truncated { html.push_str("<p>Only the first 256 events are shown.</p>"); }
        html.push_str("<footer>Pure evaluation only. No tool was called. Input values are omitted. Treat the decision and branches as sensitive.</footer></main></body></html>");
        Ok(html)
    }
}

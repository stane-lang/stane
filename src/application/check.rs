//! M31. Only a guard's Apply arm introduces authority. Lower it to a closed
//! tree whose leaves either use that exact operation and argument or cancel.
//! Permits never become ordinary Stane values, literals or agent messages.
use super::super::compiler::{error, Check, Cursor};
use crate::lexer::{Kind, Token};
use crate::Diagnostic;

#[derive(Debug)]
pub(super) struct Plan {
    pub(super) name: String,
    pub(super) task: String,
    pub(super) task_file: String,
    pub(super) handoff: Option<HandoffBinding>,
    pub(super) guard: String,
    pub(super) guard_file: String,
    pub(super) operation: String,
    apply: Disposition,
}

#[derive(Debug)]
pub(super) struct HandoffBinding {
    pub(super) function: String,
    pub(super) file: String,
    pub(super) destination: String,
    pub(super) at: usize,
}

#[derive(Debug)]
enum Disposition {
    Perform,
    Cancel,
    When {
        field: String,
        at: usize,
        yes: Box<Self>,
        no: Box<Self>,
    },
}

impl Plan {
    /// Check both sides before dispatch, including fields on unchosen paths.
    pub(super) fn check_fields(&self, is_bool: impl Fn(&str) -> bool) -> Check<()> {
        let mut pending = vec![&self.apply];
        while let Some(node) = pending.pop() {
            if let Disposition::When { field, at, yes, no } = node {
                if !is_bool(field) {
                    return Err(Diagnostic::new(
                        "ST120", *at, *at + field.len(),
                        "expected a public Bool field of the evaluated proposal",
                    ));
                }
                pending.push(no);
                pending.push(yes);
            }
        }
        Ok(())
    }

    /// This selects the Apply path only. The writer must still revalidate
    /// current authority and consume the corresponding grant at commit time.
    pub(super) fn should_perform(&self, read: impl Fn(&str) -> Option<bool>) -> Option<bool> {
        let mut node = &self.apply;
        loop {
            match node {
                Disposition::Perform => return Some(true),
                Disposition::Cancel => return Some(false),
                Disposition::When { field, yes, no, .. } => {
                    node = if read(field)? { yes } else { no };
                }
            }
        }
    }
}

fn file(c: &mut Cursor<'_>) -> Check<String> {
    c.expect("from")?;
    let at = c.token(Kind::Str, "a sibling .stane file")?;
    let path = &at.text[1..at.text.len() - 1];
    if !path.strip_suffix(".stane").is_some_and(|stem| {
        (1..=64).contains(&stem.len()) &&
            stem.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    }) {
        return Err(error(at, "ST406", "use a simple sibling .stane filename"));
    }
    Ok(path.to_owned())
}

fn binding(c: &mut Cursor<'_>, in_scope: &[&str]) -> Check<String> {
    let at = c.cur();
    let name = c.name()?;
    if in_scope.contains(&name.as_str()) || matches!(name.as_str(),
        "application" | "guard" | "from" | "run" | "evaluate" | "using" | "cancel"
        | "Apply" | "Reject" | "Hold" | "Cancelled" | "child")
    {
        return Err(error(at, "ST110", "use a fresh application binding"));
    }
    Ok(name)
}

fn argument(c: &mut Cursor<'_>, proposal: &str) -> Check<()> {
    c.expect("(")?;
    if !c.take(proposal) || !c.take(")") {
        return Err(error(c.cur(), "ST402", "use the exact unchanged task proposal"));
    }
    Ok(())
}

fn immutable(c: &Cursor<'_>) -> Check<()> {
    if matches!(c.cur().text, "set" | "var") {
        return Err(error(c.cur(), "ST402", "application bindings are immutable"));
    }
    Ok(())
}

struct Grant<'a> {
    operation: &'a str,
    proposal: &'a str,
    decision: &'a str,
    permit: &'a str,
    used: bool,
}

impl Grant<'_> {
    fn consume(&mut self, c: &mut Cursor<'_>) -> Check<()> {
        if !c.take(self.operation) {
            return Err(error(c.cur(), "ST403", "operation is outside this permit"));
        }
        argument(c, self.proposal)?;
        if !c.take("using") || !c.take(self.permit) {
            return Err(error(c.cur(), "ST403", "use the permit bound by this Apply arm"));
        }
        self.used = true;
        Ok(())
    }

    // A path consumes its closing brace. A conditional's first arm must
    // return, so a missing else means the remaining statements form its
    // false path. There is no continuation after two terminal branches.
    fn path(&mut self, c: &mut Cursor<'_>, depth: usize) -> Check<Disposition> {
        immutable(c)?;
        let result = if c.take("if") {
            if depth >= 16 {
                return Err(error(c.cur(), "ST130", "at most 16 nested application conditions"));
            }
            let negate = c.take("not");
            if !c.take(self.proposal) || !c.take(".") {
                return Err(error(c.cur(), "ST402", "branch only on the evaluated proposal"));
            }
            let at = c.cur().start;
            let field = c.name()?;
            c.expect("{")?;
            let mut yes = Box::new(self.path(c, depth + 1)?);
            let explicit_else = c.take("else");
            if explicit_else { c.expect("{")?; }
            let mut no = Box::new(self.path(c, depth + 1)?);
            if negate { std::mem::swap(&mut yes, &mut no); }
            let choice = Disposition::When { field, at, yes, no };
            if !explicit_else { return Ok(choice); }
            choice
        } else if c.take("return") {
            if !c.take("perform") {
                return Err(error(c.cur(), "ST404", "consume or cancel the permit before returning"));
            }
            self.consume(c)?;
            Disposition::Perform
        } else if c.take("let") {
            let receipt = binding(c, &[self.proposal, self.decision, self.permit, self.operation])?;
            c.expect("=")?;
            if !c.take("perform") {
                return Err(error(c.cur(), "ST403", "a permit cannot be copied, made or delegated"));
            }
            self.consume(c)?;
            returned(c, &receipt)?;
            Disposition::Perform
        } else if c.take("cancel") {
            if !c.take(self.permit) {
                return Err(error(c.cur(), "ST403", "cancel only this Apply permit"));
            }
            returned(c, "Cancelled")?;
            Disposition::Cancel
        } else {
            return Err(error(c.cur(), "ST404", "each Apply path must use or cancel its permit"));
        };
        if !c.take("}") {
            return Err(error(c.cur(), "ST405", "unreachable statement after a terminal path"));
        }
        Ok(result)
    }
}

// After cancellation or a named receipt the only remaining obligation
// is to return that exact outcome. No second action can use the grant.
fn returned(c: &mut Cursor<'_>, expected: &str) -> Check<()> {
    let returning = c.take("return");
    immutable(c)?;
    if matches!(c.cur().text, "let" | "cancel" | "perform") {
        return Err(error(c.cur(), "ST401", "the permit was already consumed on this path"));
    }
    if !returning || !c.take(expected) {
        return Err(error(c.cur(), "ST404", "return the original outcome after using the permit"));
    }
    Ok(())
}

pub(super) fn parse(source: &[u8]) -> Check<Plan> {
    let tokens = crate::source_tokens(source, true)?;
    let mut c = Cursor(&tokens);
    c.expect("stane")?;
    if !c.take("\"next\"") {
        return Err(error(c.cur(), "ST102", "applications require the next edition"));
    }
    c.expect("application")?;
    let name = c.name()?;
    c.expect("{")?;
    c.expect("task")?;
    let task = c.name()?;
    let task_file = file(&mut c)?;
    let link = if c.take("handoff") {
        let at = c.cur().start;
        let function = binding(&mut c, &[&task, "input"])?;
        Some((function, file(&mut c)?, at))
    } else { None };
    c.expect("guard")?;
    let guard = c.name()?;
    let guard_file = file(&mut c)?;
    if task_file.eq_ignore_ascii_case(&guard_file) {
        return Err(error(c.cur(), "ST406", "bind separate task and guard files"));
    }
    if !c.take("allow") || !c.take("{") || c.cur().kind != Kind::Ident {
        return Err(error(c.cur(), "ST403", "allow exactly the protected operation"));
    }
    let operation = c.name()?;
    let handoff = if let Some((function, file, at)) = link {
        if file.eq_ignore_ascii_case(&task_file) || file.eq_ignore_ascii_case(&guard_file) {
            return Err(error(c.cur(), "ST406", "bind a separate handoff file"));
        }
        if function == guard || function == operation {
            return Err(error(c.cur(), "ST110", "use a distinct handoff function"));
        }
        if !c.take("on") {
            return Err(error(c.cur(), "ST342", "pin the protected destination with on"));
        }
        Some(HandoffBinding { function, file, destination: c.name()?, at })
    } else { None };
    if !c.take("}") {
        return Err(error(c.cur(), "ST403", "allow exactly one operation"));
    }
    c.expect("let")?;
    let mut names = vec![task.as_str(), guard.as_str(), operation.as_str()];
    if let Some(route) = &handoff {
        names.extend(["input", &route.function]);
    }
    let result = binding(&mut c, &names)?;
    c.expect("=")?;
    c.expect("run")?;
    if !c.take(&task) {
        return Err(error(c.cur(), "ST406", "run the bound task"));
    }
    c.expect("(")?;
    c.expect("input")?;
    c.expect(")")?;
    immutable(&c)?;
    names.push(&result);
    let prepared;
    let proposal = if let Some(route) = &handoff {
        c.expect("let")?;
        prepared = binding(&mut c, &names)?;
        c.expect("=")?;
        if !c.take(&route.function) {
            return Err(error(c.cur(), "ST342", "apply the bound handoff before the guard"));
        }
        argument(&mut c, &result)?;
        immutable(&c)?;
        names.push(&prepared);
        &prepared
    } else { &result };
    c.expect("let")?;
    let decision = binding(&mut c, &names)?;
    c.expect("=")?;
    if !c.take("evaluate") || !c.take(&guard) {
        return Err(error(c.cur(), "ST403", "only the bound guard supplies a decision"));
    }
    argument(&mut c, proposal)?;
    immutable(&c)?;
    if !c.take("match") || !c.take(&decision) {
        return Err(error(c.cur(), "ST404", "match this guard decision exhaustively"));
    }
    c.expect("{")?;
    let mut apply = None;
    let mut hold = false;
    let mut reject = false;
    while !c.take("}") {
        let at = c.cur();
        let outcome = at.text;
        match outcome {
            "Apply" if apply.is_none() => {}
            "Hold" if !hold => hold = true,
            "Reject" if !reject => reject = true,
            _ => return Err(error(at, "ST404", "expected each of Apply, Hold and Reject once")),
        }
        c.expect(outcome)?;
        c.expect("(")?;
        let payload = binding(&mut c, &[proposal, &decision, &operation])?;
        c.expect(")")?;
        c.expect("=>")?;
        c.expect("{")?;
        if outcome == "Apply" {
            let mut grant = Grant {
                operation: &operation, proposal, decision: &decision,
                permit: &payload, used: false,
            };
            apply = Some(grant.path(&mut c, 0)?);
            if !grant.used {
                return Err(error(at, "ST403", "the allowed operation has no perform path"));
            }
        } else {
            forward(&mut c, at, &payload)?;
        }
        c.take(",");
    }
    let apply = apply.filter(|_| hold && reject)
        .ok_or_else(|| error(c.cur(), "ST404", "handle Apply, Hold and Reject exactly once"))?;
    c.expect("}")?;
    if !c.end() {
        return Err(error(c.cur(), "ST101", "unexpected source after application"));
    }
    Ok(Plan { name, task, task_file, handoff, guard, guard_file, operation, apply })
}

fn forward(c: &mut Cursor<'_>, outcome: Token<'_>, payload: &str) -> Check<()> {
    for word in ["return", outcome.text, "(", payload, ")", "}"] {
        if !c.take(word) {
            return Err(error(c.cur(), "ST403", "a refusal must return its original kind and reason"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = r#"stane "next"
application ReviewEquipment {
    task ReadQuote from "quotes.stane"
    guard VerifyQuote from "review.stane"
    allow { QueueReview }
    let quote = run ReadQuote(input)
    let answer = evaluate VerifyQuote(quote)
    match answer {
        Reject(why) => { return Reject(why) }
        Apply(permit) => { return perform QueueReview(quote) using permit }
        Hold(why) => { return Hold(why) }
    }
}"#;

    const WRITE: &str = "return perform QueueReview(quote) using permit";
    const STOP: &str = "cancel permit return Cancelled";

    fn invalid(source: &str, code: &str) {
        let d = parse(source.as_bytes()).unwrap_err();
        assert_eq!(d.code, code, "{d:?}\n{source}");
        assert!(d.start <= d.end && d.end <= source.len());
    }

    #[test]
    fn checked_handoff_takes_the_draft_and_only_its_output_can_be_guarded() {
        let app = APP
            .replace("guard VerifyQuote", "handoff prepare from \"project.stane\" guard VerifyQuote")
            .replace("QueueReview }", "QueueReview on queue }")
            .replace("quote = run ReadQuote(input)", "draft = run ReadQuote(input) let quote = prepare(draft)");
        let link = parse(app.as_bytes()).unwrap().handoff.unwrap();
        assert_eq!((link.function.as_str(), link.destination.as_str()), ("prepare", "queue"));
        for (old, new, code) in [
            ("on queue", "", "ST342"),
            ("project.stane", "QUOTES.stane", "ST406"),
            ("project.stane", "review.stane", "ST406"),
            ("prepare(draft)", "other(draft)", "ST342"),
            ("prepare(draft)", "prepare(input)", "ST402"),
            ("prepare(draft)", "prepare(draft.amount)", "ST402"),
            ("let quote = prepare(draft)", "", "ST342"),
            ("let quote", "let draft", "ST110"),
            ("VerifyQuote(quote)", "VerifyQuote(draft)", "ST402"),
            ("QueueReview(quote)", "QueueReview(draft)", "ST402"),
            (WRITE, "if draft.ready { cancel permit return Cancelled } return perform QueueReview(quote) using permit", "ST402"),
        ] {
            invalid(&app.replace(old, new), code);
        }
    }

    #[test]
    fn only_apply_owns_a_grant_and_refusals_keep_their_exact_reason() {
        let plan = parse(APP.as_bytes()).unwrap();
        assert_eq!(plan.should_perform(|_| None), Some(true));
        for replacement in [
            "return Reject(why)", "return Hold(Other)", "return Hold(permit)",
            "return perform QueueReview(quote) using why",
            "cancel why return Cancelled",
        ] {
            invalid(&APP.replace("return Hold(why)", replacement), "ST403");
        }
        invalid(&APP.replace("return Reject(why)", WRITE), "ST403");
        invalid(&APP.replace("Hold(why) => { return Hold(why) }", ""), "ST404");
        invalid(&APP.replace("Reject(why) =>", "Hold(why) =>"), "ST403");
        invalid(&APP.replace("Hold(why) =>", "Reject(why) =>"), "ST404");
        invalid(&APP.replace("match answer", "match quote"), "ST404");
    }

    #[test]
    fn mutation_aliases_and_forged_or_reused_authority_are_rejected() {
        for (body, code) in [
            ("set quote.amount = 9 return perform QueueReview(quote) using permit", "ST402"),
            ("return perform QueueReview(quote.amount) using permit", "ST402"),
            ("return perform QueueReview(other) using permit", "ST402"),
            ("return perform Delete(quote) using permit", "ST403"),
            ("return perform QueueReview(quote) using invented", "ST403"),
            ("let copy = permit return perform QueueReview(quote) using copy", "ST403"),
            ("let reuse = delegate Child<Bool>(permit) return reuse", "ST403"),
            ("return permit", "ST404"),
            ("return Cancelled", "ST404"),
            ("cancel permit return perform QueueReview(quote) using permit", "ST401"),
            ("let r = perform QueueReview(quote) using permit cancel permit return r", "ST401"),
            ("let r = perform QueueReview(quote) using permit return perform QueueReview(quote) using permit", "ST401"),
            ("let r = perform QueueReview(quote) using permit return other", "ST404"),
            ("return perform QueueReview(quote) using permit return other", "ST405"),
            ("cancel permit return Cancelled", "ST403"),
        ] {
            invalid(&APP.replace(WRITE, body), code);
        }
        invalid(&APP.replace("match answer", "set quote = other match answer"), "ST402");
        invalid(&APP.replace("evaluate VerifyQuote(quote)", "Apply(forged)"), "ST403");
        invalid(&APP.replace("Apply(permit)", "Apply(quote)"), "ST110");
    }

    #[test]
    fn each_path_consumes_once_and_only_the_selected_fields_are_read() {
        let app = APP.replace(WRITE, &format!(
            "if not quote.ready {{ {STOP} }}
             if quote.disputed {{ {STOP} }} else {{
                 let receipt = perform QueueReview(quote) using permit
                 return receipt
             }}"
        ));
        let plan = parse(app.as_bytes()).unwrap();
        plan.check_fields(|name| matches!(name, "ready" | "disputed")).unwrap();
        let diag = plan.check_fields(|name| name == "ready").unwrap_err();
        assert_eq!(diag.code, "ST120");
        assert_eq!(&app[diag.start..diag.end], "disputed");
        assert_eq!(plan.should_perform(|_| None), None);
        assert_eq!(plan.should_perform(|s| (s == "ready").then_some(true)), None);
        assert_eq!(plan.should_perform(|s| (s == "ready").then_some(false)), Some(false));
        assert_eq!(plan.should_perform(|_| Some(true)), Some(false));
        assert_eq!(plan.should_perform(|s| Some(s == "ready")), Some(true));

        // Two syntactic writes on mutually exclusive paths spend one grant.
        let two = format!("if quote.ready {{ {WRITE} }} else {{ {WRITE} }}");
        parse(APP.replace(WRITE, &two).as_bytes()).unwrap();
        invalid(&APP.replace(WRITE, &format!("if quote.ready {{ {WRITE} }}")), "ST404");
        invalid(&APP.replace(WRITE, &format!("if quote.ready {{ {WRITE} }} else {{ return permit }}")), "ST404");
        invalid(&APP.replace(WRITE, &format!("{two} {WRITE}")), "ST405");
        invalid(&APP.replace(WRITE, &format!("if permit.ready {{ {STOP} }} {WRITE}")), "ST402");
    }

    #[test]
    fn narrow_source_bindings_and_bounded_conditions() {
        invalid(&APP.replace("allow { QueueReview }", ""), "ST403");
        invalid(&APP.replace("allow { QueueReview }", "allow { }"), "ST403");
        invalid(&APP.replace("allow { QueueReview }", "allow { QueueReview, Delete }"), "ST403");
        invalid(&APP.replace("run ReadQuote", "run Other"), "ST406");
        invalid(&APP.replace("evaluate VerifyQuote", "evaluate Other"), "ST403");
        invalid(&APP.replace("stane \"next\"", "stane \"0.1\""), "ST102");
        for name in ["../pay.stane", "review.stane", "REVIEW.stane", "/a.stane", "a.toml", ""] {
            invalid(&APP.replace("quotes.stane", name), "ST406");
        }
        let mut branch = WRITE.to_owned();
        for _ in 0..16 {
            branch = format!("if quote.ready {{ {branch} }} else {{ {STOP} }}");
        }
        parse(APP.replace(WRITE, &branch).as_bytes()).unwrap();
        let deep = format!("if quote.ready {{ {branch} }} else {{ {STOP} }}");
        invalid(&APP.replace(WRITE, &deep), "ST130");
        invalid(&format!("{APP}\n{APP}"), "ST101");
    }
}

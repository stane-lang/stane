//! Reuse the ordinary Stane compiler for types, functions and all literals.
//! Only the closed task grammar below introduces an effect.
use super::{Action, Ask, Body, Budget, Check, Cursor, Fixture, Plan, Program, Step, Tail, Task, Type, error};
use crate::lexer::{Kind, Token};
use crate::program::{builtins, compile_tokens};
use crate::Diagnostic;
use std::collections::{BTreeMap, BTreeSet};

type Agents = BTreeMap<String, (Type, Type)>;
type Children = BTreeMap<String, Plan>;

fn unique(c: &mut Cursor<'_>, names: &mut BTreeSet<String>) -> Check<String> {
    let at = c.cur();
    let name = c.name()?;
    if builtins::known(&name) || !names.insert(name.clone()) {
        return Err(error(at, "ST110", "reserved or duplicate task binding"));
    }
    Ok(name)
}

fn agents(c: &mut Cursor<'_>, p: &Program, names: &mut BTreeSet<String>) -> Check<Agents> {
    let mut declared = Agents::new();
    while c.take("agent") {
        if declared.len() >= 16 {
            return Err(error(c.cur(), "ST130", "at most 16 agents"));
        }
        let name = unique(c, names)?;
        c.expect("(")?;
        let input = c.ty(p)?;
        c.expect(")")?;
        c.expect("->")?;
        declared.insert(name, (input, c.ty(p)?));
    }
    Ok(declared)
}

fn permissions(c: &mut Cursor<'_>, agents: &Agents, children: &Children) -> Check<BTreeSet<String>> {
    c.expect("allow")?;
    c.expect("{")?;
    let mut allowed = BTreeSet::new();
    loop {
        let at = c.cur();
        let name = c.name()?;
        c.expect(".")?;
        let known = if c.take("delegate") {
            children.contains_key(&name)
        } else {
            c.expect("ask")?;
            agents.contains_key(&name)
        };
        if !known || !allowed.insert(name) {
            return Err(error(at, "ST130", "unknown or duplicate task permission"));
        }
        if c.take("}") { break; }
        c.expect(",")?;
    }
    Ok(allowed)
}

fn budget(c: &mut Cursor<'_>) -> Check<Budget> {
    c.expect("budget")?;
    c.expect("{")?;
    let limits = Budget {
        calls: c.limit("calls", 16)?,
        input: c.limit("input", crate::MAX_SOURCE_BYTES)?,
        output: c.limit("output", crate::MAX_SOURCE_BYTES)?,
    };
    c.expect("}")?;
    Ok(limits)
}

fn apply(c: &mut Cursor<'_>, p: &Program, arg: &str, input: &Type, output: &Type) -> Check<String> {
    let at = c.cur();
    let name = p.resolve(c.name()?);
    let valid = p.functions.get(&name).is_some_and(|f| {
        !p.generic_functions.contains_key(&name) && f.params.len() == 1 && &f.params[0].1 == input && &f.output == output
    });
    if !valid {
        return Err(error(at, "ST120", "expected a pure unary function with matching types"));
    }
    c.expect("(")?;
    c.expect(arg)?;
    c.expect(")")?;
    Ok(name)
}

/// Preserve the literal's exact wire size including interior whitespace.
fn literal(c: &mut Cursor<'_>, p: &Program, ty: &Type, source: &[u8]) -> Check<Vec<u8>> {
    let before = c.0;
    let start = c.cur().start;
    c.data(p, ty)?;
    let last = before[before.len() - c.0.len() - 1];
    Ok(source[start..last.end].to_vec())
}

fn fixture(c: &mut Cursor<'_>, task: &Task, source: &[u8]) -> Check<Fixture> {
    c.expect(&task.root.name)?;
    c.expect("(")?;
    let input = literal(c, &task.program, &task.root.input, source)?;
    c.expect(")")?;
    c.expect("{")?;
    let calls = task.root.calls();
    let mut replies = Vec::new();
    let mut agents = Vec::new();
    while !c.take("}") {
        if replies.len() >= task.call_count() {
            return Err(error(c.cur(), "ST130", "too many mock replies for any task path"));
        }
        if !replies.is_empty() { c.expect(",")?; }
        let at = c.cur();
        let name = c.name()?;
        let step = calls.iter().find(|x| x.agent == name)
            .ok_or_else(|| error(at, "ST130", "unknown mock recipient"))?;
        c.expect("=>")?;
        replies.push(literal(c, &task.program, &step.reply, source)?);
        agents.push(name);
    }
    if !paths(&task.root.body, &agents, BTreeSet::from([0])).contains(&agents.len()) {
        return Err(error(c.cur(), "ST130", "mock must describe one complete task path"));
    }
    Ok(Fixture { input, agents, replies })
}

// Check feasible call sequences without evaluating functions or expanding
// every path. A join after a child needs at most 17 distinct offsets, one
// for each possible prefix of the bounded transcript. Playback checks which
// of those paths the actual values select.
fn paths(body: &Body, agents: &[String], mut starts: BTreeSet<usize>) -> BTreeSet<usize> {
    for step in &body.steps {
        if starts.is_empty() { return starts; }
        starts = match &step.action {
            Action::Ask(call) => starts.into_iter()
                .filter(|&i| agents.get(i) == Some(&call.agent))
                .map(|i| i + 1).collect(),
            Action::Parallel(pair) => starts.into_iter()
                .filter(|&i| agents.get(i) == Some(&pair[0].agent)
                    && agents.get(i + 1) == Some(&pair[1].agent))
                .map(|i| i + 2).collect(),
            Action::Delegate { child, .. } => paths(&child.body, agents, starts),
        };
    }
    if matches!(body.tail, Tail::Return(_)) { return starts; }
    let mut ends = BTreeSet::new();
    for arm in body.branches() { ends.extend(paths(arm, agents, starts.clone())); }
    ends
}

// Children are declared before their only parent. Moving a completed plan
// out of the pending map prevents cycles, reuse and exponential expansion.
fn plan(
    c: &mut Cursor<'_>,
    p: &Program,
    declared: &Agents,
    children: &mut Children,
    globals: &mut BTreeSet<String>,
) -> Check<Plan> {
    let name = unique(c, globals)?;
    let mut names = globals.clone();
    c.expect("(")?;
    let previous = unique(c, &mut names)?;
    c.expect(":")?;
    let input = c.ty(p)?;
    c.expect(")")?;
    c.expect("->")?;
    let output = c.ty(p)?;
    c.expect("{")?;
    let allowed = permissions(c, declared, children)?;
    let budget = budget(c)?;
    let mut context = Context { p, declared, children, allowed, used: BTreeSet::new(), output: &output };
    let body = context.body(c, names, previous, input.clone(), budget, 0)?;
    if context.used != context.allowed {
        return Err(error(c.cur(), "ST130", "unused task permission"));
    }
    Ok(Plan { name, input, output, body, budget })
}

struct Context<'a> {
    p: &'a Program,
    declared: &'a Agents,
    children: &'a mut Children,
    allowed: BTreeSet<String>,
    used: BTreeSet<String>,
    output: &'a Type,
}

impl Context<'_> {
    fn inquiry(&mut self, c: &mut Cursor<'_>, previous: &str, ty: &Type) -> Check<Ask> {
        c.expect("ask")?;
        let at = c.cur();
        let agent = c.name()?;
        if !self.allowed.contains(&agent) {
            return Err(error(at, "ST130", "missing permission for this recipient"));
        }
        self.used.insert(agent.clone());
        c.expect("<")?;
        let reply = c.ty(self.p)?;
        c.expect(">")?;
        c.expect("(")?;
        c.expect(previous)?;
        c.expect(")")?;
        let (argument, result) = self.declared.get(&agent)
            .ok_or_else(|| error(at, "ST130", "undeclared agent"))?;
        if argument != ty || result != &reply {
            return Err(error(at, "ST120", "call does not match the declared agent signature"));
        }
        Ok(Ask { agent, input: ty.clone(), reply })
    }

    // Each fork gets its own scope and the remaining budget. The permission
    // set and single-use child declarations are shared across the plan.
    fn body(
        &mut self, c: &mut Cursor<'_>, mut names: BTreeSet<String>,
        mut previous: String, mut ty: Type, mut budget: Budget, depth: usize,
    ) -> Check<Body> {
        let p = self.p;
        let mut max_calls = 0;
        let mut steps = Vec::new();
        while c.take("let") {
            let at = c.cur();
            let next = unique(c, &mut names)?;
            c.expect("=")?;
            let (action, cost, reply) = if c.take("parallel") {
                c.expect("{")?;
                let first = self.inquiry(c, &previous, &ty)?;
                c.expect(",")?;
                let second = self.inquiry(c, &previous, &ty)?;
                c.expect("}")?;
                if first.agent == second.agent {
                    return Err(error(at, "ST130", "parallel readers must be distinct"));
                }
                if first.reply != second.reply {
                    return Err(error(at, "ST120", "parallel readers must return the same type"));
                }
                max_calls += 2;
                let list = Type::List(std::sync::Arc::new(first.reply.clone()));
                p.check_shape(&list, at)?;
                (Action::Parallel(Box::new([first, second])), 2, list)
            } else if c.take("delegate") {
                let target = c.cur();
                let recipient = c.name()?;
                if !self.allowed.contains(&recipient) {
                    return Err(error(target, "ST130", "missing permission for this recipient"));
                }
                self.used.insert(recipient.clone());
                c.expect("<")?;
                let reply = c.ty(p)?;
                c.expect(">")?;
                c.expect("(")?;
                let child = self.children.remove(&recipient)
                    .ok_or_else(|| error(target, "ST130", "expected an unused earlier child"))?;
                if child.output != reply {
                    return Err(error(target, "ST120", "wrong child result type"));
                }
                let project = if c.0.get(1).is_some_and(|t| t.text == "(") {
                    Some(apply(c, p, &previous, &ty, &child.input)?)
                } else {
                    if ty != child.input {
                        return Err(error(target, "ST120", "wrong child input type"));
                    }
                    c.expect(&previous)?;
                    None
                };
                c.expect(")")?;
                let grant = child.budget;
                budget.input = budget.input.checked_sub(grant.input)
                    .ok_or_else(|| error(target, "ST130", "child input allowance exceeds its parent"))?;
                budget.output = budget.output.checked_sub(grant.output)
                    .ok_or_else(|| error(target, "ST130", "child output allowance exceeds its parent"))?;
                max_calls += child.body.max_calls;
                (Action::Delegate { child: Box::new(child), project }, grant.calls, reply)
            } else {
                let ask = self.inquiry(c, &previous, &ty)?;
                let reply = ask.reply.clone();
                max_calls += 1;
                (Action::Ask(ask), 1, reply)
            };
            budget.calls = budget.calls.checked_sub(cost)
                .ok_or_else(|| error(at, "ST130", "task exceeds its declared call budget"))?;
            let guard = if c.take("assert") {
                Some(apply(c, p, &next, &reply, &Type::Bool)?)
            } else {
                None
            };
            ty = reply;
            previous = next;
            steps.push(Step { action, guard, at: at.start });
        }
        let at = c.cur();
        let tail = if c.take("return") {
            Tail::Return(apply(c, p, &previous, &ty, self.output)?)
        } else if depth >= 16 {
            return Err(error(at, "ST130", "at most 16 nested branches per task"));
        } else if c.take("if") {
            let condition = if ty == Type::Bool && c.take(&previous) {
                None
            } else {
                Some(apply(c, p, &previous, &ty, &Type::Bool)?)
            };
            c.expect("{")?;
            let yes = self.body(c, names.clone(), previous.clone(), ty.clone(), budget, depth + 1)?;
            c.expect("else")?;
            c.expect("{")?;
            let no = self.body(c, names, previous, ty, budget, depth + 1)?;
            max_calls += yes.max_calls.max(no.max_calls);
            Tail::If { condition, yes: Box::new(yes), no: Box::new(no), at: at.start }
        } else if c.take("match") {
            c.expect(&previous)?;
            let mut cases = p.cases(&ty)
                .ok_or_else(|| error(at, "ST120", "match requires an enum, Option or Result"))?;
            let mut arms = BTreeMap::new();
            let mut longest = 0;
            c.expect("{")?;
            while !c.take("}") {
                let arm_at = c.cur();
                if let Type::Enum(name) | Type::AppliedEnum(name, _) = &ty {
                    if p.resolve(c.name()?) != *name {
                        return Err(error(arm_at, "ST120", "wrong enum in task match"));
                    }
                    c.expect(".")?;
                }
                let tag = c.case_name()?;
                let payload = cases.remove(&tag)
                    .ok_or_else(|| error(arm_at, "ST110", "unknown or repeated match arm"))?;
                let mut scope = names.clone();
                let (local, item) = if let Some(item) = payload {
                    c.expect("(")?;
                    let local = unique(c, &mut scope)?;
                    c.expect(")")?;
                    (local, item)
                } else {
                    (previous.clone(), ty.clone())
                };
                c.expect("=>")?;
                c.expect("{")?;
                let arm = self.body(c, scope, local, item, budget, depth + 1)?;
                longest = longest.max(arm.max_calls);
                arms.insert(tag, arm);
                c.take(",");
            }
            if let Some(missing) = cases.keys().next() {
                return Err(error(at, "ST120", format!("missing task match arm {missing}")));
            }
            max_calls += longest;
            Tail::Match(arms)
        } else {
            return Err(error(at, "ST101", "expected a task return, if or match"));
        };
        c.expect("}")?;
        Ok(Body { steps, tail, max_calls })
    }
}

/// Check the entire file, including any mock, without invoking an adapter.
pub fn compile(source: &[u8]) -> Result<Task, Diagnostic> {
    let tokens = crate::source_tokens(source, true)?;
    let first = tokens.iter().position(|t| t.text == "agent").ok_or_else(|| {
        Diagnostic::new("ST101", 0, 0, "expected an agent declaration")
    })?;
    let start = tokens[first].start;
    let mut prefix = tokens[..first].to_vec();
    prefix.push(Token { kind: Kind::Eof, text: "", start, end: start });
    let p = compile_tokens(&prefix)?;
    compile_tail(source, &tokens, first, p)
}

pub(super) fn compile_tail(
    source: &[u8], tokens: &[Token<'_>], first: usize, p: Program,
) -> Result<Task, Diagnostic> {
    if p.handoff().is_some() {
        return Err(error(tokens[first], "ST340", "a handoff cannot be used as a task prefix"));
    }
    if p.guard().is_some() || p.sensitive_fields().next().is_some() || !p.tools.is_empty() || p.workflows().next().is_some() || p.entry_test_count() > 0 {
        return Err(error(tokens[first], "ST130", "only types, enums and functions may precede agents"));
    }
    let mut names: BTreeSet<_> = p.functions.keys().chain(p.types.keys())
        .chain(p.enums.keys()).chain(p.templates.keys()).chain(p.scope.keys()).cloned().collect();
    let mut c = Cursor(&tokens[first..]);
    let declared = agents(&mut c, &p, &mut names)?;
    let mut children = Children::new();
    let mut count = 0;
    while c.take("child") {
        if count >= 16 {
            return Err(error(c.cur(), "ST130", "at most 16 child declarations"));
        }
        let child = plan(&mut c, &p, &declared, &mut children, &mut names)?;
        children.insert(child.name.clone(), child);
        count += 1;
    }
    c.expect("task")?;
    let root = plan(&mut c, &p, &declared, &mut children, &mut names)?;
    if !children.is_empty() {
        return Err(error(c.cur(), "ST130", "every child must belong to the root task"));
    }
    let used: BTreeSet<_> = root.calls().into_iter().map(|call| &call.agent).collect();
    if used.len() != declared.len() {
        return Err(error(c.cur(), "ST130", "unused agent declaration"));
    }
    let mut task = Task { program: p, root, fixture: None };
    if c.take("mock") {
        task.fixture = Some(fixture(&mut c, &task, source)?);
    }
    if !c.end() {
        return Err(error(c.cur(), "ST101", "unexpected source after task"));
    }
    Ok(task)
}

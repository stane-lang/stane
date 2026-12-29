# Stane language specification

**Working draft · preview edition `next` · M42 · 29 December 2026**

[Overview](../README.md) · [Executable grammar](grammar/program.ebnf) · [Compatibility](COMPATIBILITY.md) · [Roadmap](ROADMAP.md)

Stane is a statically typed language for writing ordinary programs and tasks that use models or external tools. A program can calculate an answer entirely offline. When a task requests an external action, a host must decide whether it can carry it out under the declared limits.

The core distribution contains the language, CLI and conformance tests. Sections describing external writers and adapters specify host responsibilities and describe separate experiments. Those services are outside this repository.

## Which syntax can I run?

For a first program, use `stane "next"` and the [one-penny lesson](guides/controls.md). The tables and sections marked **proposed** describe future work. Milestone numbers track the implementation independently of the source edition.

| Profile | Where to start |
| --- | --- |
| Typed programs | [Decisions and native tests](#decision-engine) · [Calculations](#language-fundamentals) · [Units](#domain-types-and-units) · [Generic functions](#generic-functions-and-enums) · [Handoffs](#checked-handoffs) · [Local borrowing](#local-borrowing) · [Nested records and typed cases](#nested-records-and-typed-cases) · [Generic types and recovery](#generic-records-and-recovery) · [Pure built-ins](#pure-built-ins) |
| Guard applications | [Guards and sensitive fields](#guards-and-sensitive-fields) · [Scenarios, constraints and shared guards](#scenarios-constraints-and-shared-guards) · [Local modules](#executable-local-modules) |
| Workflows | Managed programs · [Linked applications](#linked-applications) · [Typed agent tasks](#executable-agent-tasks) · Referral workflows · Standalone policies |
| Design and history | [Proposed application language](grammar/language.ebnf) · Earlier contract syntax recognised under `stane "0.1"` |

## Contents

1. [Scope and guarantees](#1-scope-and-guarantees)
2. [A complete task](#2-a-complete-task)
3. [Source and grammar](#3-source-and-grammar)
4. [Names, packages and imports](#4-names-packages-and-imports)
5. [Types and values](#5-types-and-values)
6. [Bindings, expressions and functions](#6-bindings-expressions-and-functions)
7. [Branches, iteration and tests](#7-branches-iteration-and-tests)
8. [Tasks and conditions](#8-tasks-and-conditions)
9. [Models and agents](#9-models-and-agents)
10. [Tools and host bindings](#10-tools-and-host-bindings)
11. [Permissions and call graphs](#11-permissions-and-call-graphs)
12. [Budgets and execution](#12-budgets-and-execution)
13. [Approval, failure and recovery](#13-approval-failure-and-recovery)
14. [Wire format and standard library](#14-wire-format-and-standard-library)
15. [Diagnostics and conformance](#15-diagnostics-and-conformance)
16. [Compatibility and open decisions](#16-compatibility-and-open-decisions)

## 1. Scope and guarantees

The words **must**, **must not** and **may** describe observable requirements and options. Unless labelled as an implementation note, the rules below define the target behaviour for this preview. The [application grammar](grammar/language.ebnf), [standalone policy grammar](grammar/policy.ebnf), [workflow grammar](grammar/workflow.ebnf) and [typed program grammar](grammar/program.ebnf) define separate source forms. This document defines scanning and meaning. A disagreement is a specification bug.

| Layer | What it establishes | What remains external |
| --- | --- | --- |
| Syntax | The whole input is well formed within the lexical limits. | Types, authority and outcomes. |
| Static checking | Names, types, return paths, effect declarations and worst-case call counts agree. | Actual permissions, inputs and service availability. |
| Binding | The selected host reports controls for the requested plan and resolves trusted resources. | Live checks at each effect and the correctness of those controls. |
| Execution | Each attempted effect has a recorded decision and each accepted value passed the declared checks. | Factual correctness and the behaviour of systems beyond the controlled boundary. |

A **pure function** depends only on its arguments, local computation and pure functions. A **task** may additionally request effects. An **effect** is one model request or one managed tool operation. A **host** is the process or service responsible for executing a bound program. A **broker** is the host component that decides and dispatches those effects. Implementations may arrange their internals differently if the same observable rules hold.

The preview has finite call graphs and bounded iteration. Execution is sequential except for an [explicit pair of task readers](#parallel-task-readers). It has no implicit I/O, reflection, arbitrary native imports, background jobs, recursion, exceptions, shell strings, dynamic tool selection or automatic retry.

## 2. A complete task

**Proposed task syntax.** For the executable subset see [typed agent tasks](#executable-agent-tasks).

A model proposes a label and score. The program decides how to route the issue. This example returns a queue name without changing any issue tracker.

```text
stane "next"

type Decision { kind: Text, score: Int }

model TriageModel = local("triage:demo")
agent Reader {
    model TriageModel
    skill "demo/triage"
    allow { infer }
}

fn route(d: Decision) -> Text {
    assert d.score >= 0 && d.score <= 100
    if d.kind == "bug" && d.score >= 80 {
        return "bugs"
    }
    return "human review"
}

task Triage(issue: Text) -> Text {
    allow { Reader.ask }
    budget { calls 1 time 30s input 8192 output 512 }
    requires nonempty(issue) && bytes(issue) <= 4096
    ensures result == "bugs" || result == "human review"
    let suggestion = ask Reader<Decision>(issue)
    return route(suggestion)
}
```

For a reply of `{"kind":"bug","score":93}`, the result is `"bugs"`. A score of 48 sends the issue to human review. A missing field is a decoding failure. A score of 140 decodes as an integer and fails the assertion. A valid score can still reflect a poor prediction. The complete source includes a threshold test.

## 3. Source and grammar

A source file is a UTF-8 byte sequence with extension `.stane`. Reject a leading byte order mark, invalid UTF-8, NUL anywhere or a bare carriage return. Accept LF and CRLF. Track zero-based, half-open byte spans in original bytes. Display one-based line and scalar column numbers, counting a tab as one scalar.

Scan left to right with longest match. Ignore ASCII space, tab and line endings between tokens. Outside a string, `//` consumes the rest of the line. Reject block comments and unrecognised punctuation. Statements have no terminator. Newlines are ordinary whitespace between tokens. Braces delimit every block.

| Terminal | Meaning |
| --- | --- |
| `ID` | ASCII letter or underscore followed by ASCII letters, digits or underscores. At most 64 bytes. Names are case-sensitive. |
| `STR` | Double-quoted single-line Unicode text. The only escapes are `\"`, `\\`, `\n`, `\r` and `\t`. Raw U+0000 through U+001F and U+007F are forbidden. |
| `UINT` | ASCII decimal integer in 0 through 9223372036854775807. No leading zero except `0` itself. A minus is a separate operator. |
| `DUR` | Decimal `UINT` immediately followed by lowercase `s`. Only used in budgets. |
| `EOF` | The one end marker after the last token. |

Reject letters, digits and underscores touching the end of a numeric or duration token. Recognise duration before integer. Match `->`, `=>`, `==`, `!=`, `<=`, `>=`, `&&` and `||` before shorter operators. Adjacent `>` tokens close nested lists. A following `=` may require a separating space. All alphabetic literals in the grammar are reserved, including `result` and the type names.

The application grammar is [language.ebnf](grammar/language.ebnf). Double quotes denote literal tokens. Juxtaposition means sequence, parentheses group, a vertical bar separates choices, brackets mean optional and braces mean zero or more repetitions. A semicolon terminates a grammar production only. The initial string must decode to `next`.

```ebnf
program    = "stane" STR { useDecl } decl { decl } EOF ;
stmt       = bind | change | branch | loop | check | ret ;
init       = ask | invoke | delegate | expr ;
ask        = "ask" ID "<" ty ">" "(" expr ")" ;
invoke     = "perform" ID "(" expr ")" ;
delegate   = "run" ID args ;
```

A conforming implementation accepts files up to 65,536 bytes, 256 declarations per file, 32 nested blocks, 32 nested expression constructs and 16 nested list types. Count groups, calls, lists, record construction and unary operators along an expression path. Flat operator chains do not add nesting. Enforce limits during parsing and reject the first excess.

### Executable policy files

A file starting with `stane "next" policy` is a standalone control document. Parse the entire file with [policy.ebnf](grammar/policy.ebnf). Reject trailing declarations, imports or executable statements. The [reference policy](../tests/fixtures/policies/referrals.stane) is the input to both the CLI and the broker experiment. The following rules apply specifically to this profile.

| Construct | Rule |
| --- | --- |
| Source | At most 65,536 bytes. Same UTF-8, comment, whitespace and identifier limits as the shared lexer. Policy clause words are contextual. The name is an identifier outside the lexer's reserved set. |
| Header | A positive decimal 32-bit unsigned revision with no leading zeros, followed by the resource, read, write, approval and recovery clauses in grammar order. |
| Reference | Match the whole input. A pattern is at most 48 ASCII bytes, starts with an uppercase letter, contains only uppercase letters or hyphens before 1–16 trailing `#` marks, and admits one ASCII digit per mark. Reject `COM#` and `LPT#` to avoid reserved device names. |
| Access | Reads may be shared, exclusive or denied. Writes may be exclusive or denied. `approval once` and `on unknown hold` are mandatory. These safety constraints are validated at compile time and implemented by the host. |
| Selection | Exactly one `requires` clause for each of `principal`, `operation`, `destination` and `category`. Each comparison is exact and case-sensitive. A quoted value contains 1–64 ASCII letters, digits or hyphens. Alternatives may only repeat the same field and must have distinct values. |
| Evidence | Exactly one `requires review == category` condition. A following `&& review == "value"` may narrow it. The review comes from a trusted source for the reference. |
| Combination | Requirements may appear in any order. All must hold. Unknown fields, omitted rules, repeated clauses and unrecognised syntax are compilation errors. |

The test adapter accepts at most 128 bytes containing operation, destination, reference and category separated by one ASCII space each. The host supplies the principal separately. Policy matching alone never grants access. A write also requires exact approval for the principal, request, revision and source bytes, successful reservation and live resource checks. A change while reserving can consume the grant without dispatch. An unsupported or unavailable policy must fail closed.

`stane syntax FILE` checks the source and reports its name and revision. `stane preview FILE PRINCIPAL OPERATION DESTINATION REFERENCE CATEGORY REVIEW` tests hypothetical values using the write rules. It performs no authorisation, lock acquisition or dispatch. The read mode controls the host's access guard for an independently authorised read. It has no CLI data access operation.

### Executable workflow files

A file beginning with `stane "next" workflow` is one complete program in [workflow.ebnf](grammar/workflow.ebnf). The [runnable example](../tests/fixtures/workflows/submit.stane) and host protocol use a narrow referral profile. These rules govern that profile. The general application rules in the following sections remain proposals.

| Construct | Required behaviour |
| --- | --- |
| Source and names | Use the [shared lexer](../src/lexer.rs) and the 65,536-byte file limit. Require distinct identifiers for the workflow, input, policy, agents, tool and results. Reserve the lexer keywords, workflow grammar words and its four type names. Reject trailing source. |
| Binding | One `Referral` input, one `Receipt` result, one policy by name, 2–8 used agents with distinct local aliases, and one managed tool. Each literal alias component is 1–48 ASCII lowercase letters, digits or hyphens. A tool binding contains two such components separated by one slash. Resolve all used bindings before any ask. The demo supplies `intake`, `checker` and `referrals/create-test`. |
| Control flow | Begin with `ask Agent<Proposal>(input)`. Follow with at least one `ask Other<Review>(previous)`. Adjacent agents must differ. Each review requires an immediate `assert accepted(result)`. Pass exactly the last accepted review to one `perform` and return its result. Reject skipped, unused, stale, unknown or incorrectly typed references at compile time. |
| Limits | Calls range from 1 to 16 and must cover every ask plus the tool. Input and output each range from 1 to 65,536 bytes. Debit exact UTF-8 message bytes before each ask and returned text bytes on receipt. Reserve one call, the final request bytes and seven bytes for `CREATED` before tool submission. Include the repeated brief and previous reply each time. No automatic retries. Transport envelopes, instructions and inference cost are outside this profile. |
| Values | Validate the reference under the active policy. Require a nonblank brief of at most 512 UTF-8 bytes without control characters. A reply has exactly four fields separated by single ASCII spaces. The first is `PROPOSE` for a proposal or `ACCEPT` or `REJECT` for a review. The remaining fields are the original reference, category and reason. The latter two are each 1–48 lowercase ASCII letters or hyphens. A reply is at most 160 bytes. Reject a changed reference or category. A negative review ends execution immediately. |
| Authority | Compare the source with the deployed workflow and pin the policy before the first ask. Recheck the deployment before every ask. Only the host can construct `CREATE test REFERENCE CATEGORY`. Require the ordinary policy, evidence and access checks plus a grant binding both sources to that exact write. Reject a workflow grant on direct submission. Agent agreement never supplies independent evidence. |
| Result | Only a confirmed write yields success. Report a refusal or an unknown outcome separately. Preserve one-use state across runs. A replay can incur model calls before the broker refuses the write. A validated transcript is diagnostic output and has no authority. |

The CLI command `syntax` compiles without asking agents. `init-demo` provisions a new synthetic fixture with fixed operator decisions. `run` executes against an existing fixture. It cannot issue grants. A source edit requires a separately authorised deployment. See the [compiler tests](../tests/workflow_syntax.rs) and [execution tests](../tests/workflow_execution.rs).

### Executable typed programs

A source whose first declaration is `unit`, `type`, `enum`, `fn`, `constraint`, `test`, `module` or `import` selects [program.ebnf](grammar/program.ebnf). This profile runs today, including the [Decision Engine](#decision-engine). The [build queue](../tests/fixtures/programs/build/module.stane) and [invoice desk](../tests/fixtures/programs/invoices/module.stane) exercise it. The general task and package grammar in the surrounding chapters is a separate proposal.

**Declarations.** Require the header `stane "next"`, at most 128 declarations and at least one function, workflow, guard or test. Count each test and scenario, each constraint, each library guard and its generated predicate per requirement. An application guard counts as its entry function and three generated types. Resolve references in declaration order. Named declarations share a single namespace. Test descriptions have their own namespace. The [shared lexer](../src/lexer.rs) supplies the source, string, identifier and comment rules. Reserve its keywords plus `type`, `workflow`, `tool`, `new`, `managed`, `policy`, `assert`, `perform`, `Int`, `Bool`, `Receipt`, `fn`, `enum`, `if`, `else`, `match`, `List`, `var`, `set`, `for`, `in`, `and`, `or` and `not`. M9 reserves `Option`, `Result`, `Some`, `None`, `Ok` and `Err` as ordinary identifiers. The last four may still appear as qualified variant labels. The words `limit`, `test`, `key`, `category`, `approve` and `review` are contextual.

| Form | Meaning |
| --- | --- |
| `type T { field: Text, ... }` | A nominal record of 1–32 distinct fields. Fields may contain any supported value type, including earlier records and lists. Distinct record names define distinct types. |
| `new T { field: value, ... }` | Provide every field exactly once and no extras, in any order. No implicit conversion. |
| `agent A(x: T) -> U { return new U { ... } }` | A deterministic calculation over the declared input. The parameter is the only local variable. Field expressions may call earlier pure functions. No model access. |
| `tool F(x: T) -> Receipt = managed("dest/op") key k category c` | Declare a logical destination and operation. Each component is 1–48 ASCII letters, digits or hyphens. Select distinct `Text` fields on `T` as key and category. An optional block contains one or more `requires` conditions over `x`. All must hold. |
| `workflow W(x: T) -> Receipt` | Name a policy and exact `allow` set, set budgets and execute in source order. The input must contain a `Text` field with the selected key's name. The final argument must preserve its value. |

**Expressions.** `Text` contains up to 1,024 decoded UTF-8 bytes. `Int` literals are signed 64-bit decimal numbers. `Bool` has values `true` and `false`. Read fields as `name.field` or `request.batch.items`. Each selection also consumes one term. Parentheses group terms. See [operator precedence](#language-fundamentals) for the complete order. Equality and inequality require like types. Ordering requires two integers. Logical operators require booleans and short-circuit. Guards and assertions require `Bool`. Limit an expression to 48 operand, prefix and grouping nodes in total and parser depth 16, starting at zero. Each prefix, parenthesised subexpression, call argument, list item, constructor field and binary right operand adds one level. Each constructor field starts a fresh term count while retaining its nesting depth.

**Managed workflows.** The parameter is an immutable record. Each `let` binds a unique local name to a pure expression or an `ask A<U>(variable)` result. Check both the agent argument and declared result by nominal type. The managed body is sequential. A pure call can select an outcome with branches and the workflow can assert that the outcome permits the next step. An `assert` must hold to continue. End with exactly one `let receipt = perform F(variable)` followed by `return receipt` using that binding's actual name. Reject undeclared or unused rights, duplicate rights and calls of the wrong kind. No agent is mandatory. A workflow can use a prior value for more than one step. Authors specify which reviews are required with explicit assertions. Permissions and budgets do not establish the correctness of the review.

**Managed bounds.** At most 64 steps including `perform`. Require 1–16 calls covering all asks and the tool. Count calls statically. Bound the input and output budgets separately to 1–65,536 bytes. Charge the canonical record for every question and answer, the full outbox payload as tool input and seven bytes for `CREATED` as the receipt. Source files, local calculations, the original input and operator files are outside these message budgets. Each file is limited to 65,536 bytes.

**Host data.** The `input` and `approvals` productions in [program.ebnf](grammar/program.ebnf) are separate file entry points. Only literal fields are legal. Each approval names the exact workflow and tool, supplies an expected outgoing record and provides a separate review value. Allow 1–128 unique policy-matching keys in a new workspace. The local host uses principal `client`. Runtime policy checks apply even to explicitly approved requests. The review value and category use the policy's 1–64 byte atom alphabet.

**Dispatch.** Pin the approved program and recheck it with the active policy before each ask. Match the operation, destination, reference and category at the broker. The complete outbox payload has a first line containing the workflow name, tool name and route separated by single spaces and a second line containing the canonical record. Terminate both lines with LF. Sort fields by name, use decimal integers, lowercase booleans and quoted text with the five standard escapes. See the [exact byte tests](../tests/typed_examples.rs). Require a distinct `tool-v1` grant covering this payload, program, policy, revision, principal and routing request. Grants apply to the outgoing effect. Input-only fields and intermediate answers are outside their scope.

The broker uses the same exclusive lock, create-only reservation, journal and hold rules as the earlier profiles. The built-in host creates a local outbox file. Its receipt confirms that creation only. No operation interprets the route as an executable, filesystem path or network destination.

### Guards and sensitive fields

The executable syntax is in [program.ebnf](grammar/program.ebnf). The [compiler](../src/program/guards.rs) lowers one application `guard` to a pure, unary decision entry with the guard's name. The declaration defines `Proposal`, `Operation` and `Decision`. Authors declare scalar records `Args` and `Facts` and an enum `Reason` with unit cases. A guard file can import pure modules. It cannot contain agent, tool or workflow declarations. A separate [application entry](#linked-applications) links that guard to a task and a single operation. Only native tests and scenarios may follow the guard. The protected writer requires passing application tests and no failed tests. With imports, the application must include at least one scenario.

1. Bind the request to `Args` and a named register to `Facts`. The writer provides `approved` separately. Unique, unshadowed field names are shorthand. Qualify a shared name using its record binding.
2. Evaluate `require condition else Hold(ReasonName)` or `Reject(ReasonName)` in order. `hold if condition { reason ReasonName }` holds when the condition is true. The first failed requirement or triggered hold ends the pure decision. Include at least one rule or sensitive check.
3. In the short form, `permit OperationName on Destination once expires 60s` selects one operation. In the explicit form, bind `let approval = validate(request)`, optionally `borrow approval as view`, then `release view` for each read. Only the owner can be acquired. `acquire approval as writer` must be followed by `perform OperationName on Destination using writer once expires 60s`. No live readers, reused binding names, copied authority or repeated uses are allowed. Read views expose immutable facts. Neither validation nor acquisition creates a serialisable grant.
4. Both forms end with `audit DecisionRecord`. Expiry is 1–300 whole seconds. Both the grant and evidence windows must fit that duration. `Apply(Operation)` is a decision the writer may further restrict. Only an independently approved exact action can create a queue entry.

**Field metadata.** Prefix a field declaration with `sensitive`. Pure programs without a [checked handoff](#checked-handoffs) keep the original type and values. `Program::sensitive_fields()` returns declared record and field names in sorted order. `stane inspect --sensitive FILE` emits a JSON array of `record`, `field`, `sensitive` and `handling`. Handling is `label` for ordinary records, `single-check` in a guard and `handoff` in a route-checked file. Ordinary labels do not track derived copies or automatically redact output. Explicitly label each destination field. Managed workflows, tasks, the general server and the legacy policy writer cannot silently accept marked records.

**Guarded input.** A marked guard permits one sensitive `Int` on `Args` or `Facts`. It must have a unique name, all public sibling fields must be Boolean, and no preceding functions or tests are allowed. The compiler removes the marked slot from public record construction, host schemas and expression lookup. A record with only that slot has a projected literal `new Facts {}` or `new Args {}`. The check after ordinary conditions must name the marked field exactly once. It includes a fixed predicate, `once for` followed by a nonblank single-line purpose up to 160 UTF-8 bytes and a typed failure branch. Supported predicates are `within L to H`, `is at least L` and `is at most H`. Bounds are inclusive signed integers. Both outcomes must leave at least two possible integers in the full type domain. This excludes direct equality but cannot guarantee privacy over a narrower real-world domain.

A pure test supplies `Proposal.passed` to simulate the predicate. The writer accepts neither the reading nor `passed` on the caller channel. It consumes the one comparison before interpreting the resulting decision. See one-time evaluation for the distinction between reading a value and interpreting its result. Diagnostics use `ST170` for guard contracts, `ST180–ST182` for authority sequencing, and `ST190–ST191` for marked fields and range constraints. Existing syntax and type errors still apply.

### Scenarios, constraints and shared guards

The [invoice](../examples/controls/invoice.stane) and [expenses](../examples/controls/expenses.stane) applications import the same [finance module](../examples/controls/finance.stane). The [lesson](guides/controls.md) walks through a changed request and a changed library separately.

**Scenarios.** A `scenario` follows the application guard. Its title must be unique, nonblank and free of control characters, with at most 160 UTF-8 bytes. Write the following fields in order.

| Field | Value |
| --- | --- |
| `request` | A literal `new Args { … }` with the public proposal fields. |
| `facts` | A literal `new Facts { … }` simulating the register. |
| `approved` | A Boolean simulating the approval result. |
| `passed` | A Boolean simulating the one-time predicate. Required only for a sensitive guard and forbidden otherwise. Omit the sensitive reading. |
| `expect` | Exactly `Apply(OperationName)`, `Hold(ReasonName)` or `Reject(ReasonName)` with the declared case. |

The compiler builds an assertion against the same pure decision entry used by the writer. A mismatch reports `ST201` at `expect`. `stane scenario FILE_OR_DIRECTORY` selects scenarios. `stane test` also runs ordinary tests. An ordinary test whose name starts with `scenario:` cannot satisfy an application scenario requirement. Fixture values stand in for evidence and approval. Running the test neither reads a live register nor consumes authority.

**Integer constraints.** A `constraint` needs one or more distinct clauses in any order. `minimum` and `maximum` are inclusive signed 64-bit bounds. An omitted endpoint takes the corresponding type limit. An empty, reversed or repeated clause fails validation (`ST210`). `must equal field` adds an exact equality check against an integer in the guard's facts. At use, missing evidence, an unknown constraint or a non-integer operand fails with `ST211`. A request field with the same name cannot supply the evidence.

`value satisfies Name` returns `Bool`. It binds at comparison precedence and cannot chain. Range-only constraints also work in pure functions. For example, [equipment reservations](../examples/controls/equipment.stane) separate duration from availability. A [software rollout](../examples/controls/rollout.stane) additionally requires the reviewed percentage. A normal constraint does not provide the data handling of a one-time sensitive check.

**Library guards.** A module can publish `pub guard Name`. Supply a `request` field block, a `facts` block or both in that order. Each supplied block declares 1–32 scalar fields. Names are distinct across both blocks and exclude `approved`. Write 1–16 ordered `require` checks, each ending in `else Hold(ReasonName)` or `else Reject(ReasonName)`. The compiler resolves the predicates in the defining module. The library cannot bind a register, read the approval flag, choose an operation or grant a write.

Import the public name explicitly and place `use Name` once in the application guard. The compiler checks each field's source and type and each reason against the application's `Reason` cases. Extra application fields remain available to its own rules. Checks run in source order at the point of use. The first failure ends the decision. A malformed library contract reports `ST220`. A missing or duplicate guard, incompatible application or excessive expansion reports `ST221`. The guard body is limited to 128 statements after expansion. A shared guard generates functions, so the restriction on preceding functions for sensitive guards also applies here.

### Generated guard tests

M37 compares a reviewed rule with a candidate offline. Run `stane generate REFERENCE.stane CANDIDATE.stane SEED OUTPUT.stane` with an unsigned 64-bit seed. The [one-penny example](guides/generated-tests.md) uses the reference guard as the expected behaviour. The candidate may be correct if the change was intentional. Review the difference before adopting the expectation.

Use compatible stand-alone guards with the same entry name, register, destination, operation, permit lifetime and signatures. Only public `Bool`, `Int`, unit and bounded integer fields are supported. Count at most eight fields including approval. If any field is numeric, at most four can be Boolean. A sensitive guard is ineligible. No fixture supplies live facts or approvals.

1. For Boolean-only inputs, enumerate all combinations once, up to 256. For numeric inputs, collect at most 32 distinct boundary values from the declarations, their representable neighbours and −1, 0 and 1. Use the seed to order the probes. Clamp them to the applicable domain. Exercise each boundary under all Boolean combinations, then sample up to 64 mixed cases. This gives at most 576 comparisons before reduction.
2. On the first disagreement, move individual fields towards zero within their domain. Keep a change only if it preserves both exact outcomes, including reasons. Reduction is bounded and may leave a smaller witness undiscovered.
3. Verify that the reduced scenario actually fails against the candidate. Write its declarations and the synthetic case, including the seed and reference expectation, to a new file. Replay with `stane scenario OUTPUT.stane`. Protect the file like the source.

Exit 0 means no sampled difference, 1 reports a reproducible disagreement and 2 reports an error. Keep both original sources and the compiler version to repeat the same search. Passing a finite set of probes does not establish equivalence. No action is dispatched.

### Decision Engine

These rules describe the executable typed profile. The broader application design in sections 4–16 includes features that the current compiler does not accept. Use [program.ebnf](grammar/program.ebnf) and the six runnable examples for this implementation.

| Form | Compile-time rule |
| --- | --- |
| `enum Decision { Accept, Hold, Reject }` | Declare 1–64 distinct variants. Each may carry one typed value, as in `Hold(Reason)`. A trailing comma is optional. Use qualified values such as `Decision.Hold`. Variants from different enums have different types even when they share a name. |
| `fn decide(p: Proposal) -> Decision` | Declare 0–16 uniquely named, typed parameters and a result type. A parameter or result may use any supported value type. Calls must match arity, order and types exactly. |
| `workflow Validate(p: Proposal) -> Decision` | Accept one record and return an enum. This pure entry can call earlier pure entries. A managed workflow returning `Receipt` is outside this call table. |
| `let d: Decision = decide(p)` | The annotation is optional in a pure block. Infer the type from the expression or require an exact match. A `let` binding is immutable and scoped to its block. Reject shadowing of an in-scope local or parameter. |
| `if condition { ... } else if other { ... } else { ... }` | Require `Bool` for each condition. Evaluate in order and enter only the first selected branch. The final `else` is optional. |
| `match d { Decision.Accept => { ... } ... }` | Evaluate an enum, `Option` or `Result` once. Require every case exactly once, with one binding per payload and no wildcard. Commas between arms are optional. |
| `return expression` | Every path through a function or pure workflow must return its declared type. Reject statements following an unconditional return or a branch that always returns. |
| `test "description" { ... }` | Require a unique, nonblank, single-line name of at most 160 UTF-8 bytes without control characters. Allow pure statements except `return`. |

**Execution.** Bind call arguments in order. Local calls resolve only to earlier functions or pure workflows, so forward references and recursion fail compilation. Pure code has no `ask`, `perform`, file access or host credentials. Comparisons, calls and constructors are available in managed expressions, agent results and tool guards. A returned value cannot authorise an action. See decision 002.

**Limits.** Each block has at most 128 statements. Nested blocks are limited to depth 16 with the outer block at depth zero. Count an `else if` as another level. The evaluator starts each entry run or test with 16,384 units. Visiting a block, executing a statement and evaluating an expression each cost one unit. Reject a visit at evaluation depth 64 or with no units left (`ST200`). A managed run shares one evaluator across its local calculations. The managed message budgets apply separately.

**Tests.** Compile the complete module before executing cases. Each case starts with fresh local state. A false assertion aborts that case. A case that executes no assertions also fails (`ST201`). Report the failing position and continue with the next case. A normal evaluation does not run tests. See [test-driven changes](guides/test-decisions.md).

**Migration.** The keywords added by the Decision Engine, M6 and M9 can conflict with earlier identifiers. M9 also reserves the [built-in function names](#pure-built-ins) for top-level declarations. M6 newly reserves `List`, `var`, `set`, `for`, `in`, `and`, `or` and `not` in typed programs. Rename any conflicts, check the module and rerun its tests. Reauthorise managed deployments when source changes. Existing `Receipt` workflows keep their policy and tool requirements.

**Commands.** `stane check FILE ...` checks source without executing it. `stane eval MODULE ENTRY [INPUT_FILE]` calls a pure entry with zero arguments or one matching literal. Record data uses `new T { ... }` with literal fields, including nested literals and case constructors. Reject extra fields, executable expressions, function calls, trailing tokens and managed entries. Functions with more parameters can be called from Stane code. `stane test [FILE_OR_DIR ...]` discovers immediate `.stane` files in supplied directories. Its default is `decisions` when present, otherwise the current directory. Exit 0 means all cases passed, 1 means a test failed and 2 indicates a discovery or compilation error or an empty suite.

**Host integration.** `Program::evaluate` accepts a data literal and `Program::run_tests` runs native cases. For concrete pure functions and decision workflows with one argument, [`Program::signature` and `Program::evaluate_data`](../src/program/typed.rs) expose the checked input and output schemas and accept a typed value without parsing source. The compiled signature fixes the nominal type. Hosts supply exact record fields, homogeneous lists and unqualified enum labels. Use `Data::Variant` only for non-generic enums whose cases all have no payload. Generic enums always use `Data::Tagged`, even for a case without a payload. Mixed enums, `Option` and `Result` also use `Data::Tagged`. Reject duplicate fields before forming a map. Each input and output conversion has a separate budget of 65,536 units, one per value plus the UTF-8 bytes of text, domain names, variant labels and field names. Evaluation limits still apply.

The M7 server and original invoice adapter use that interface. HTTP routes, lookup keys, credentials and wire encodings belong to the host. They introduce no language syntax, I/O primitive or authority to perform a managed action.

The M8 writer uses the same typed evaluator with a specific `Validate(Proposal) -> Decision` interface. It checks identity, time, grant scope and prior consumption independently. Only the host can commit a queue entry. The enum value `Decision.Accept` alone carries no authority.

### Language fundamentals

These rules apply to the M6 language features. [The original fees program](../tests/fixtures/apps/fees/main.stane) is executable. [The batch review](../tests/fixtures/programs/review-batch/check.stane) uses the same evaluator to check an agent's proposed totals. [Conformance tests](../tests/fundamentals.rs) cover both.

**Precedence, tightest first.** Calls and field access bind first. Each row below binds more tightly than the next.

| Operators | Rule |
| --- | --- |
| `!`, unary `-` | Boolean negation or checked integer negation. |
| `*`, `/`, `%` | Integer product, quotient truncated towards zero, remainder with the dividend's sign. |
| `+`, binary `-` | Checked integer addition and subtraction. |
| `==`, `!=`, `<`, `<=`, `>`, `>=` | At most one comparison. Like types for equality, integers for ordering. |
| `not` | Boolean negation of a comparison. `not a == b` means `not (a == b)`. |
| `and`, `&&` | Short-circuit conjunction. |
| `or`, `||` | Short-circuit disjunction. |

Word comparisons have the same precedence and types as their symbolic forms. `is` and `is not` test equality and inequality. `is above` and `is below` are strict integer comparisons. `is at least` and `is at most` include the endpoint. They are contextual phrases. Mixing spellings cannot chain comparisons. `not` encloses a comparison and binds more tightly than `and` or `or`.

Binary arithmetic associates to the left. Evaluate operands and record initialisers in source order. Sort the resulting record's fields only when producing its canonical representation. The full signed 64-bit literal range includes `-9223372036854775808`. Overflow, a zero divisor or the minimum integer divided by or taken modulo `-1` stops the run at that operator (`ST202`). No wrapping or implicit conversion. Outside strings, `//` always starts a line comment. Use a single `/` to divide.

**Collections.** Write types as `List<Int>` and values as `[1, 2]`. Lists are immutable, ordered and homogeneous. A record may contain lists, including lists of other records. Nested lists such as `List<List<Int>>` are valid. Their rows may have different lengths. A list may contain `Option` or `Result` values. A known element type provides context for the items. Otherwise the first item establishes the type. An empty list needs a known type. A trailing comma in a list literal is invalid.

Source lists share the expression's 48-term budget. External inputs may use a larger literal list within the file limit. Validate all elements before running the entry. Equality traverses like-typed values in order and charges one evaluation unit per visited pair, including nested record fields and case payloads. Stop on the first difference.

**Local variables.** `var total = 0` introduces a variable local to a pure block. An optional annotation works as for `let`. `set total = total + fee` updates a visible variable of the same type. Only `var` creates a writable binding. Block-local names go out of scope on exit. Changes to enclosing variables survive. Reassigning one binding cannot mutate another value.

**Iteration.** `for fee in fees limit 100 { ... }` evaluates the list once and checks its length before the first iteration. Require a literal limit from 1 to 65,536. If the list is too long, raise `ST203` at `for` without entering the body. Otherwise visit the original items in order with a fresh immutable loop binding. A return exits the routine. Even a loop whose body always returns requires a fallback path because a list can be empty. All iterations share the existing work and depth limits. Allow loops and variable updates in functions, pure decision workflows and tests only. A managed workflow may call a pure function. Direct repetition of effects remains unavailable.

**Diagnostics.** These are the current executable codes. Section 15 describes a separate proposed scheme for the broader application language. A failing `eval` exits with code 2. A native assertion or calculation error fails its test and leaves later tests available.

### Local borrowing

Inside a pure function, decision workflow or native test, `borrow total as view` opens a read-only view of an initialised binding. The compiler tracks each view by name, owner and lexical block. Multiple readers may share one owner. Only a `var` may be reassigned, and only when it has no live readers. A view cannot itself be borrowed or assigned.

`release view` closes one loan and removes its binding. Release every loan introduced by a block before leaving it. A `return` exits all enclosing blocks and needs every active loan released. Even the last use of a view leaves the explicit loan open until release. This is a stricter rule than ordinary Rust reference lifetimes. The [worked example](guides/borrowing.md) shows two simultaneous readers.

- Each continuing path through `if` or exhaustive `match` must have the same active loans. A missing `else` preserves the original set. Returning paths are checked separately.
- A loop can run zero times. A path that reaches the end of an iteration must preserve its incoming loans. It can borrow and release local views on every iteration. An early function return must release all loans.
- The [checker](../src/program/loans.rs) reports `ST183` for a missing release, `ST184` for a conflicting write or reborrow, `ST185` for incompatible continuing paths and `ST186` for invalid release. Using an unbound name after release gives `ST110`.

Ordinary locals leave scope automatically, including on evaluation failure. Computing or copying a value through a view yields ordinary data. It does not create another live loan. Releasing a view removes its access and cannot erase data previously copied. These local rules grant no external authority. [Guard loans](#guards-and-sensitive-fields) still require release before an exclusive operation.

### Nested records and typed cases

This section defines the executable M9 forms in [program.ebnf](grammar/program.ebnf). The [beginner guide](guides/types.md) supplies complete programs.

| Type | Construct a value | Extract it with `match` |
| --- | --- | --- |
| `enum State { Ready, Hold(Reason) }` | `State.Ready` or `State.Hold(Reason.Missing)` | `State.Ready` and `State.Hold(reason)` |
| `Option<T>` | `None` or `Some(value)` | `None` and `Some(item)` |
| `Result<T, E>` | `Ok(value)` or `Err(error)` | `Ok(item)` and `Err(problem)` |

Declare field and payload types before using them. Reject self-reference, forward reference and recursion through containers. A variant with a payload takes exactly one value of the declared type. Group multiple fields in a named record. A unit variant takes no parentheses. Records require all fields, including optional fields. An explicitly absent value uses `None`. Neither an omitted field nor `null` is an option.

`Some(x)` can infer its type from `x`. `None`, `Ok(x)` and `Err(e)` need a known complete type. A declaration, assignment, return type, record field, function parameter, payload or list element can provide that context. For equality, a known list, option or result on the left supplies context on the right. Inference does not run backwards. Separate `>` from a following `=` with a space in annotations.

A pattern's payload binding is immutable and visible only in its arm. It cannot shadow an existing local. Updates to outer `var` bindings survive. An exhaustive match with a return in every arm satisfies the function return check. No implicit unwrap, conversion or wildcard case is provided. A function may also pass a value through unchanged. The language does not enforce use of every return value.

An `Err` describes a completed evaluation with a domain error. It does not catch an invalid input, failed assertion, arithmetic fault or resource limit. Likewise, an `Ok` or `Accept` has no authority to write. Managed entries still return `Receipt`. Pure decision workflows still return named enums. Use a pure `fn` to return an option or result directly.

**Bounds.** Each checked type may expand to depth 12, counting the outer type as one, and at most 512 nodes. Count every type occurrence and each named enum label. Repeated fields count separately. CLI and managed rendering stop beyond 65,536 bytes. Typed host conversion has separate input and output budgets. See the [shape checker](../src/program/shapes.rs) and [limit tests](../tests/rich_types.rs).

### Domain types and units

In a typed program, `unit Pence` declares a distinct signed 64-bit integer type. `type Percentage = Int within 0..100` also checks an inclusive range. Either declaration can be exported by a module. Even two types with identical bounds are distinct.

```stane
stane "next"
unit Pounds
unit Pence
type Percentage = Int within 0..100

fn to_pence(amount: Pounds) -> Pence {
    return Pence(amount.value * 100)
}

test "two pounds is two hundred pence" {
    assert to_pence(Pounds(2)) == Pence(200)
}
```

- Supply exactly one `Int` to a constructor. Use `.value` to extract it deliberately. Equal domains support equality and ordering. Arithmetic requires an explicit conversion to `Int` and follows the usual overflow rules. The programmer chooses the conversion factor.
- An inverted range fails with `ST230`. A literal outside the bounds fails with `ST231`. A computed argument is checked when the constructor executes. A mixed comparison or an argument with the wrong type fails with `ST120`.
- Give data files an explicit label such as `Pence(200)`. For the Rust API, use the fully qualified name from `Schema::Domain` in `Data::Domain { name, value }`. The decoder checks identity and bounds. An unlabelled integer is insufficient. Hosts with exhaustive matches must handle the new variants.
- Ordinary guard request and fact fields can use domains. Library checks require the same declared type. The one-time sensitive screening still requires an `Int` and Boolean siblings.
- The [units guide](guides/units.md) explains how to validate a conversion. A type cannot vouch for the accuracy of a label supplied by an external caller.

### Generic records and recovery

[The grid example](../examples/collections/grid.stane) and [conformance tests](../tests/collections.rs) exercise the following rules.

- Declare one to four distinct type parameters on a record. The parameter names are local to its field types and cannot shadow earlier declarations or built-ins. The compiler stores the field type trees and substitutes concrete arguments on use. Type identity includes the defining module, name and ordered arguments. Recursive templates and implicit conversions are rejected.
- A program constructs `new Batch<Int> { rows: [[1], []] }`. A data file uses `new Batch { rows: [[1], []] }`. Data always receives the concrete arguments from the expected type, even when a field is empty. The host exports the concrete schema. All nested types obey the expansion limits above, counting type arguments as well as substituted fields.
- `recover(attempt, fallback)` evaluates `attempt` once. It must have known type `Option<T>` or `Result<T, E>`. The fallback must type-check as `T` even if it will never run. `Some` and `Ok` yield their payloads directly. Only `None` and `Err` evaluate the fallback. Use exhaustive `match` when the error value matters. A decoder, assertion, arithmetic, call, budget or host fault propagates unchanged.
- `recover` is now reserved for a lazy expression. Rename any earlier declaration with that name. Older single-file syntax and wire encoding remain available.

### Generic functions and enums

Declare one to four distinct type parameters after the name of a pure function or enum. Supply the exact arguments, in order, at a call or constructor. A decision workflow may return a concrete enum such as `Pick<Int>`. Use the unparameterised enum name in a pattern. The scrutinee fixes the payload type. See [selecting one inspection](../examples/generics/selection.stane) and the [generic functions guide](guides/generics.md).

```stane
stane "next"
enum Pick<T> { Empty, Found(T) }

fn first<T>(items: List<T>) -> Pick<T> {
    match at(items, 0) {
        None => { return Pick<T>.Empty }
        Some(item) => { return Pick<T>.Found(item) }
    }
}

test "an empty list has no first item" {
    assert first<Int>([]) == Pick<Int>.Empty
}
```

- Check each body at declaration time, including unused functions. Parameters are opaque. A body can pass through a `T` or use it in a collection. It cannot assume `T` has a particular field or supports arithmetic. The compiler checks every arm and requires exhaustive matching.
- A function may refer only to earlier declarations. Generic calls use the same evaluation, iteration and call limits as other calls. The compiler tracks up to 128 distinct parameter-dependent type shapes per function, including those required by nested calls. Each instantiation must satisfy the existing depth and size limits after substitution.
- Expose a concrete wrapper to a host or task. A generic function on its own has no concrete input schema. Data literals use the expected concrete type to interpret payloads. Type identity includes the declared enum and the ordered type arguments.

### Checked handoffs

A standalone typed program can end with one `handoff Function from Source to Destination`. The identifiers are case-sensitive. Choose a concrete pure function with one ordinary named record input and a named record result. All tests precede the handoff. No imports, agents, tools, workflows, guards or task prefixes are allowed. Helpers can use domains, bounded loops and generic types. The [guide](guides/flow.md) and [quote example](../examples/flow/quotes.stane) show the full path.

```stane
stane "next"
type Reading { sensitive value: Int }
type Summary { sensitive flagged: Bool }

fn summarise(reading: Reading) -> Summary {
    return new Summary { flagged: reading.value > 100 }
}

handoff summarise from Register to ReviewDesk
```

**Successful returns.** Only direct projections from the original input distinguish individual fields. The input record defines the classification. A sensitive input field or an input field containing a sensitive member is private. An annotation on a temporary record alone does not reclassify a public input. Aliases, calls, arithmetic, constructors, containers and recovery expressions join the sensitivity of their inputs. A private condition also marks returns under that choice, including later fallthrough. The entry must construct each returned record explicitly. Each result field that could depend on private input, or whose own type contains a sensitive member, must be marked `sensitive`. The compiler rejects an assertion controlled by sensitive data in the entry. Move loops and mutation into pure helpers with explicit inputs. The analysis can reject safe programs when it cannot separate their dependencies.

**Host contract.** `Program::handoff()` exposes the declaration and `Program::handoff_signature()` gives both concrete record schemas. `Program::handoff_data(function, source, destination, input)` compares all three names before decoding. Obtain route identities from authenticated host connections. An agent-supplied name is insufficient. The Rust `Delivery` exposes `route()`, `data()` and top-level `sensitive_fields()`. Normal host evaluation and tracing are closed for the whole file. Native tests operate on fixtures. No transport or write is performed.

The check covers private inputs in successful results. It cannot prevent disclosure through timing, errors or a missing result. Treat these as private too. It does not authenticate endpoints, encrypt data, erase memory or enforce host storage policy. Existing single-check guards keep their separate restrictions.

### Block syntax

Use `fn` for functions, `{` and `}` for blocks, `set` for reassignment and `//` for line comments. Pure decisions, tests and managed programs share these rules. Whitespace between tokens does not determine scope. Use lowercase `true` and `false`. The [syntax tests](../tests/layout.rs) check this across all entry points. The [fundamentals lesson](guides/fundamentals.md) contains a complete runnable example.

## 4. Names, packages and imports

### Executable local modules

[Follow the lesson](guides/modules.md) to import the same checked function from two programs. The [file loader](../src/program/modules.rs) runs before evaluation. There is no initialisation code.

```stane
stane "next"
import notices::{Post, Review, Decision}
import review::{check}

fn main(r: Review) -> Decision {
    return check(r)
}
```

Libraries begin with `stane "next"` and `module review`. The name must match the import path. Place all imports before declarations. Each library exports at least one `pub type`, `pub enum`, `pub fn`, `pub constraint` or `pub guard`. Library guards must be public. Other declarations default to private. Libraries may contain native tests. Import names explicitly, including every type named in source. Imported names cannot be re-exported. Duplicate names and cycles fail. A private helper may share a name with a helper in another module. Both record and enum identity include the declaring module. The host can select only pure entry-file declarations. A library export alone does not become a callable HTTP or CLI entry.

An import such as `import lib::review::{check}` resolves to `lib/review.stane` below the entry file's directory. Transitive imports use the same root. Use up to eight segments, each starting with a lowercase ASCII letter and followed by lowercase ASCII letters, digits or underscores. The lexer limits each to 64 bytes. Device names, path strings, traversal, symbolic links and network locations are excluded. Deploy from an operator-owned directory that cannot change during compilation.

Load each dependency once per component graph. A linked application loads the task and guard separately. For each graph, count its root towards 32 files, 512 KiB of source and 128 declarations including tests. Each file is at most 65,536 bytes. Keep declaration order inside each file. Compilation and runtime diagnostics retain the owning file and a one-based position. `ST140` covers module loading or visibility. `ST141` means the dependency lock is absent or different. Name collisions use `ST110` and limits use `ST130`.

`stane lock APP.stane` checks the graph, then writes `APP.stane.lock` using a temporary file and rename. The lock starts with `stane-lock 1` and LF. In lexical module order append `module NAME BYTE_COUNT`, LF, the exact dependency bytes and LF. The root, request data and host configuration are separately reviewed. Even a library comment or line ending changes its lock. Only explicit locking updates the snapshot. Check, syntax, test, eval, trace, inspect and server startup verify it. Locking does not run tests. The server runs every reachable native test before serving its in-memory snapshot. Directory test discovery skips library roots and executes shared tests once per importing app. A diamond dependency runs once within an app.

`program::compile` and `check_source` remain byte-only. Use `program::load` for an importing file. Pure programs, guard applications and file-based agent tasks support imports. Use `tasks::load` or `application::load` for these entries. Legacy managed workflows still use self-contained source. To install a guard with dependencies the Linux writer verifies the lock and preserves the reviewed source graph. `program::archive` captures the application and imports. `program::compile_archive` validates the package without reading current files. Invalid archives can report `ST142`. There is no remote registry or automatic trust in an agent-supplied lock.

### Local packages

M38 adds an offline [package workflow](guides/packages.md) for typed pure programs, libraries and guards. The package name is a portable lower-case module component matching the stem of `NAME.stane`. Place a UTF-8 manifest of at most 32 KiB beside it as `NAME.stane.package`. Start with `package NAME X.Y.Z`. Follow with one `dependency MODULE X.Y.Z` line per reachable import, including transitive imports, in lexical module order. Each version component is a decimal unsigned 32-bit integer in its shortest form. There is no version resolution.

| Command | Contract |
| --- | --- |
| `stane package inspect ENTRY` | Verify the existing import lock and manifest. Show versions and the permissions implied by the checked program. |
| `stane package pin ENTRY NEW_PIN` | Create a new review candidate binding the manifest, entry, exact dependency snapshot and permission inventory. The pin contains source bytes. Protect it like the source. |
| `stane package verify ENTRY PIN` | Compare with a separately trusted pin. Refuse a changed package even if the distributor also refreshed its import lock. |
| `stane package install ENTRY PIN NEW_DIR` | Verify before installation. Copy only the reviewed graph, lock where needed, manifest and entry into a new directory under an operator-controlled parent. |

The permission inventory describes requests such as reading register facts, screening an input or requesting a named write at a destination with a time limit. It grants no authority. Installation runs no package code. Keep the reviewed pin independent of the distributor and verify installed sources before use. Ordinary module loading continues to enforce the dependency lock. It does not automatically consult the package pin.

Invalid package declarations use `ST143`, changed bytes or versions use `ST144` and permission changes use `ST145`. Source, type or import-lock errors can stop verification earlier. Existing programs can continue to use local modules without a manifest.

### Proposed distribution model

The older `use` grammar in [language.ebnf](grammar/language.ebnf) belongs to the proposed application edition. Remote registries and automatic dependency resolution remain open. The current executable grammar is [program.ebnf](grammar/program.ebnf).

## 5. Types and values

The type system is static, nominal and first order. Values are immutable. Bindings may be reassigned only where explicitly declared mutable. There is no null, implicit truthiness, implicit conversion, pointer or subtyping. Records, enums and pure functions support explicit type parameters.

| Type | Domain and operations |
| --- | --- |
| `Int` | Signed 64-bit integer, from −2⁶³ through 2⁶³−1. Overflow is a runtime error. Compute the minimum value as `-9223372036854775807 - 1`. |
| `Bool` | Exactly `true` or `false`. |
| `Text` | Sequence of Unicode scalar values. No automatic normalisation, trimming or case conversion. |
| `List<T>` | Finite, ordered, homogeneous sequence. Indexing starts at zero. |
| Named enum | One of the declared cases, each carrying zero or one typed value. |
| `Option<T>` | `Some(T)` or `None`. |
| `Result<T, E>` | `Ok(T)` or `Err(E)`. |
| Named record | Nonempty fixed set of named fields. Each field appears exactly once. Recursive value types, including cycles through lists, are rejected. |

Record construction uses `new Order { unitPence: 100, count: 2 }`. Field order is immaterial to type identity. Evaluate the initialisers in source order. No unknown or absent fields. Access a field with `order.count`. A record with the same shape and a different declared name is a different type.

A list literal such as `[1, 2, 3]` infers its element type from the first item and checks all others against it. An empty literal needs a known list type from an explicit binding, argument, record field or return context. Ambiguous empty lists are rejected. Lists and records behave as values, including across calls. An implementation may share storage if no program can observe mutation.

The maximum individual text value is 1,048,576 UTF-8 bytes. Lists contain at most 65,536 elements. Values may nest to depth 32 counting records and lists. Reject construction or decoding past these limits. Hosts may declare stricter resource ceilings before binding.

## 6. Bindings, expressions and functions

- `let total = 0` creates an immutable binding. `var total: Int = 0` creates a local variable.
- `set total = total + 1` replaces the value of a visible variable of exactly that type. Assignment is a statement. Parameters, loop variables and record fields are read-only.
- A binding enters scope after its initialiser, ends at its block boundary and must be initialised exactly once on entry. A variable in an outer block may be updated inside a nested block.
- Function signatures require parameter names and types and one return type. Calls are positional and strict. No overloading, default arguments, implicit captures or variadic functions.
- Resolve and check all declarations including unused ones. Reject direct and indirect recursion. The longest call path through functions and tasks is 64 frames including the entry point.

| Binding power, high to low | Operation |
| --- | --- |
| Calls, construction, grouping, `.` | Calls and field selection. A field cannot be invoked as a function. |
| `!` and unary `-` | Boolean negation and checked integer negation. Associate right. |
| `*` `/` `%` | Integer multiplication, division towards zero and remainder with the dividend’s sign. |
| `+` `-` | Integer addition and subtraction. Use `join` for text. |
| `==` `!=` `<` `<=` `>` `>=` | At most one comparison. Equality for like types. Ordering only for integers. |
| `&&` | Boolean conjunction. |
| `\|\|` | Boolean disjunction. |

All repeating binary operators associate left. Evaluate operands and arguments left to right. Short-circuit Boolean operators skip their right operand when possible. Both operands must type-check. Division or remainder by zero and the minimum integer divided by −1 or taken modulo −1 fail. Equality uses exact scalar sequences for text, corresponding elements for lists and named fields for records.

A pure `fn` may call other pure functions, mutate local variables and fail checks. It cannot issue `ask`, `perform` or `run`. There is no ambient clock, randomness, process environment or filesystem in a pure function.

## 7. Branches, iteration and tests

`if` takes a Boolean and executes only the selected block. The `else` block is optional. All reachable paths through a function or task must return an expression of its declared result type. Reject unreachable statements after an unconditional return or a branch where both arms return. A loop alone never guarantees a return.

```text
fn sum(values: List<Int>) -> Int {
    var total = 0
    for value in values limit 100 {
        set total = total + value
    }
    return total
}
```

Evaluate the list once. The literal limit is in 1 through 65,536. If the list is longer than the limit, fail **before the first iteration**. Otherwise iterate in list order with a fresh binding per item. Return inside a loop exits the enclosing routine. No implicit truncation, `break`, unbounded loop or parallel evaluation.

`assert condition` requires a Boolean. A false result stops the run at the assertion. A `test "description" { ... }` is an isolated, parameterless, pure block. It cannot return, invoke tasks or access real services. Success means all statements complete. Tests are never executed on module load. Effectful scenarios use the separate host fixture format.

## 8. Tasks and conditions

### Executable agent tasks

Recorded fixtures exercise the [Rust task API](../src/tasks/mod.rs). Define pure types and functions, then 1–16 agents with named input and output types, zero to 16 named children and one root task, each with a single typed argument, and optionally one recorded `mock`. Each request consumes the preceding typed value. The agent name, input and explicit reply type must agree with its declaration. Each allow list names exactly the direct agent calls and child delegations used by that task. Each path ends with a pure unary call whose result matches the task output. See [branching inside tasks](#branching-inside-tasks). An optional `assert guard(reply)` must return `true` before forwarding. A reply is a data literal. Source, additional fields and trailing instructions fail decoding.

Check every adapter binding before the first dispatch. Declare 1–16 calls and separate 1–65,536 byte budgets for cumulative canonical input and raw output. A path that returns early can spend zero calls. Each call debits the remaining budget. A short or oversized reply, failed guard, unknown binding or adapter error stops the task. Explicit transport deadlines and identity checks belong to the host. The task has no tool permissions, implicit retries or live fallback. `ST300` denotes invalid task input, `ST310` exhausted limits, `ST320` invalid replies or guard failure, and `ST330` binding or transport failure.

`stane check FILE` checks the whole task including mock order without dispatch. `stane task FILE` uses only its recorded fixture. An embedding host may implement the [adapter trait](../src/tasks/mod.rs) and explicitly call `Task::run`. See [the failure tests](../tests/tasks.rs).

### Parallel task readers

M36 permits one pair of independent reads at a task step. For example, `let checks = parallel { ask Ledger<Bool>(quote), ask Budget<Bool>(quote) }` binds a `List<Bool>` containing the ledger answer first and the budget answer second. An optional `assert` after the pair sees the entire list. See [the lesson](guides/concurrency.md) and [grammar](grammar/program.ebnf).

- Both agents must be distinct, declared and allowed by the current task. Both read the same latest value and return the same checked reply type. A pair cannot delegate, perform a write or transfer a permit. `parallel` is contextual after the assignment. Existing sequential calls keep their syntax.
- Count two calls on that path. Debit two copies of the canonical input before dispatch. Split the remaining output allowance evenly, giving any odd byte to the first reader. Each reader needs at least one byte. An oversized reply invalidates the pair even if the other reader has space left. Only the bytes used by a successful pair count against the next step.
- The host must opt in through `Adapter::reader` and bind every potential recipient before dispatch. A [reader](../src/tasks/parallel.rs) receives one bounded request and reply sink. The adapter must enforce read-only credentials, timeouts and recipient identity. The language cannot police side effects inside a host implementation.
- Join both reads before consuming either result. Validate both replies and preserve declaration order regardless of completion order. Mocks also use declaration order. On failure or observed cancellation, publish no result to the next step. The parent retains control of input replacement and withdrawal. Cancellation cannot retract bytes already sent or interrupt a blocked transport.

### Linked applications

The executable [application grammar](grammar/program.ebnf) links one named task, an optional checked handoff, one named guard and one permitted operation. Compare [ProcessInvoice](../tests/fixtures/applications/invoices/main.stane) with [RouteRepair](../examples/composition/main.stane). A task may also contain child tasks and import pure declarations. The application contains no principal, model endpoint, credential, register values or live grant.

1. Resolve all components beside the application. A filename has a stem of 1–64 ASCII letters, digits, underscores or hyphens and the literal suffix `.stane`. Components must be distinct. The loader checks regular files, component import graphs and existing locks. Loading never refreshes locks. Trusted operators must approve the entry sources as well as their dependencies. Locks cover imports only.
2. Resolve the named task and guard and compare the declared action with the guard's operation. A direct link takes one public scalar `Args` record or `Result<Args, E>` where `E` is an enum with unit cases. A checked link takes a draft record or its corresponding `Result` and applies the named handoff. The final public name `Args` and every field name and type must match the guard exactly. Ordinary module type identity remains nominal. A linked application rejects guards requiring the dedicated sensitive writer.
3. `run Task(input)` consumes the input supplied by the host. A record or `Ok(record)` proceeds to the handoff if present, producing an immutable proposal. `Err(why)` ends the application as `Stopped(why)` before handoff or guard evaluation. An invalid reply or transport fault is an execution error. It cannot become a normal stop or a permit.
4. `evaluate Guard(proposal)` gets facts and the approval state from the host. Checks still run in source order. `Hold(reason)` and `Reject(reason)` must return the original outcome and reason. All three arms must appear exactly once. The additional host check blocks an attempted apply without approval as `Hold(ApprovalMissing)`.
5. Only the `Apply` arm introduces a permit. A permit has no literal syntax, wire representation or ordinary value type. It cannot enter an agent message, field, function argument, return value or child loan. The only valid consumers are `perform Operation(proposal) using permit` and `cancel permit`. A successful dispatch expression returns its receipt directly or binds one immutable receipt which must be returned immediately. Cancellation returns `Cancelled`. An application must have at least one syntactic perform path.
6. An Apply arm can branch on a public Boolean field of that same proposal, optionally negated with `not`. Both branches must terminate. An omitted `else` uses the remaining statements as the false path. At most 16 conditions may nest. The checker visits both arms even when a mock always selects one. Each path consumes or cancels the permit exactly once. Two mutually exclusive uses are valid. A sequential second use fails.
7. The [Rust API](../src/application/mod.rs) moves the proposal into evaluation and consumes the permit with a single callback. The callback receives the pinned guard and unchanged arguments. It represents a request to an independently controlled writer. It cannot establish freshness or exclusive authority across separate executions. The Linux adapter rechecks the guard archive and current revision in the submission transaction. The writer also checks the principal, current grant, evidence, exact arguments, version and prior use. A separate approved revision is necessary for a changed proposal.

**Checked link.** Declare `handoff prepare from "prepare.stane"` between task and guard, name the guard's destination in `allow { QueueInspection on inspectionQueue }` and bind `let proposal = prepare(draft)` immediately after the task. The standalone handoff must name this function, task as source and guard as receiver. The successful task schema must equal its input schema. The handoff input declares the privacy labels. It must project fully public guard arguments. The guard, branch and permit may use only the projection. An unsupported handoff, sensitive output, wrong route or incompatible schema gives `ST340`, `ST341`, `ST342` or `ST120` respectively. Evaluation failure gives `ST407` before dispatch.

**Live authority.** A host calls `Application::propose_on` with a separately authorised task, function, guard, operation and destination. A mismatch or missing handoff fails before adapter access. The direct `propose` rejects checked links. The host must also trust the source revision, check the frozen handoff and installed guard archives, and keep the task adapters inside the private boundary. Name matching cannot authenticate a revision. See the [repair walkthrough](guides/composition.md).

**Application tests.** Place `scenario` blocks after the application. Give each a distinct, single-line title, explicit synthetic `facts`, Boolean `approved` and exact `expect`. The recorded task supplies the request. One suite runs the mock once and binds its result to each case independently. Expectations may name `Apply(operation)`, `Hold(reason)`, `Reject(reason)`, `Stopped(case)` or `Cancelled`. A fixture requires a task mock. Up to 128 cases are accepted. The observer reports titles, decisions and error codes. Neither `stane scenario` nor `stane test` installs a rule, contacts an agent or spends a grant.

**Diagnostics.** `ST401` means an already consumed permit. `ST402` marks a changed or different proposal. `ST403` covers unauthorised operations, invalid permits and changed refusal reasons. `ST404` reports incomplete matches or unfinished paths. `ST405` flags unreachable statements. `ST406` identifies invalid component bindings. `ST407` stops an evaluation with invalid facts, an invalid guard result or a missing action field. Ordinary type, syntax and lock diagnostics also apply. See [negative compiler tests](../src/application/check.rs) and [end-to-end tests](../tests/applications.rs).

### Branching inside tasks

The [task compiler](../src/tasks/parser.rs) accepts terminal `if` and `match` blocks in roots and children. An `if` reads the latest Boolean or calls a pure unary predicate on the latest value. It requires an `else`. A `match` examines the latest enum, `Option` or `Result` and must cover each case exactly once. Payload cases bind a fresh latest value. A unit arm keeps the matched value. Each path returns a pure unary call of the declared result type or branches again. At most 16 control-flow branches may nest in one task.

The allow list covers the union of direct recipients across paths. Each branch inherits the remaining budget after the common prefix. The compiler checks every path and reports the maximum possible agent calls. Mutually exclusive calls do not add to each other. A delegated child still reserves its full declared allowance. Runtime charges the selected path only. All possible bindings, including untaken branches, must pass preflight. Mocks list the agents actually called, with an empty body allowed for an early return. The compiler checks a possible complete sequence without running it. Playback rejects a transcript that does not match the chosen path. See [branch tests](../tests/task_branches.rs).

### Borrowing across tasks

**M23 · local Rust API.** The trusted host creates one [input owner](../src/tasks/input.rs) for a logical run with `task.input_owner()`. The parent retains ownership throughout. The root can share read-only views of a complete typed input. A child can return a proposed change as data. It never receives a mutable reference, approval or capability to dispatch a task.

| State | Child access | Parent action |
| --- | --- | --- |
| Unset | No loans | Validate the initial input with `set`. |
| Set | Any number of read-only loans | Read, start the typed chain or close access with `begin_change`. |
| Changing | No new loans. Outstanding views refuse further reads. | Wait for references to end before replacing the value. |
| Replacement rejected | No loans, including to the previous value | Correct the input and explicitly set it again. |

`set` requires exclusive Rust access. It removes the previous value before decoding the replacement. A valid Stane literal must match the task's input type. A failed decode reports `ST300` and leaves the owner closed. The owner can publish a replacement only after previous references cease to be usable. This includes a replacement with identical bytes. See the Rust example.

`borrow` returns an optional `InputLoan`. Its `read` method renders a copy of the settled input. Withdrawal stops future reads through the view. Bytes already returned cannot be recalled. Only supply fields appropriate for the recipient.

`TaskInput::run` checks the loan before and after each adapter call and before returning the result. Withdrawal can discard a reply and stop subsequent calls. It cannot cancel an already admitted call in another process. A closed input reports `ST331`. Each owner admits at most one run attempt with a set input, including a failed attempt. Another attempt reports `ST332`. Resetting the input never restores that attempt. The existing `Task::run` and `run_mock` remain separate ways for a trusted host to start independent runs.

### Named children and cross-process checks

A `child` must precede its only caller. The caller names `Verify.delegate` in its allow list and may use `let finding = delegate Verify<Finding>(minimise(proposal))`. A pure unary projection may reduce the latest value to the child's parameter type. Passing the whole value discloses all its fields. The child sees its parameter and its own bindings. Returning a value transfers no approval. Recursion, repeated delegation of one child, unused children, tool permissions and undeclared calls are rejected. The [grammar](grammar/program.ebnf) and [three-agent example](../examples/tasks/children.stane) show the executable syntax.

At child entry the runner deducts the entire declared child budget from the immediate parent. Unused capacity stays reserved for that attempt. The compiler checks declared call totals. Runtime checks include message lengths and available capacity at each boundary. A root fixture supplies one ordered stream of actual agent replies. A failed check in the child stops its parent too.

`TaskInput::run_checked` also polls a host predicate at handoffs. If withdrawal interrupts a dispatched call or a transport fails, inspect `unresolved()` before reconciliation. Silence does not establish whether another process finished. The [local quote host](guides/orchestration.md) demonstrates a canonical target and version, matching approval, expiry and exclusive attempt creation across cooperating processes. Its files require trusted publishers and a protected directory. It detects changes at check points. It cannot provide continuous remote revocation or recall messages.

Only the trusted host can submit the final proposal. A writer must independently check current facts, revocation, expiry, exact operation and arguments, version and prior use. Revised actions need matching approval.

### Static guard warnings and observed coverage

`stane lint FILE...` loads checked entries without executing scenarios. `STW01` through `STW05` describe unused facts, unused reasons, absent expectations, shadowing and contradictions respectively. See [diagnostic limits](guides/guard-diagnostics.md). Warnings are advisory by default. `--deny-warnings` exits 1 on findings. `stane coverage FILE...` runs pure scenarios and exits 1 for any failure or declared outcome with zero passing examples. Outcomes include both the decision kind and the reason or action. Coverage by outcome is weaker than coverage of every path. Invalid entries exit 2. Diagnostics have no effect on evaluation order.

### Proposed extended tasks

A task is a typed routine with an explicit permission list and budget. The task header gives the maximum authority the source requests. A deployment can reduce it. A task cannot grant itself privileges.

```text
task Inspect(diff: Text) -> Finding {
    allow { Reviewer.ask }
    deny { SaveReport }
    budget { calls 1 time 60s input 32768 output 4096 }
    requires nonempty(diff) && bytes(diff) <= 16000
    ensures result.risk >= 0 && result.risk <= 5 && nonempty(result.summary)
    let finding = ask Reviewer<Finding>(diff)
    return finding
}
```

This fragment is from review and publication. Conditions are pure Boolean expressions. A precondition sees parameters and top-level pure declarations. A postcondition also sees `result`, the tentative return value. Neither can see body locals. Only postconditions can use the reserved name `result`.

At entry, evaluate `requires` clauses in source order. Stop at the first false or failing clause. At return, evaluate the returned expression once, then all `ensures` clauses in source order. A failure withholds the return value. **A postcondition cannot undo earlier writes.** Check all safety-critical properties before requesting a write. Use independent destination enforcement as well.

Only a whole binding initialiser inside a task can request an effect or invoke a task. This makes the order of operations explicit. Calls cannot hide inside a Boolean expression, a constructor, a test or a return. An effect must finish successfully before its value enters scope. A task never catches a failed effect and continues. An ordinary typed value such as `{"accepted":false}` can express a valid negative decision.

`run Inspect(diff)` invokes another statically named task synchronously. Bind and type-check arguments as for a pure call. The child sees its own arguments and its own local state. Parent permissions, counters, deadlines and cancellation remain active. The parent receives a value only after the child’s postconditions pass.

## 9. Models and agents

A model declaration names a deployment requirement. In this preview `local("family:tag")` selects a local binding. The family and tag are both nonempty, begin with a lowercase ASCII letter or digit and continue with lowercase letters, digits, dots, underscores or hyphens. The combined name is at most 128 ASCII bytes. A tag is a selector. The host must freeze the actual model identity, endpoint and renderer when binding.

An agent names one model and optionally one skill package. A skill selector consists of exactly two segments using the path segment rules in §4. Skill content is versioned data. It cannot supply permissions, overwrite a trusted host setting or install executable dependencies. The agent's `allow { infer }` permits only the declared model interaction. The enclosing task must separately request `AgentName.ask`.

`ask Reader<Decision>(issue)` requires a declared agent, a concrete result type and a `Text` prompt. Evaluate the prompt, construct a request with the frozen renderer and skill, then pass it to the broker. Each call has a fresh context. Previous messages are included only if the program passes them explicitly. No background history, provider substitution or tool loop may influence the request.

The adapter must obtain one complete UTF-8 response. Reject an incomplete finish, multiple alternatives, a structured tool request or a reply over budget. For `Text`, use the exact decoded text without trimming or stripping Markdown. For all other types, accept exactly one JSON value matching §14. A mismatch terminates the task. Never silently coerce, repair or repeat a request.

**A successful decode establishes shape.** A model can fabricate a plausible number, cite a nonexistent document or assert that tests passed. Apply domain checks and obtain independent evidence where it matters.

### Agent handoffs

A handoff is an ordinary typed data dependency between steps under human-written control flow. The program chooses the sender, recipient, payload, response type, conditions and permitted next action. All possible recipients must be named statically. A reply can influence which permitted branch runs. It cannot introduce a new destination. Before data crosses to another agent, validate the target, resolved model, skill and actual outgoing content under §13. When seeking human approval, show these details to the operator. If roles require separate operators, models or providers, deployment policy must establish that independence. Two different identifiers alone do not establish it.

In the handoff program, an author proposes a rationale for a fixed candidate. A critic receives a structured dossier serialised with `show`. The program validates the candidate binding at both steps. In that program, the value used for the decision comes directly from the evidence adapter. The adapter must bind a fresh receipt to immutable candidate and requirement versions. An `Evidence` record by itself has no authority. Both a constructor and a model could produce a value of that type. Agent agreement cannot substitute for that call. The final output requests human review. It grants no release permission.

The optional Rattle research design concerns evidence about a particular program and formal property. It adds no implicit compiler, proof primitive or trust in natural-language replies.

## 10. Tools and host bindings

```text
tool QueueStaging(revision: Text) -> QueueResult = managed("builds/queue-staging")
```

A tool declaration has one typed parameter, one result type and an operation key consisting of two segments as in §4. Wrap multiple fields in a record. `perform QueueStaging(revision)` resolves the declared tool, checks the input type, requests one broker dispatch and validates the returned value using §14. The binding carries an independently trusted schema and destination. A source contract cannot choose a URL, executable path, service credential or unrestricted connection at runtime.

The trusted registry classifies each operation, limits its resources, and identifies the adapter, permitted destinations, input and output schema, authorisation requirements and control evidence. The broker must reject a missing, expired, ambiguous or incompatible binding. It must not infer that a tool is read-only from its name or description.

A managed create-file adapter must preview the exact output bytes and destination, confine the write to the selected root, and atomically refuse replacement. A connected service must verify the caller and its own resource permissions. For example, `QueueStaging` must independently confirm passing checks and recorded review against the exact immutable revision before queueing it, even if a caller supplied two true flags. If the necessary controls cannot be demonstrated, refuse the action. The language does not control other applications or direct routes around the adapter.

## 11. Permissions and call graphs

A right is either a declared agent with `.ask` or a declared tool name. Compare resolved identities. A managed operation has a canonical registry identity. At binding, recheck permissions and reject aliases that introduce duplicates or would evade a denial. An agent right belongs to its locked declaration, including skill and model. Different roles can share a model and still require distinct rights. Apply host limits on the shared model as well. A task must request at least one right. Use a function for a computation that needs none. Duplicate rights, unknown rights and an overlap between `allow` and `deny` are static errors. An allowed but unused right produces a warning and is removed from the plan.

Compute the potential effects of a routine in dependency order.

| Construct | Required rights | Maximum calls |
| --- | --- | --- |
| Pure expression, assignment, return or assertion | Empty | 0 |
| `ask A<T>(p)` | `A.ask` | 1 |
| `perform Op(v)` | `Op` | 1 |
| `run Child(...)` | All effects of Child | Child’s computed maximum |
| Sequence | Union of possible effects | Add counts on paths that can continue |
| Conditional | Union of both arms | Maximum of mutually exclusive paths |
| Loop with literal bound N | Body effects | At most N iterations of the body |

Compute the maximum over **complete control-flow paths**, including early returns. Carry separate maxima for fallthrough and return so a terminating arm does not inherit later steps. Count both branches as reachable for checking, even for a literal condition. For loops consider zero through N iterations and any first return. Saturate above the permitted maximum to avoid arithmetic overflow. Reject when any routine needs a denied or undeclared right or exceeds its own static call limit.

A child denial applies inside that invocation. In PrepareReport, Inspect cannot save a report. The parent can request a save after Inspect has returned because the parent declares it separately. A child can never acquire rights omitted by its ancestors.

Before starting, bind every reachable operation, including untaken branches. Check each operation against the intersection of the source permissions, deploying organisation, caller, workspace and host controls. Absent policy grants nothing. Denials win. A preview, warning or user click cannot repair a missing right. Revalidate the selected action against current policy immediately before dispatch.

## 12. Budgets and execution

| Clause | Permitted range | Accounting |
| --- | --- | --- |
| `calls` | 1–1,024 | Each dispatched model request or managed operation costs one, including child effects. A call to `run` itself is free. |
| `time` | 1–3,600 seconds | Monotonic elapsed time from task entry, including validation, approval and waiting. Earliest active deadline wins. |
| `input` | 1–16,777,216 bytes | Cumulative UTF-8 body bytes sent for effects. Include model framing and skill instructions or the exact tool argument encoding. |
| `output` | 1–16,777,216 bytes | Cumulative complete or partial response body bytes before decoding, filtering or trimming. |

Budgets exclude transport headers, credentials and the program’s entry arguments and return value. Bound the latter separately with the value limits and host policy. Token counts and billing are outside the byte contract. Adapters must disclose what they measure. If a required bound is not measurable, that adapter cannot claim to satisfy it.

1. Start task counters before checking preconditions. Check host execution limits and cancellation throughout interpretation.
2. Prepare the exact action. Compare sizes, available calls and time against **every active task**. Reject before consent if already over budget.
3. Obtain the required policy decision and any human approval, recheck the frozen request, authorisation and deadline, then durably reserve a single call and its input charge in all active scopes before dispatch.
4. Debit received bytes while reading, including invalid output. Stop at the first excess. Discard the partial result. Failure after dispatch never refunds the call or authorises a retry.
5. Complete decoding, assertions and postconditions before success. A deadline at or beyond its endpoint is expired. Ignoring a late reply does not establish that a remote service stopped work.

For example, a parent with 10,000 input bytes remaining enters a child with an 8,000-byte cap. One 6,000-byte prompt leaves 4,000 for the parent and 2,000 for the child. A second child prompt of 2,001 bytes must fail before dispatch. Static counting cannot generally know dynamic byte totals.

## 13. Approval, failure and recovery

Every effect requires a fresh authorisation decision. The selected profile must be fixed before binding. In the conservative interactive profile each effect also requires a fresh trusted human approval. The supervised profile permits a previously authorised rule for a bounded local inference or read only when purpose, recipients, input class, limits and validity are fixed and enforced by the deployment. Re-evaluate that rule on the exact request on every occurrence and record its decision. If a condition fails, stop. No silent fallback to broader rights.

In the supervised profile, consequential writes and new disclosures require a separate, one-use human approval in addition to machine checks. An action outside policy cannot be approved. A service owner can remove the action entirely. For example, the synthetic clinical discussion can only return a review packet. It has no prescribing operation.

For a human decision, a host must present the actual operation, resolved resource, relevant input, disclosed data, remaining limits and known consequences. Source text and model output cannot supply approval. Automated evaluation uses explicit test doubles without real external effects.

Bind a human approval to the authenticated operator, run, step and occurrence, action identity, exact payload, destination, remaining authority, policy revision and expiry. Reject changes. Consume approval once, with a durable action intent before dispatch. A successful model call cannot imply consent for a subsequent write.

| State | Required handling |
| --- | --- |
| Rejected | No dispatch for this action. Explain the failing rule. |
| Failed | A definite check or execution failure. Preserve earlier effect records. |
| Cancelled | Stop admitting new effects. Ignore late inference output. Report any completed effect separately. |
| Indeterminate | The external outcome may have occurred. Preserve intent and require reconciliation. No automatic replay. |
| Succeeded | The result has passed its checks. Record completed actions separately from the program return value. |

A lost response after an external write takes precedence over a simple failure or cancellation when the write outcome is unknown. A returned error, revoked authority or failing postcondition does not roll back a completed operation. Recovery must distinguish “definitely not dispatched” from “outcome unknown”.

### Resource access in the test-referral profile

Where multiple task instances can address the same protected record, a host must resolve its canonical identity before coordinating access. A shared read requires independent permission and excludes an active writer. A write requires exclusive access and an unused grant. Concurrent conflicts must halt the new request before dispatch. Two distinct but equivalent names for a record must never permit overlapping writes.

A grant authorises at most one admitted dispatch of the approved action. Releasing the access guard, returning the task, delegating again or restarting a process cannot refresh a consumed grant. If a write has an unresolved outcome, withhold dependent reads and further writes pending reconciliation. These are host rules. No new source syntax or compile-time ownership analysis is implied.

### Decision records for a supervised host

A host claiming the supervised profile must associate each consequential branch and effect with the checked plan, a stable rule identifier, an outcome, the relevant source span and references to the inputs used. Distinguish observed facts, untrusted proposals, policy decisions, human choices and delivery receipts. A reason generated by a model is an untrusted claim. A decision record must identify the actual rule evaluated. It must never claim access to a model’s internal reasoning.

For each protected action, the independent host policy must require the appropriate sources and evidence for that action even if a programme substitutes a literal for a tool result. Only the trusted host can attest the origin of a value. If the host cannot preserve the required record or determine the admissible destination and data, refuse dispatch. A post-dispatch recording failure triggers recovery under §13.

### Release of a supervised result

An entry return is a disclosure at the host boundary. Before returning any bytes, the supervised host must check the authenticated recipient, purpose, source scope, current rule revision, permitted fields, value constraints and any required approval against the complete proposed output. A private function or child task returning inside the same interpreter is not an external disclosure. A new delivery to an outside system is an explicit managed operation and consumes its own budget.

Compute the approved view with trusted logic. Reject unapproved recipients, extra fields, over-broad requests and missing evidence. Do not stream partial values or echo rejected content through diagnostics, trace data or fallback channels. A projection is permitted only if defined in the reviewed plan. Bound free text separately or withhold it where the policy cannot be enforced. A valid schema does not establish factual correctness or absence of sensitive information.

Record the release decision independently, consume applicable one-use authority before delivery and reconcile uncertain delivery. No automatic resend. A refusal must suppress the external result without claiming to have undone previous actions. [The delivery guide](DELIVERY.md) applies this rule to an offline research example.

## 14. Wire format and standard library

A proposed command-line entry takes one UTF-8 JSON object whose keys exactly match the entry routine’s parameter names. A no-argument entry accepts `{}`. For the §2 example the input is `{"issue":"Saving a blank note crashes the editor"}`. Return one JSON value on standard output. Diagnostics, approvals and receipts have separate channels.

**Executable HTTP encoding.** The current server accepts the single input value directly. A unit-only enum uses a JSON string. Options, results and all variants of mixed enums use an object with `case` and, only for a payload case, `value`. Reject missing, extra or repeated fields at every level, in either order. Generated OpenAPI uses `oneOf` for the cases. The CLI continues to use Stane literals.

### Structural decoding

- Accept JSON booleans, decimal integers in range, strings, arrays and objects for the corresponding declared types. Reject null, duplicate keys, missing or extra fields, unexpected keys, invalid scalars and trailing non-whitespace.
- Integer tokens may have a leading minus. Reject exponents, fractions and numeric strings. Treat negative zero as zero.
- Decode fields recursively with no coercion. Validate before exposing the value. A shape check is not evidence of provenance.
- `show` emits compact deterministic JSON. Use declaration order for record fields, list order for elements, shortest decimal integer spelling, lowercase booleans and UTF-8 text. Escape quotes and backslashes, use lowercase four-digit `\u00xx` escapes for U+0000 through U+001F, and leave other scalars unchanged. No terminal newline. Tool payloads use the same encoding of the single argument.
- Model `Text` results use the raw text exception in §9. Tool `Text` results remain JSON strings. A host may wrap a domain result in a transport protocol but must validate and extract exactly the declared value.

### Pure built-ins

These functions run in typed programs. `T` denotes one element type in a signature. Built-in names cannot be redeclared at the top level. They have no clock, environment, network or broker access. See the [implementation](../src/program/builtins.rs) and [tests](../tests/stdlib.rs).

| Signature | Meaning |
| --- | --- |
| `bytes(Text) -> Int` | Count UTF-8 bytes. |
| `nonempty(Text) -> Bool` | At least one character other than ASCII space, tab, CR or LF. |
| `contains(Text, Text) -> Bool` | Exact, case-sensitive substring test. The empty string matches. |
| `starts_with(Text, Text) -> Bool` | Exact, case-sensitive prefix test. The empty prefix matches. |
| `trim(Text) -> Text` | Strip ASCII space, tab, CR and LF at the ends only. |
| `join(Text, Text) -> Text` | Concatenate without a separator. Fail with `ST130` above 1,024 UTF-8 bytes. |
| `len(List<T>) -> Int` | Count elements. |
| `at(List<T>, Int) -> Option<T>` | Zero-based. Negative or out-of-range indices return `None`. |
| `min(Int, Int) -> Int` | Smaller of two integers. |
| `max(Int, Int) -> Int` | Larger of two integers. |
| `abs(Int) -> Int` | Absolute value. The minimum signed integer fails with `ST202`. |
| `parse_int(Text) -> Option<Int>` | Parse an optional minus and ASCII decimal digits within the signed 64-bit range. `-0` is valid. Leading zeroes on longer numbers, whitespace, a plus, fractions and overflow return `None`. |

The broader task design also proposes `append` and `show`. Neither function is available in typed programs. The empty list `[]` needs a type before a call such as `len(xs)`.

#### Text and calendar validation (M35)

| Signature | Meaning |
| --- | --- |
| `ends_with(Text, Text) -> Bool` | Exact, case-sensitive suffix test. The empty suffix matches. |
| `is_ascii_digits(Text) -> Bool` | One or more digits from `0` to `9`. Leading zeroes are allowed. No numeric conversion or range check. |
| `is_valid_date(Text) -> Bool` | Exactly `YYYY-MM-DD`, years 0001–9999, using Gregorian month lengths throughout. A leap year is divisible by four, except centuries unless divisible by 400. |
| `is_valid_time(Text) -> Bool` | Exactly `HH:MM:SS`, hours 00–23, minutes and seconds 00–59. |
| `is_valid_timestamp(Text) -> Bool` | Exactly `YYYY-MM-DDTHH:MM:SSZ` with a valid date and time, uppercase `T` and UTC marker `Z`. |
| `timestamp_before(Text, Text) -> Option<Bool>` | `None` if either timestamp is invalid. Otherwise `Some(true)` if the first instant precedes the second and `Some(false)` for equal or later instants. |

Use ASCII digits and the literal separators shown. No trimming, offsets, fractional seconds, leap seconds or conversion from local time. Text stays within 1,024 UTF-8 bytes. Date, time and timestamp checks reject other lengths before inspecting individual fields. Timestamp ordering compares two validated, fixed-width UTC values. Evaluation budgets and [handoff sensitivity](#checked-handoffs) apply to all six functions.

For [evidence expiry](guides/validation.md), supply the decision instant as a trusted fact. Use `match` to distinguish an invalid comparison or `recover(timestamp_before(checkedAt, expiresAt), false)` when either invalid value must stop the action. A syntactically valid timestamp provides no guarantee of origin or freshness.

**Migration.** The six names above are now reserved wherever the compiler requires declarations distinct from built-ins (`ST110`). Rename conflicting declarations and update callers before deploying. Record field names remain available. Incorrect argument counts or types fail at compile time (`ST120`). The existing call grammar and `stane "0.1"` contract edition are unchanged.

## 15. Diagnostics and conformance

### Executable preview

The [stdio language server](guides/editor.md) checks a full document using the same compiler as `stane diagnostics`. The CLI emits one-based Unicode scalar positions. LSP reports zero-based UTF-16 positions. An entry uses saved dependencies and checked locks. A library edit can be previewed against an open entry's verified graph in memory. Navigation covers top-level declarations and explicit public imports. A previous verified graph can supply suggestions during an incomplete edit. Suggestions confer no approval and checking never updates a lock or executes an agent.

The [troubleshooting guide](guides/README.md#when-a-run-stops) covers common diagnostics. In the typed program compiler `ST140–142` cover modules, locks and archives. Guard contracts, authority, [local borrowing](#local-borrowing) and sensitive fields use `ST170–191`. Runtime limits and assertions use `ST200–203`. Constraint definitions and uses have `ST210–211` and shared guards have `ST220–221`. Integer domain declarations and bounds use `ST230–231`. Checked handoffs use `ST340` for unsupported forms, `ST341` for sensitive flows and `ST342` for route mismatch.

### Proposed extended diagnostics

The following table describes a separate proposed exit-code scheme for the extended application language. Use the profile-specific codes above for today's CLI.

A diagnostic includes a stable family, phase, severity, original source location when available, safe explanation and a corrective action. Never include raw prompts, replies, credentials or sensitive field values by default. Sort static errors by phase, file, byte offset and code. Runtime stops at the first failed transition, preserving earlier receipts.

| Family | Meaning | Proposed exit |
| --- | --- | --- |
| ST100–102 | Encoding and source limits, grammar, edition | 2 |
| ST110–119 | Name, import, declaration or cycle | 2 |
| ST120–129 | Type, arity, control flow or mutability | 2 |
| ST130–139 | Undeclared effect or static budget | 2 |
| ST140 | Unused grant warning | 0 if otherwise valid |
| ST200–229 | Unsupported control, drift, authorisation or invalid approval | 3 |
| ST300–309 | Entry input or precondition failure | 4 |
| ST310–319 | Dynamic resource or time limit | 4 |
| ST320–329 | Reply schema, assertion or postcondition failure | 4 |
| ST330–349 | Known adapter failure or destination conflict | 4 |
| ST350–359 | Checked arithmetic or indexing failure | 4 |
| ST400 | User refusal or cancellation | 5 |
| ST500 | Unknown external outcome | 6 |

A pure implementation must cover §3 through §7 and the applicable parts of §14–15. A task implementation additionally needs typed effects, binding and full budget and recovery semantics. An implementation that cannot meet the effect rules must refuse protected execution. A syntax-only tool must say so explicitly.

Application fixtures define observable examples. A conforming runner must compare result or failure family, the ordered attempted actions and the absence of forbidden actions. A mock result never counts as a real approval or independent proof.

## 16. Compatibility and open decisions

The [preview compatibility policy](COMPATIBILITY.md) defines the tested source, diagnostic and host contracts. The [upgrade exercise](guides/upgrading.md) shows how to change a helper name while preserving the register, decision, reason and permitted destination. A source edition, compiler build and approved deployment revision identify different things.

### Migrating a contract

| Earlier contract draft | Preview |
| --- | --- |
| `stane "0.1"` with mandatory agents and a task | `stane "next"` can start with a pure function. |
| One Text input and one Text result | Named arguments, records, lists, booleans and signed integers. |
| `delegate Reviewer` then `ask(diff)` | `let reply = ask Reviewer<Text>(diff)` makes the recipient and type explicit. |
| Agent budgets, fixed text step sequence | Task budgets covering branches, loops and nested calls. |
| Special-purpose `publish` | A typed, independently bound operation such as `SaveReport`. The adapter enforces create-only semantics. |
| Static identity between published and returned binding | No general equality rule for arbitrary tools. The explicit value, approval and adapter determine what is sent. A dedicated publication constraint would need a separate proposal. |

The executable checker recognises the declaration profile and validates its header. A well-formed legacy contract is syntax-checked only. Both CLI commands `check` and `syntax` enforce the edition. The lower-level Rust `parse_syntax` may recognise a legacy contract without enforcing its version. Use `check_source` for edition validation. A well-formed source with an unsupported edition fails with `ST102`. Lexing or grammar errors can surface first.

Keep the original contract for review. Port preconditions, budgets, postconditions and denied effects individually. If a typed task cannot express a limit, the trusted host must enforce it before deployment. A header change alone cannot authorise execution.

Future proposals must settle general package distribution, unattended service policies, structured recovery, streaming, non-local inference bindings and portable verification evidence. None may be inferred from the current grammar. Language additions require a motivating program, static rules, dynamic rules, a negative test and a migration note.

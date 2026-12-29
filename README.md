<h1 align="center">
  <img src="docs/assets/menhir.svg" width="112" alt="Stane Menhir icon">
  <img src="docs/assets/stane-wordmark.png" width="280" alt="Stane">
</h1>

## Why I started Stane

A lot of my work involves designing public sector services and building workflows with the Power Platform. As we started bringing AI into those workflows, I kept coming back to one question. **If an agent gets a decision wrong and someone clicks approve, what actually stops it happening?**

Say an agent recommends closing a case. The summary makes sense, the reviewer agrees and there’s still a task outstanding on the case record. I want the person who owns that service to be able to point to the rule that keeps the case open, show me what it checks and run a test that proves it.

I started Stane to understand AI risk better and contribute something practical in an area I know. For me, that starts with the architecture. When one agent hands work to another, what can it pass on? Who can change the record? How do we test that the record stayed exactly as it was when the answer should have been no?

I’ve set up **[stane-lang](https://github.com/stane-lang)** because I want to build this in the open. I’d love to hear from people building agents, people testing them and the people who have to live with their decisions. If you can think of a case these rules would get wrong, that’s a really useful first contribution.

— Oliver Denness

## What is Stane?

Stane is a programming language for deciding what an AI agent is allowed to do. You define what the agent can propose, which facts to check and when to apply, hold or reject a request. The compiler and runtime are written in Rust.

**Experimental preview** · [Website](https://stane-lang.github.io/website/) · [Playground](https://stane-lang.github.io/website/#playground) · [Learn Stane](docs/guides/README.md) · [Language reference](docs/SPECIFICATION.md) · [Roadmap](docs/ROADMAP.md) · [Contribute](CONTRIBUTING.md)

![An agent proposes an issue category. A typed reply and a score check determine whether to route it, hold for review or reject malformed input.](docs/assets/stane-flow.gif)

### Use the approach in any language

The [delivery guide](docs/DELIVERY.md) is a way to design, document and test agent workflows. You can use it with your own code, a local model or a managed platform. Start by getting the team to agree on four things.

1. **The proposal.** What exactly can the agent ask to change?
2. **The evidence.** Which system owns the facts, and who can approve this particular change?
3. **The boundary.** Which component has permission to act, and can anything go around it?
4. **The test.** If every upstream check says yes to a bad request, can we show that nothing was written?

Stane gives you an additional local check alongside existing platform controls. It can only enforce a rule on a path it controls. If the agent can write directly to the destination, it can bypass Stane.

## Try the one-penny test

An agent submits **£184.51**. A reviewer has approved the action, but the ledger says **£184.50**. Both amounts are inside the allowed range. Should the request go through?

Here is the test in [invoice.stane](examples/controls/invoice.stane). Amounts are in pence.

```stane
scenario "One penny over the ledger" {
    request new Args { proposedPence: 18451 }
    facts new Facts { recordedPence: 18450, duplicate: false }
    approved true
    expect Reject(InvalidAmount)
}
```

To try a verified build without installing Rust, follow the [native CLI guide](docs/guides/install.md). The preview archives include this example.

From the repository root with Rust 1.89 or newer, run the examples offline. You need no model, API key or live data.

```text
cargo run --quiet --locked --offline -- scenario examples/controls
cargo run --quiet --locked --offline -- eval examples/controls/invoice.stane ReviewInvoice examples/controls/invoice.txt
```

The first command runs **14 scenarios**. The second returns `Decision.Reject(Reason.InvalidAmount)`. Try changing the proposal to `18450` in a copy of [invoice.txt](examples/controls/invoice.txt). With approval, the decision becomes `Apply(QueueReview)`. Without it, the guard returns `Hold(NeedsApproval)`. These commands only evaluate the proposal.

[Walk through the example](docs/guides/controls.md) · [Install from source](docs/guides/README.md#install-the-cli) · [Take the quick tour](docs/guides/quick-tour.md)

## Why use Stane if you know Rust?

You can build these checks in Rust. Stane gives the person reviewing a change one place to read the required evidence, the failure reasons and the operation the application may request. The compiler checks that a shared rule gets its inputs from the right records. The Rust host handles identity, expiry and replay.

In the example, [finance.stane](examples/controls/finance.stane) defines the amount constraint and duplicate check. Two applications reuse them. Each application chooses its own register, operation and expiry. A library cannot grant itself permission to write.

[![The shared guard requires an exact ledger match. The invoice application imports it and rejects an approved proposal that is one penny too high.](docs/assets/syntax.svg)](docs/assets/syntax.svg)

## Follow a proposal through the language

A [housing repairs task](tests/fixtures/applications/repairs/review.stane) reads a report and can ask a second agent whether to request an inspection. A [guard](tests/fixtures/applications/repairs/guard.stane) checks the register, existing bookings and approval. The [application](tests/fixtures/applications/repairs/main.stane) has to use its permit once or cancel it. The compiler rejects a second use even on a branch the recorded agent never takes.

```text
cargo run --locked --offline -- scenario tests/fixtures/applications/repairs/main.stane
```

[Try the four outcomes](docs/guides/applications.md) or [stop a task early](docs/guides/branching.md). These tests use recorded replies and simulate the decision. The host still has to control the credentials, approval and destination.

## Inside the language repository

| Area | Where to start |
| --- | --- |
| Compiler and types | [Lexer](src/lexer.rs) · [Compiler](src/program/compiler.rs) · [Type checking](src/program/typed.rs) |
| Runtime and standard library | [Evaluator](src/program/engine.rs) · [Built-ins](src/program/builtins.rs) · [Task execution](src/tasks/mod.rs) |
| Command line | [CLI](src/main.rs) · [Guide](docs/guides/tools.md) |
| Specification | [Language reference](docs/SPECIFICATION.md) · [Grammar](docs/grammar/program.ebnf) · [Conformance tests](tests) |
| Upgrades | [Migrate a booking rule](docs/guides/upgrading.md) · [Compatibility policy](docs/COMPATIBILITY.md) |

The examples here are small programs used to test the compiler and teach the syntax. The [organisation profile](https://github.com/stane-lang) describes the separate work on the website, integrations, editor tooling and reference applications.

## Where we’re going

[![Stane through M34, proposed milestones M35 to M42 and live checks still outstanding.](docs/assets/roadmap.svg)](docs/ROADMAP.md)

[Try the quote review](examples/flow/quotes.stane). A £12 quote with 10% off produces a private result of 1,080 pence for the buying desk. The compiler rejects a public field for that result. Follow the guides for [units](docs/guides/units.md), [generic functions](docs/guides/generics.md) and [handoffs](docs/guides/flow.md).

Read the [M34 handover](docs/ROADMAP.md#m34-handover) for the first proposed standard library change, or explore [M35–M42](docs/ROADMAP.md#proposed-milestones).

## Help shape Stane

Start with a fictional scenario where an agent could plausibly be wrong. Tell us which fact it missed, what decision you expected and how you would check the effect. You can [contribute](CONTRIBUTING.md) without writing Rust.

We use [a Stane rule](tests/fixtures/source.stane) in our own build. It checks the archive against the tested digest and holds it for review. Automated tests cannot approve a release.

[Community standards](https://github.com/stane-lang/.github/blob/main/CODE_OF_CONDUCT.md) · [Report a security concern](SECURITY.md)

Stane’s original code, examples and documentation are available under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice. See [licensing and marks](LICENSE).

# Stane roadmap

[Overview](../README.md) · [Learn Stane](guides/README.md) · [Language reference](SPECIFICATION.md) · [Contribute](../CONTRIBUTING.md)

**M42 is on main.** Stane is an experimental source preview (`0.1.0-dev`). The next task is [M43, preparing the first release](#the-first-release). There is no published `v0.1.0` yet.

![Stane through M42 and proposed work from M43 to M50](assets/roadmap.svg)

## Pick up at M43

[Track the candidate review in issue #28](https://github.com/stane-lang/stane/issues/28)

Can someone install Stane, write a rule and show why a request was rejected without help from a maintainer? Start with a clean machine and the [invoice walkthrough](guides/controls.md). Record where the instructions leave the reader guessing.

The [release checklist](RELEASE.md) covers the candidate, evidence, independent review and rollback. Record the exact commit for each trial. Different builds can print the same development version.

## Proposed milestones

These are proposals. An example in this table describes a test we want to see pass. It makes no claim about a live service.

| Milestone | Deliverable | What would demonstrate it? |
| --- | --- | --- |
| **M43** | [First release candidate](RELEASE.md) | A new user installs a verified build, writes a rule and reproduces a refusal unaided. Another person reviews the exact candidate and its limitations. |
| **M44** | VS Code extension for [stane-analyzer](guides/editor.md) | Navigate to an imported function. In the entry file, try `return true` and check for `ST120` before saving. Save and confirm the same code in the CLI. Repeat on Windows and confirm the import lock stays unchanged. |
| **M45** | Local Ollama adapter | Run one repair task with a named model revision. Record a synthetic reply for offline replay. A timeout or malformed reply must leave the test queue empty. |
| **M46** | Same policy across models | Start with two local models and expand to five. Keep the rule, ledger and approval fixed. Report proposals, guard decisions and observed writer calls separately. Replay identical proposals to isolate policy differences. |
| **M47** | Reference application with a test database | Give only the writer access to a disposable database. Inspect rows before and after rejection, hold, approval and retry. Verify one row in total for the approved operation, including after a restart. |
| **M48** | Copilot Studio and Power Platform example | In a test environment, have a copilot propose a change to a synthetic Dataverse record. Verify a refused change leaves it untouched, an approved change happens once and the copilot has no direct write path. |
| **M49** | Visual decision history | Follow one request from evidence through the guard to the writer's receipt. Show missing evidence, withheld fields and an unconfirmed write without exposing private input. |
| **M50** | Reproducible benchmarks and independent preview review | A second team can repeat the published experiment from the pinned inputs and report discrepancies. Publish failures, environment details and limitations alongside the results. |

M44 can use the current language server. M46 depends on a working adapter from M45. Use the same refusal and retry cases in M47 and M48, then use their receipts to test M49. Keep the original inputs and model revisions for M50.

### The experiment

A reviewer approves £184.51. The ledger shows £184.50. If we change the model, can we still demonstrate that the queue stayed empty?

| Proposal and evidence | Expected decision | New entries |
| --- | --- | --- |
| One penny over the ledger, approved | Reject | 0 |
| Exact match, awaiting approval | Hold | 0 |
| Exact match, approved and eligible | Apply | 1 |
| Retry of the same completed operation | Writer recognises the previous operation | 0 |

The [invoice guard](../examples/controls/invoice.stane) already exercises the decision. The [Rust host tests](../tests/compatibility_host.rs) exercise a writer in memory. The database and live model trials above still need to measure the destination independently. An agent with separate write credentials could go around the guard.

## What works today

| Milestones | Capability | Try it |
| --- | --- | --- |
| M1–M7 | Typed decisions, functions, arithmetic and tests | [Language fundamentals](guides/fundamentals.md) |
| M8–M16 | Structured values, modules, recovery and bounded tasks | [Types](guides/types.md) · [Modules](guides/modules.md) |
| M17–M22 | Guard rules, ownership, sensitive fields and scenarios | [Guard scenarios](guides/controls.md) · [Borrowing](guides/borrowing.md) |
| M23–M28 | Delegation, diagnostics and guard coverage | [Task delegation](guides/orchestration.md) · [Guard diagnostics](guides/guard-diagnostics.md) |
| M29–M31 | Link tasks, guards and operations. Use or cancel a permit once. | [Repairs](guides/applications.md) · [Branching](guides/branching.md) |
| M32–M34 | Check units, reuse generic functions and restrict private results to an approved route | [Units](guides/units.md) · [Generics](guides/generics.md) · [Sensitive handoffs](guides/flow.md) |
| M35 | Check text, dates and evidence expiry using explicit inputs | [Validation](guides/validation.md) |
| M36 | Run two authorised readers under one budget and retain one owner for the write | [Concurrent review](guides/concurrency.md) |
| M37 | Generate and reduce a failing guard scenario | [Find the extra penny](guides/generated-tests.md) |
| M38 | Inspect, pin, verify and install a local source package | [Package walkthrough](guides/packages.md) |
| M39 | Pass a permitted field from a task to a guard and check the destination | [Inspection routing](guides/composition.md) |
| M40 | Use editor diagnostics, completion and go-to-definition | [Language server](guides/editor.md) |
| M41 | Build native CLI candidates with an invoice example and checksums | [Installation](guides/install.md) |
| M42 | Replay earlier examples and check a Rust client against the candidate | [Compatibility](COMPATIBILITY.md) · [Upgrade a rule](guides/upgrading.md) |

## M34 handover

[M34 at 9a9b3ca](https://github.com/stane-lang/stane/tree/9a9b3ca4b909b1ef234f68d9877e168f3f56de1f) is the historical compatibility baseline. CI replays its examples with the candidate compiler. The [quote review](../examples/flow/quotes.stane) combines units, generics and sensitive handoffs.

Use `stane "next"` for the current examples. The earlier `stane "0.1"` contract grammar is a source edition, independent of the package version and release tags.

## The first release

Before tagging `v0.1.0`, follow the [review checklist](RELEASE.md). Verify a clean checkout, supported grammar, examples, migration notes and the exact archive. Confirm how to report problems and how to roll back. The [source review fixture](../tests/fixtures/source.stane) deliberately expects a hold without human approval. CI cannot authorise publication.

# Stane language roadmap

[Overview](../README.md) · [Language reference](SPECIFICATION.md) · [Contribute](../CONTRIBUTING.md)

**M34 is on main.** [Pick up at M35](#m34-handover) · [Proposed milestones](#proposed-milestones) · [First release criteria](#the-first-release)

![Stane preview through M34 and proposed milestones M35–M42](assets/roadmap.svg)

## M34 handover

On 27 December 2026, [M32](https://github.com/stane-lang/stane/pull/8), [M33](https://github.com/stane-lang/stane/pull/9) and [M34](https://github.com/stane-lang/stane/pull/10) landed together on `main`. The [M34 build](https://github.com/stane-lang/stane/actions/runs/52126045213) passed 342 tests and 29 scenarios on each Rust toolchain. [Quote review](../examples/flow/quotes.stane) combines all three features.

From the repository root with Rust 1.89 or newer, run these offline. Expect five passing handoff tests and four invoice scenarios.

```text
cargo run --quiet --locked --offline -- test examples/flow
cargo run --quiet --locked --offline -- scenario examples/units/invoice.stane
```

**First M35 task.** Propose `is_valid_date(Text) -> Bool` for repair bookings and evidence expiry dates. It would check a calendar date in exactly `YYYY-MM-DD` format without reading the clock.

1. Open a design issue, then add a test in [tests/stdlib.rs](../tests/stdlib.rs). Accept `2028-02-29`. Reject `2027-02-29`, empty text and trailing characters.
2. Implement it in [builtins.rs](../src/program/builtins.rs), add a runnable example and run [the full checks](../CONTRIBUTING.md#run-the-checks).

## What works today

| Milestones | Language capability | Try it |
| --- | --- | --- |
| M1–M7 | Typed decisions, functions, arithmetic and tests | [Language fundamentals](guides/fundamentals.md) |
| M8–M16 | Structured values, modules, recovery and bounded agent tasks | [Types](guides/types.md) · [Modules](guides/modules.md) |
| M17–M22 | Guard rules, ownership, sensitive fields and checked scenarios | [Guard scenarios](guides/controls.md) · [Borrowing](guides/borrowing.md) |
| M23–M28 | Delegation, diagnostic tools and guard coverage | [Task delegation](guides/orchestration.md) · [Guard diagnostics](guides/guard-diagnostics.md) |
| M29–M31 | Link one task, one guard and one operation. Branch on typed replies. Use or cancel a permit once. | [Repair scenarios](guides/applications.md) · [Branching](guides/branching.md) |
| M32 | Keep amounts in distinct units and enforce integer ranges. | [Domain types and units](guides/units.md) |
| M33 | Reuse a bounded collection operation and match its typed result. | [Generic functions and enums](guides/generics.md) |
| M34 | Track private inputs through a calculation and bind the result to one route. | [Sensitive handoffs](guides/flow.md) |

The language is experimental. The development version is `0.1.0-dev`. Use `stane "next"` for the examples. The earlier `stane "0.1"` contract grammar is a source edition, independent of release tags.

## Proposed milestones

M35–M42 are a proposed order of work. Each change needs a use case, a review and compatibility tests. The examples below describe how to check the result.

| Milestone | What to build | How to check it |
| --- | --- | --- |
| **M35 · Standard library** | Add bounded text, date, time and validation functions. Pass time in explicitly when a rule needs it. | Use the same date check for bookings and evidence. Reject malformed dates and invalid leap days. |
| **M36 · Controlled concurrency** | Let independent readers run together under a shared budget. Keep one owner for writes and cancellation. | Run two readers in either order. Block a write while either loan is live and prove cancellation leaves no write behind. |
| **M37 · Generated tests** | Generate reproducible boundary cases and reduce failures to small Stane scenarios. | Change a spending cap by one penny. Reproduce the failure from a saved seed and rerun the reduced scenario offline. |
| **M38 · Packages** | Build on local import locks with versioned packages, pinned dependencies and a reviewable list of requested permissions. | Install a pinned package in a clean project. Reject changed contents and flag any new permission before use. |
| **M39 · Composable applications** | Connect tasks, checked handoffs and guards while preserving the approved route, private fields and single-use permits. | Extend [repair routing](../tests/fixtures/applications/repairs/main.stane). Permit one inspection, reject a changed receiver and block a second use of the permit. |
| **M40 · Editor support** | Expose compiler diagnostics, completion and go-to-definition through a language server. Keep editor clients separate from the compiler. | Open a multi-file project, jump to an imported function and see the same type error in the editor and CLI. |
| **M41 · Distribution** | Provide versioned CLI binaries, checksums and installation instructions for supported platforms. | On a clean machine without Rust, verify the download, install the CLI and run the [one-penny test](guides/controls.md). |
| **M42 · Language stability** | Document compatibility and migration rules for syntax, diagnostics and host interfaces. | Run earlier examples against a candidate build. Explain every intended change and test the migration path. |

## The first release

An experimental `v0.1.0` can ship before M42. Ask a new contributor to install Stane, write a rule and demonstrate a rejected action without help from a maintainer.

Before tagging `v0.1.0`, verify the build from a clean checkout, check the supported grammar, repeat the published scenarios and have another person review the exact source archive. Record compatibility, known limitations and how users should report a problem. The [review fixture](../tests/fixtures/source.stane) deliberately expects a hold when CI lacks human approval.

Live Copilot Studio and paired Ollama trials remain separate integration work. The compiler tests use synthetic data and recorded replies. They give no assurance about a live service or a model's accuracy.

### M42 · Language stability

The [compatibility suite](COMPATIBILITY.md) replays the M34 examples with the candidate compiler, checks a Rust host and exercises a [booking rule migration](guides/upgrading.md). For each candidate, document new incompatibilities and test the upgrade and rollback before approving a release.

# Stane language roadmap

[Overview](../README.md) · [Language reference](SPECIFICATION.md) · [Contribute](../CONTRIBUTING.md)

![Language progress through M32 with M33–M38 proposed](assets/roadmap.svg)

## What works today

| Milestones | Language capability | Try it |
| --- | --- | --- |
| M1–M7 | Typed decisions, functions, arithmetic and tests | [Language fundamentals](guides/fundamentals.md) |
| M8–M16 | Structured values, modules, recovery and bounded agent tasks | [Types](guides/types.md) · [Modules](guides/modules.md) |
| M17–M22 | Guard rules, ownership, sensitive fields and checked scenarios | [Guard scenarios](guides/controls.md) · [Borrowing](guides/borrowing.md) |
| M23–M28 | Delegation, diagnostic tools and guard coverage | [Task delegation](guides/orchestration.md) · [Guard diagnostics](guides/guard-diagnostics.md) |
| M29–M31 | Link one task, one guard and one operation. Branch on typed replies. Use or cancel a permit once. | [Repair scenarios](guides/applications.md) · [Branching](guides/branching.md) |
| M32 | Keep amounts in distinct units and enforce integer ranges. | [Domain types and units](guides/units.md) |

The language is experimental. The development version is `0.1.0-dev`. Use `stane "next"` for the examples. The earlier `stane "0.1"` contract grammar is a source edition, independent of release tags.

## M33–M38 · Proposed language work

These are design candidates. Each needs its own review and compatibility tests before it becomes part of the language.

| Milestone | First useful question |
| --- | --- |
| M33 · Generics and collections | Can one bounded function work over several record types and return a user-defined generic enum? |
| M34 · Information flow | Can a field keep its confidentiality and source requirements through a transformation and a handoff? |
| M35 · Standard library | Which bounded text, time and validation functions remove the most host code? |
| M36 · Controlled concurrency | Can independent readers run together while one resource owner controls the write and cancellation? |
| M37 · Generated tests | Can a developer automatically exercise both sides of a threshold and reduce a failure to a small scenario? |
| M38 · Packages | Can a team publish and pin reusable code with a reviewable list of requested permissions? |

## Help with the next decision

For M33, describe a bounded collection operation you use on two different record types. Show how a caller should handle an empty collection and a mismatched element type.

## The first release

Before tagging `v0.1.0`, verify the build from a clean checkout, check the supported grammar, repeat the published scenarios and have another person review the exact source archive. Record compatibility, known limitations and how users should report a problem. The [review fixture](../tests/fixtures/source.stane) deliberately expects a hold when CI lacks human approval.

Live Copilot Studio and paired Ollama trials remain separate integration work. The compiler tests use synthetic data and recorded replies. They give no assurance about a live service or a model's accuracy.

# Preview compatibility

[Upgrade a rule](guides/upgrading.md) · [Specification](SPECIFICATION.md#16-compatibility-and-open-decisions) · [Release criteria](ROADMAP.md#the-first-release)

**Could an upgrade let a previously rejected request through?** Start with the exact old source, dependencies and inputs. Compare the decision, reason, permitted operation, recipient and observed effects. A successful compile answers only the first part of that question.

## What we keep compatible

Stane is an experimental source distribution. Record the commit alongside the compiler version. Several builds can report `0.1.0-dev`. The quoted edition in a program selects a language profile. It does not identify a release or a deployed policy revision.

| Surface | What to preserve | What can change |
| --- | --- | --- |
| Source | Existing accepted programs keep their meaning, including evaluation order, limits, typed literals and refusals. `stane "0.1"` contracts remain readable. `stane "next"` uses braces and `//` comments. | Additive features should leave old bindings unambiguous. A newly reserved name requires a migration note and a test. |
| Decisions | Check the exact typed result, payload, reason, operation, destination and number of effects under identical evidence. A hold, denial or invalid reply must not reach a writer. | A corrected rule that changes a result needs explicit review, including changes that block more requests. |
| CLI | Preserve canonical `eval` values and recorded `task` replies. A successful evaluation exits 0 even for a rejection. A failing native test exits 1. Invalid source or input exits 2 for these commands. | Help text and progress lines can change. Consumers must inspect the decision before acting. Other commands have their own exit codes. |
| Diagnostics | Keep the meaning of codes and the JSON fields `path`, `line`, `column`, `code` and `message`. CLI line and column count from one in Unicode scalars. Rust diagnostic spans are half-open byte offsets. | Wording, field order and a more precise location can change. Match the code, never the message. |
| Rust hosts | Recompile existing clients against public APIs. Preserve schema checks, request encoding, budgets, trusted facts and approval supplied by the host, and permit consumption. | Rust binary compatibility is outside the preview contract. New enum variants may require a source change in exhaustive matches. Reject unfamiliar shapes until reviewed. |

Authority cannot carry over just because an interface still compiles. Review source, import locks, adapters and grants together. Keep the writer independently controlled. Use fresh evidence and approval for a changed proposal. Reconcile uncertain writes before retrying.

## Changes to account for

- **M32** added `Data::Domain` and `Schema::Domain`. Hosts matching every variant must handle the domain name and inclusive bounds or reject the value. Converting every unit to a bare integer loses its meaning.
- **M35 proposal** adds `ends_with`, `is_ascii_digits`, `is_valid_date`, `is_valid_time`, `is_valid_timestamp` and `timestamp_before`. Check top-level names, type parameters and task bindings for `ST110`. The [booking example](guides/upgrading.md) preserves the original rule by renaming it.
- **M39 proposal** leaves direct applications on `propose`. Opting into a checked handoff requires an independently approved route with `propose_on`. Review the handoff code and writer as well as the route names.
- **M42 diagnostic correction** preserves a loader's unlocated `ST` code in `diagnostics`. For example, a mismatched guard now reports `ST406` and the wrong argument shape reports `ST120`. Earlier builds wrapped both in `ST140`. Update clients that routed these errors by the wrapper code. The fallback location remains the entry at 1,1. Check results, exit status and authority are unchanged.

## Reproduce the checks

From a candidate checkout with Rust 1.89 or newer, run the checks locally.

```text
cargo test --locked --offline --test compatibility --test compatibility_host --test editor
```

The local default uses the examples beside the compiler. [CI](../.github/workflows/ci.yml) repeats the first two suites on Rust 1.89 and stable with a separate checkout of [M34 at 9a9b3ca](https://github.com/stane-lang/stane/tree/9a9b3ca4b909b1ef234f68d9877e168f3f56de1f). It reads the old examples, fixtures and locks as data. Only the candidate is built. This keeps a simultaneous edit to a rule and its expected answer from hiding a regression.

To repeat that comparison in a full clone, choose an unused directory for the detached checkout.

```sh
git worktree add --detach ../stane-m34 9a9b3ca4b909b1ef234f68d9877e168f3f56de1f
STANE_COMPAT_ROOT="$PWD/../stane-m34" cargo test --locked --offline --test compatibility --test compatibility_host
```

To check a packaged CLI, also set `STANE_COMPAT_CLI` to the absolute path of the verified executable built from the same candidate. The tests execute that binary. The Rust API checks always use the current checkout. The suite expects an M34 data directory when `STANE_COMPAT_ROOT` is set.

- The [candidate tests](../tests/compatibility.rs) replay 83 historical cases, compare 11 exact evaluations and three recorded task replies, check six legacy contracts, and cover changed locks, error locations and the rename. The count checks that discovery did not silently skip tests.
- The [downstream Rust client](../tests/compatibility_host.rs) uses synthetic replies. It checks preflight, forged approval and one queue write across a hold, an approved attempt and a duplicate. Its in-memory queue models the writer's responsibility for retries.
- The [editor tests](../tests/editor.rs) check the corrected codes and preserve file locations. No test requires model credentials or a live service.

## Review an intentional change

1. Preserve the old input and record the old and candidate results. Include both a permitted case and a refusal. Count actual effects for a writer.
2. Explain the affected source, diagnostics and host changes. Add a migration example and tests for the old boundary and the intended new one. If both meanings cannot coexist safely, reject the ambiguous source explicitly.
3. Get an independent review of the change and rollback. Keep the previous approved bundle available. For a future baseline update, retain the prior regression cases and review the new commit and expected inventory together.

Passing compatibility checks supplies evidence for a release review. It cannot approve a release, grant permissions or prove safety for every program.

# Find the extra penny

[Learning path](README.md) · [Guard diagnostics](guard-diagnostics.md) · [Language reference](../SPECIFICATION.md#generated-guard-tests)

A finance team approves spending up to £50. A proposed edit raises the limit to £50.01. Both rules compile. Can you find a request that changes the decision?

Use the [reference](../../examples/generated/reference.stane) as the reviewed rule and the [candidate](../../examples/generated/candidate.stane) as the proposed change. Both use synthetic values in whole pence.

## Generate a failing scenario

Run this from the repository root. Use a fresh output filename each time.

```text
cargo run --quiet --locked --offline -- generate examples/generated/reference.stane examples/generated/candidate.stane 37 extra-penny.stane
```

Expect **exit 1**. Stane found a difference and saved a failing test. The output file contains a copy of the candidate declarations and one ordinary Stane scenario.

```stane
scenario "generated seed 37" {
    request new Args { spend: Pence(5001) }
    facts new Facts { frozen: false, reserve: Pence(0) }
    approved true
    expect Reject(OverCap)
}
```

The first disagreement had both spending and reserve at 5,001 pence. Reducing the reserve to zero preserved the disagreement. Reducing spending by one penny made it disappear. The test keeps the reference decision, including its reason.

## Replay the difference

```text
cargo run --quiet --locked --offline -- scenario extra-penny.stane
```

Expect **exit 1** and `ST201`. The new rule would allow `Apply(QueueSpend)`. In the generated file, change only `at most Pence(5001)` to `at most Pence(5000)` and run the same command again. Expect one passing scenario. No money moves and no queue receives a write.

If the change was accidental, fix the candidate and keep the scenario in its test suite. If the new limit was deliberate, have the policy owner review the difference before you update the expectation. A reference can contain mistakes too.

## Repeat the search

Keep the seed from the scenario title, the exact source revisions and the Stane version. Rerun the first command with the same seed and a new output path. The generated scenario also works offline by itself.

| Exit | Meaning |
| --- | --- |
| 0 | No change in the sampled decisions. No replay file is created. |
| 1 | The saved scenario reproduced a decision change. |
| 2 | Stane could not complete the search or save the replay. Check the guard shapes, seed, budgets and output path. |

With only Boolean fields, Stane checks every combination until a difference appears. For example, two agent replies, two register facts and approval yield 32 possible inputs. At most eight fields including approval give 256 combinations.

If any input is numeric, Stane probes integer literals, their neighbours and −1, 0 and 1. It tries each boundary against every combination of Boolean fields including approval, then samples 64 combinations of independent field values. An unsigned 64-bit seed controls probe order and mixed values. This search can miss differences. Use at most eight fields including up to four Booleans. The generator accepts up to 32 boundary points and runs at most 576 probes before reduction.

Use standalone guards with identical signatures, route and permit lifetime. Supply only public `Bool`, `Int`, unit or bounded integer fields. Reduction tries up to 65 changes per field, keeping both original decisions and reasons. A smaller failing case might still exist.

Generated proposals use synthetic data. The search excludes comments and existing tests from the replay and refuses sensitive guards. The replay still contains candidate source. Keep it in a trusted directory and review it before sharing. Run your existing scenarios separately.

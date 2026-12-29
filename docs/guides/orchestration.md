# Give a child task one part of a quote

[Learning path](README.md) · [Parallel readers](concurrency.md) · [Complete example](../../examples/tasks/children.stane) · [Rust tests](../../tests/children.rs)

An agent reads an equipment quote. A second agent should see the amount in pence. A third needs just the answer to one question. Was the amount within the limit?

Give the amount check a name, a recipient and a budget. The parent keeps the original request and decides what to forward. All data in this exercise is synthetic.

## 1. Run the recorded conversation

Use Rust 1.89 or newer from the repository root. These commands work offline.

```text
cargo run --quiet --locked --offline -- check examples/tasks/children.stane
cargo run --quiet --locked --offline -- task examples/tasks/children.stane
cargo test --locked --offline --test children --test tasks
```

The second command should print `Decision.Review`. This is a recommendation for a human reviewer. The example creates no queue entry and contacts no model. The final command also tests failures using Rust adapters that record which calls actually happened.

## 2. Follow the information

| Recipient | Input | Reply |
| --- | --- | --- |
| `Reader` | The synthetic quote request | A proposal with amount `18450` and the note `"Office B"` |
| `Checker` | `18450` | `new Finding { withinLimit: true }` |
| `Reporter` | `new Finding { withinLimit: true }` | `true` |

The parent checks that the amount is positive and at most £500. It uses a pure function to select the one field the child needs.

```stane
fn minimise(p: Proposal) -> Int { return p.amountPence }
```

A child has its own parameter, permissions, budget and result type. It has no access to its parent's other local names. Here `Verify` may ask only `Checker`, once.

```stane
child Verify(amount: Int) -> Finding {
    allow { Checker.ask }
    budget { calls 1 input 128 output 128 }
    let result = ask Checker<Finding>(amount)
    return checked(result)
}
```

The parent names the child in `allow` and checks its result before contacting the final agent.

```stane
task Decide(issue: Text) -> Decision {
    allow { Reader.ask, Verify.delegate, Reporter.ask }
    budget { calls 3 input 512 output 512 }
    let proposal = ask Reader<Proposal>(issue)
    assert reasonable(proposal)
    let finding = delegate Verify<Finding>(minimise(proposal))
    assert verified(finding)
    let ready = ask Reporter<Bool>(finding)
    return route(ready)
}
```

`Verify<Finding>` states the required result. `minimise(proposal)` supplies the required input. If the latest value already has the right type, pass its name directly. Review this choice carefully. Passing a record discloses its complete contents to the child. A projection can reduce the information sent, but Stane cannot determine what a recipient should know.

Declare each child before its caller. A child can delegate to an earlier child. Each belongs to exactly one caller and appears in one delegation. A file permits up to 16 child declarations and one root `task`. The compiler rejects cycles, unused declarations and attempts to use a child twice. The root mock lists replies to actual agent calls in execution order. There is no separate mock reply for `Verify`.

A child can also choose between bounded branches. [Stop a software release](branching.md) when a child reports failed checks. The parent handles the typed result and retains control of the proposal.

## 3. Check the budget

The root has three calls and 512 bytes in each direction. `Reader` spends one call and the bytes sent and received. Before entering `Verify`, Stane sets aside its full one call, 128 input bytes and 128 output bytes from the remainder. The child sends five bytes for `18450`. The other 123 input bytes stay reserved. Only the parent's remaining allowance is available to `Reporter`.

Each additional child draws from its immediate parent in the same way. The compiler checks call totals including reservations. The runner checks the remaining byte allowances before delegation and charges actual agent messages inside each budget. Pure function calls share one evaluator across the whole run.

In a copy of [children.stane](../../examples/tasks/children.stane), try one change at a time. Run `stane task` with the copy's path.

| Change | Expected behaviour |
| --- | --- |
| Change the root to `calls 2` | `ST130` before dispatch. The three calls cannot fit. |
| Change the root to `output 128` | `ST310` after `Reader`. Less than 128 bytes remain for `Verify`. |
| Change the child to `input 4` | `ST310` before `Checker`. The amount needs five bytes. |
| Replace `minimise(proposal)` with `proposal` | `ST120`. A complete proposal cannot satisfy an integer parameter. |
| Change `withinLimit: true` to `withinLimit: false` | `ST320`. The parent stops before `Reporter`. |
| Change `Reporter => true` to `Reporter => false` | `Decision.Hold` after all three calls. |

## 4. Give the host one attempt

A trusted Rust host can use the input owner for a logical run. The following fragment assumes the host has compiled `task` and supplied its own `adapter` and trusted register.

```rust
let mut owner = task.input_owner();
owner.set(br#""Review the office equipment quote""#)?;
let result = owner.run_checked(&mut adapter, || register.is_current(version));
if owner.unresolved() {
    // Preserve the attempt and reconcile it with the provider.
}
```

The host supplies the version check. Include any deadline or revocation checks it needs. Stane polls the check at handoffs, immediately before and after each call, and before returning. A failed check closes all current views. Call `begin_change()` when the input changes or `cancel()` to close the owner permanently. An in-flight request may still reach its recipient. The runner discards its reply if it observes withdrawal.

`unresolved()` is true during dispatch and stays true after a lost reply, stream overflow or withdrawal during dispatch. A completed, malformed reply fails validation. A failed or successful attempt consumes this owner's one run. Setting the input again cannot restore the attempt. There is no automatic retry. The host must reconcile uncertain work before authorising a new run.

The owner lives in one process. The host must control new owners, record attempts across restarts, check identities and enforce timeouts. Neither child nor parent receives tool credentials or approval through the task language. For a write, a separately authorised host must submit a fresh proposal to a protected writer. Check the proposal against independent facts. A perfectly formed reply can still be wrong.

## 5. Check an approval across local processes

Suppose the purchasing team calls a quote `PO-42` and finance calls it `BILL-42`. Both names refer to version 7 of `INV-42`. The [synthetic invoice profile](../../src/tasks/authority.rs) gives both names the same attempt slot. It also checks that an independent reviewer approved exactly 18,450p for that version.

Run the [process tests](../../tests/epochs.rs) from the repository root.

```text
cargo test --locked --offline --test epochs
```

These tests launch another copy of the Rust test executable. One test changes the register while a child is answering. Another withdraws approval. Both discard the answer with `ST331`. When a second process has already used a different alias for the same version, the original process receives `ST332` before its first agent call.

### Read the operator files

The exercise creates a trusted directory with two files and an `attempts` subdirectory. The register publisher writes `register`. The first line names its revision. Each subsequent line gives a canonical target, version, price in pence and any alternative names.

```text
revision 3
INV-42 7 18450 PO-42 BILL-42
INV-43 1 900 PO-43
```

An independent reviewer writes `approval`. This example uses a deliberately expired Unix timestamp. The tests generate a fresh expiry.

```text
approve 5 3 ReviewQuote QueueReview INV-42 7 18450 1
```

Here `5` is the approval revision and `3` is the reviewed register revision. The approval binds the task name, operation, canonical target, version, amount and expiry. Either operator can withdraw consent by replacing their file. Publish complete files by atomic replacement and advance revisions on every change. Reusing an earlier snapshot between checks could hide a withdrawal.

### Pass the exact proposal to the writer

The [test task](../../tests/epochs.rs) uses `ReviewQuote(Quote) -> Decision`. Its input has three fields, `target`, `version` and `proposedPence`. It can return `Decision.Hold` or `Decision.Review(quote)`. A changed target, version or amount fails with `ST320`. The trusted host supplies the reviewed program, adapter and directory in this fragment.

```rust
use stane::tasks::authority::Review;

let review = Review::open(directory, "PO-42", 7, 18450)?;
if let Some(proposal) = review.run(&task, &mut adapter)? {
    let (target, version, args) = proposal.guard_input()?;
    // Submit that exact tuple through the protected writer.
}
```

`Review::run` creates a single empty marker for the canonical target and version before dispatch. A crash or lost reply leaves the marker in place. The runner stores no request body or reply in this directory. The operator files themselves contain identifiers and amounts. Use opaque IDs and synthetic data.

The host rechecks the pinned files and expiry through `run_checked` and again when obtaining guard arguments. These checks depend on a trusted clock, independent publishers and local storage with exclusive file creation. Keep the agent away from the directory and require all participating hosts to use this path. A privileged operator could remove a marker or restore an old file. Changes can also occur after the last check. The protected writer must enforce current authority at commit time.

# Mark a field or enforce a check

A booking assistant needs to know whether a form is complete. The integration team wants to omit the contact address from its logs. A separate instrument service needs just one answer about a number. These are different jobs.

## 1. Tell a downstream tool which fields need care

[Form](../../examples/guards/label.stane) is an ordinary typed record. Mark the field where you declare it.

```stane
type Form { reference: Text, sensitive contact: Text }
```

Run these commands from the repository root with Rust 1.89 or newer.

```sh
cargo build --locked --offline
target/debug/stane test examples/guards
target/debug/stane inspect --sensitive examples/guards/label.stane
```

The last command prints one machine-readable entry.

```json
[{"record":"Form","field":"contact","sensitive":true,"handling":"label"}]
```

A Rust host can read `program.sensitive_fields()`. Before producing a log entry it should keep only reviewed fields and drop marked values.

**The ordinary marker is metadata.** Functions still read and return labelled fields. A value copied into a new field does not inherit its label. Mark the output explicitly and check every consumer. The CLI can print ordinary results. Keep real sensitive values out of shell arguments, test files and examples.

To check a private input through a calculation, use a [checked handoff](flow.md). Stane then rejects a derived result in an unmarked output field. The host must authenticate the source and receiver.

## 2. Read a guard aloud

Open [close.stane](../../examples/guards/close.stane). Read `require outstandingTasks is 0 else Hold(UnfinishedWork)` as a condition and its consequence. The field belongs to the trusted record. A unique field can be used by name. If the request and register both have `reference`, write `request.reference is evidence.reference`.

| Write this | It means |
| --- | --- |
| `is` or `is not` | Equal or different |
| `is at least` or `is at most` | Include the boundary |
| `is above` or `is below` | Exclude the boundary |
| `and`, `or`, `not` | Combine or negate conditions |
| `satisfies` | Check an integer against a named constraint |

The old operators still compile. Use parentheses to group a complex condition. For example, `not (cleared or reviewed)` requires both flags to be false.

The [invoice diagram](../assets/syntax.svg) shows how `proposedPence satisfies InvoiceAmount` checks both a range and an exact match with the ledger. [Run the scenarios](controls.md) to see why a one-penny difference stops an approved proposal.

Now open [invoice.stane](../../examples/guards/invoice.stane). Two views borrow one validation. Delete `release review` in a scratch copy and run `stane check` on it. The compiler refuses the write. Restore it and repeat the `perform` line. The second use fails too. At runtime a separate process holding a read loan can also block a write. No real invoice is changed in this lab.

## 3. Keep a reading out of stored records

[Screen](../../examples/guards/screen.stane) uses synthetic instrument units. Its range has no clinical meaning.

```stane
type Args { requested: Bool }
type Facts { active: Bool, sensitive reading: Int }
enum Reason { Inactive, NeedsApproval, OutsideRange }

guard Screen(request: Args) {
    facts evidence: Facts from Monitor
    require active and requested else Reject(Inactive)
    hold if not approved { reason NeedsApproval }

    check reading within 100000000 to 200000000 once
        for "Check the instrument before queuing a review"
        else Hold(OutsideRange)

    permit QueueReview on localQueue once expires 60s
    audit DecisionRecord
}
```

The compiler requires a purpose, fixed bounds, a failure reason and one expiring write. In this form `reading` is absent from the request and register JSON. In a scenario for this guard, put `passed true` or `passed false` after `approved true` or `approved false` to simulate the check. The live writer rejects a caller who supplies either `reading` or `passed`.

```sh
target/debug/stane inspect --sensitive examples/guards/screen.stane
target/debug/stane check examples/guards/screen.stane
```

This time the handling is `single-check`. The isolated exercise runs the writer, gateway and caller under separate Linux accounts.

| The question | What a reviewer can establish |
| --- | --- |
| Which rule ran? | The operator can inspect the private source, purpose, bounds and revision. The caller receives only a status. |
| Did the request pass? | A committed effect has one bound check. A hold can also arise from another condition. |
| What was the number? | The writer does not keep it. The source may still have it. A narrow range or other knowledge can reveal information. |
| Can the reviewer recalculate it? | Only if an independent source can provide the original. Choose a different evidence design when recalculation is required. |

The writer claims the request before reading the number through a dedicated pipe. A second attempt for that request stops before reading another value. Treat the result and request identifiers as sensitive too.

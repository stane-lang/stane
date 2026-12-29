# Upgrade a booking rule without opening extra dates

[Learning path](README.md) · [Before](../../tests/fixtures/compatibility/booking.stane) · [After](../../examples/migration/booking.stane) · [Compatibility policy](../COMPATIBILITY.md)

A repair team has an opening on 4 January. A reviewer approves a visit for 5 January. Both dates exist on the calendar. Only one is available.

The older program calls its helper `is_valid_date`. The proposed standard library uses that name for checking calendar dates. On a build with the new function, the old declaration produces `ST110`. On an earlier build it still works. You can migrate before upgrading.

## 1. Check the old rule

From a source checkout, run the CLI on the original example. Replace `stane` with `cargo run --quiet --locked --offline --` if needed.

```text
stane check tests/fixtures/compatibility/booking.stane
```

If you see `ST110`, check which name was reserved. Avoid changing the decision simply to make it compile.

## 2. Rename the declaration and the call together

In the [updated example](../../examples/migration/booking.stane), `matches_slot` still compares the requested day with the trusted register.

```stane
fn matches_slot(day: Text, available: Text) -> Bool {
    return nonempty(day) and day is available
}
```

The guard still requires `matches_slot(requestedDay, availableDay)` before checking approval. Using only a calendar check would admit 5 January. Keep the original guard, register, queue, operation and 60-second expiry.

## 3. Prove the outcomes

```text
stane check examples/migration/booking.stane
stane scenario examples/migration/booking.stane
```

| Requested | Register | Approved | Expected |
| --- | --- | --- | --- |
| 5 January | 4 January | Yes | `Reject(Unavailable)` |
| 4 January | 4 January | No | `Hold(NeedsApproval)` |
| 4 January | 4 January | Yes | `Apply(BookVisit)` |

All three scenarios should pass. They simulate decisions and make no bookings. In a scratch copy, replace the helper body with `return nonempty(day)` and rerun the scenarios. The first case must fail. Restore the comparison before continuing.

## 4. Upgrade a real project

1. Save the reviewed compiler revision, source, locks, policies and host configuration together. Run your old scenarios with both builds using invented inputs and recorded replies.
2. Compare the exact reasons and write counts. If an import changed, inspect the differences before renewing its lock with `stane lock ENTRY`. Rebuild the Rust host and check bindings and budgets.
3. Review changed permissions and source revisions independently. Keep live writes disabled until the writer has checked current evidence, caller and approval.
4. If behaviour differs unexpectedly, stop submissions and reconcile any outstanding writes. Restore the previous reviewed bundle, recheck that it is still authorised and rerun the refusal cases. Never replay old permits or restore a spent grant.

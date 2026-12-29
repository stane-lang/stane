# Find a missing guard scenario

[Learning path](README.md) · [Write a guard](controls.md) · [Generate boundary tests](generated-tests.md)

An invoice test can pass while a missing approval still goes untested. With the [CLI installed](README.md#install-the-cli), start in the repository root and check the [invoice application](../../examples/controls/invoice.stane).

```text
stane lint examples/controls/invoice.stane
stane coverage examples/controls/invoice.stane
```

`lint` reads the guard and scenario expectations without running the program. `coverage` runs the scenarios and counts the exact decisions they verify. The invoice has four outcomes. Two come from [finance.stane](../../examples/controls/finance.stane), one holds the invoice for approval and one proposes a queue operation. No command here contacts a live register or submits an invoice.

## Try a gap and a wrong answer

Copy `examples/controls` to a scratch directory named `practice`, including the lock files. Remove the whole scenario called “The amount matches but approval is missing” from `practice/invoice.stane`.

```text
stane lint practice/invoice.stane
stane coverage practice/invoice.stane
```

Look for `STW03` at the rule that returns `Hold(NeedsApproval)`. The remaining scenarios can all pass while that outcome has zero coverage.

Restore the scenario. Change only its `approved false` to `approved true`. The expectation still names `Hold(NeedsApproval)`, so the static warning disappears. Run coverage again. The guard proposes `Apply(QueueReview)` and the scenario fails. A failed scenario earns no coverage for either decision. Restore `approved false` and check that all four outcomes now have a passing scenario.

## Read the warnings

| Code | What to review |
| --- | --- |
| `STW01` | A trusted field has no detected read. Check the field name, imported checks and evidence aliases. Supplying the field in a fixture alone never counts. |
| `STW02` | No check uses the declared reason as an outcome. Check the spelling or remove the unused case. |
| `STW03` | An exact outcome lacks a scenario. `Hold(Review)` and `Reject(Review)` need separate expectations. Check the permitted operation too. |
| `STW04` | An earlier check shadows a later one. Compare both locations. A hold can hide a rejection because the first failed requirement wins. |
| `STW05` | Requirements conflict. Look for disjoint integer limits on the same field or opposing conditions. |

The analysis follows direct field reads, loans, imported checks, `must equal` and [one-time screening](guards.md). It recognises simple comparisons and named ranges. Complex helper logic can escape detection. Each distinct outcome appears once, at the first rule that emits it. Several rules with the same outcome need separate test cases if you want to exercise each path.

For a team check, use `stane lint --deny-warnings examples/controls/invoice.stane` to make warnings fail CI. Keep cross-entry action audits separate. Use synthetic fixtures and neutral scenario titles. Paths, identifiers and decision labels appear in reports.

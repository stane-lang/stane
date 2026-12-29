# Route a housing repair through two agents and a guard

[Learning path](README.md) · [Agent tasks](orchestration.md) · [Guard scenarios](controls.md) · [Language specification](../SPECIFICATION.md)

A kitchen cupboard door has come loose again. Could a housing team ask two agents whether to queue an inspection, while keeping the decision to approve a visit with a person?

Try this with an invented repair. You will change the agents' replies, withdraw a permit and see the compiler refuse a second use. The examples replay recorded replies and simulate the queue. No model, tenant or live repair record is needed.

## 1. Run the application

With the [CLI installed](README.md#install-the-cli), start at the repository root.

```text
stane check tests/fixtures/applications/repairs/main.stane
stane task tests/fixtures/applications/repairs/review.stane
stane scenario tests/fixtures/applications/repairs/main.stane
```

The first command checks how the files fit together. The second replays the agent task. Look for `requested: true`. The third tests four situations using the same proposal. All four should pass, including the two refusals.

| What the repairs team knows | Expected outcome |
| --- | --- |
| Open repair, no visit queued, approval given | `Apply(QueueInspection)` |
| Open repair, no visit queued, approval missing | `Hold(NeedsApproval)` |
| Repair already closed, even with approval | `Reject(ClosedRepair)` |
| Visit already queued, even with approval | `Reject(DuplicateVisit)` |

## 2. Follow one proposal

1. In [review.stane](../../tests/fixtures/applications/repairs/review.stane), `Reader` extracts a room and fault. A pure function checks that both fields contain text. Only then can the task spend its second call on `Checker`. Both branches return the same type, `Args`.
2. In [guard.stane](../../tests/fixtures/applications/repairs/guard.stane), `CheckInspection` reads the repair status and existing bookings from `RepairsRegister`. It checks them in order before considering approval. In a live host the team must control the register and the approval source.
3. In [main.stane](../../tests/fixtures/applications/repairs/main.stane), `RouteRepair` joins those files. Its only allowed action is `QueueInspection`. A hold or rejection returns its original reason. Only the `Apply` branch receives a permit.

The agent can decline to request a visit. It cannot approve one. Look at what happens after the guard permits the operation.

```stane
Apply(permit) => {
    if not proposal.requested {
        cancel permit
        return Cancelled
    }
    return perform QueueInspection(proposal) using permit
}
```

Each path accounts for the permit exactly once. A real writer must also check the current approval, exact arguments, version, expiry and previous use before committing anything. Cancelling the local permit ends this path. It cannot revoke an external grant or undo a committed visit.

## 3. Make the task take the shorter path

Copy the three files together to a new folder called `practice` in the repository root. Keep the original examples unchanged. In `practice/review.stane`, replace the entire `mock` block with one reply.

```stane
mock AssessRepair("The cupboard door has come loose again") {
    Reader => new Draft { room: "", fault: "loose cupboard door" }
}
```

Run `stane task practice/review.stane`. The empty room skips the Checker and returns `requested: false`. A mock should list only the replies reached on that path.

Now run `stane scenario practice/main.stane`. The first scenario should fail because it still expects a visit. In that scenario change `expect Apply(QueueInspection)` to `expect Cancelled`. Run again. The other three outcomes stay the same because their guards never reach the permit branch.

To isolate the guard, use `stane scenario practice/guard.stane`. Its own scenarios supply the request directly. The application scenarios get the request from the task instead.

## 4. Try to spend the permit twice

In `practice/main.stane`, replace the final `return perform` line with these two lines.

```stane
let receipt = perform QueueInspection(proposal) using permit
return perform QueueInspection(proposal) using permit
```

Run `stane check practice/main.stane`. Expect `ST401`, even though the current mock would cancel. The compiler checks both branches. Change the second line to `return receipt` and check again.

For a second experiment, replace `QueueInspection(proposal)` with `QueueInspection(other)`. Expect `ST402` because the permit applies only to the original proposal. Restore the argument before continuing.

## 5. Build your own

If the agents return notes the queue should never see, [add a checked handoff](composition.md). The example also checks where the queue is allowed to be.

Start with a single operation. Write down which fields an agent can recommend, which facts the organisation supplies and what the reviewer approves. Write a scenario for each outcome before introducing a model. Include a refusal that should still hold even if a person approved the request.

Compare the [invoice application](../../tests/fixtures/applications/invoices/main.stane) with the repair example. Then use [guard diagnostics and coverage](guard-diagnostics.md) to find missing expectations in your guard.

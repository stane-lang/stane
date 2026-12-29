# Pass a repair request on without its private note

[Learning path](README.md) · [Direct application](applications.md) · [Handoff rules](flow.md)

An inspector needs to know whether a visit was requested. The task also returns a private note. Let the repairs team read the draft and send only the request flag to the queue.

From the repository root, run the recorded example with invented data.

```text
stane check examples/composition/main.stane
stane scenario examples/composition/main.stane
```

The first command shows the route. The second runs four cases. An approved visit can proceed once, missing approval pauses it, and a closed repair or an existing booking blocks it. Neither command calls a model or writes a booking.

## Read the four files

1. [review.stane](../../examples/composition/review.stane) asks two agents for a draft. Keep both adapters inside the trusted environment. They can see private data.
2. [prepare.stane](../../examples/composition/prepare.stane) labels the note at the handoff and constructs a smaller record.

   ```stane
   type Draft { requested: Bool, sensitive note: Text }
   type Args { requested: Bool }

   fn prepare(draft: Draft) -> Args {
       return new Args { requested: draft.requested }
   }

   handoff prepare from AssessRepair to CheckInspection
   ```

3. [guard.stane](../../examples/composition/guard.stane) checks the register and approval. Only the host supplies those facts. The agent cannot add an approval to its reply.
4. [main.stane](../../examples/composition/main.stane) binds the three components. It can cancel a permit or spend it once on the exact public proposal.

## Make a mistake on purpose

Copy the four files together and run `stane check` on your copy of `main.stane` after each edit. Undo one edit before trying the next.

| Edit | Expected result |
| --- | --- |
| Replace `draft.requested` in the projection with `nonempty(draft.note)` | `ST341` because even a Boolean can reveal private information |
| Change the receiver in the handoff to `OtherGuard` | `ST342` because the guard and receiver disagree |
| Replace `QueueInspection(proposal)` with `QueueInspection(draft)` | `ST402` because the permit belongs to the projection |
| Bind the first perform to a receipt, then try the same perform again | `ST401` because the permit has already been spent |

## What if someone edits both files?

A consistent edit to the application and guard could name a different queue and still compile. The live Rust host must keep its own approved route. Review the [integration tests](../../tests/applications.rs) and run them with `cargo test --locked --offline --test applications composition`.

```rust
let route = stane::application::Route {
    source: "AssessRepair",
    function: "prepare",
    receiver: "CheckInspection",
    operation: "QueueInspection",
    destination: "inspectionQueue",
};
let proposal = app.propose_on(route, input, &mut adapter, current)?;
```

Keep this configuration separate from editable applications. Use a reviewed copy of the application and task. Compare `app.handoff_archive()` and `app.guard_archive()` with trusted bytes, even when all five names match. The host supplies a `current` callback that checks whether authority is still valid. Bind approval to the exact proposal and repair. Immediately before writing, the independent queue service must check the grant, current record and prior use in one transaction.

The tests count one write in memory and zero calls to either agent on redirection. A single-use permit protects one execution. A later execution needs fresh register evidence and a writer that prevents duplicates. Mock proposals are for simulations only. Classification starts at the handoff and cannot remove information from earlier prompts, task output or adapter logs.

# Ask two reviewers at the same time

[Learning path](README.md) · [Task](../../examples/concurrency/checks.stane) · [Guard](../../examples/concurrency/guard.stane) · [Application](../../examples/concurrency/main.stane)

An invoice team wants to know whether a note is complete and whether it looks like a duplicate. Both reviewers can start with the same note. Only the host can put the invoice into a review queue.

## Try the recorded responses

Run these commands from the repository root. They use synthetic data and need no model credentials.

```text
cargo run --quiet --locked --offline -- task examples/concurrency/checks.stane
cargo run --quiet --locked --offline -- scenario examples/concurrency/main.stane
cargo test --locked --offline --test concurrency
```

The task returns `new Args { complete: true, possibleDuplicate: false }`. These are two opinions. The four application scenarios check what happens when the team approves the request, approval is missing, a review is already queued or the invoice is closed. No scenario writes to a real queue.

## Read the pair

```stane
let checks = parallel {
    ask Completeness<Bool>(note),
    ask Duplication<Bool>(note)
}
```

Give each agent permission in the enclosing task. Both receive the **same latest value**, so remove any fields that either reviewer should not see before this step. Choose distinct readers with the same reply type. The compiler checks both signatures and requires two calls on this path.

Stane waits for both replies. In `checks`, position zero always belongs to `Completeness`. Position one belongs to `Duplication`, even when that agent responds first. The recorded replies also follow declaration order. The pure function `propose` reads both positions with `at` and supplies conservative defaults with `recover`. An invalid agent response stops execution before this function runs.

## Try a smaller allowance

The quoted input `"Invoice 14 for repairs"` uses 24 UTF-8 bytes including the quotes. Stane charges 48 input bytes before either reader starts. In a copy of the task, change `input 128` to `input 47`. Expect `ST310` and zero calls.

With `output 10` each reviewer can use five bytes. `true` takes four and `false` takes five. Change the limit to nine and the second reader gets only four bytes. The entire pair fails even though both replies would fit if the first reader could give away a spare byte. Stane assigns any odd byte to the first reader before scheduling either one. After a successful join, unused bytes remain available to later steps.

## Keep one owner

A Rust host opts in by implementing [`Reader`](../../src/tasks/parallel.rs) and returning it from `Adapter::reader`. Bind only read-only services. Check every binding in `supports` before dispatch. The reader receives its zero-based call position on the selected path, one request and a bounded reply sink. Give each transport its own timeout.

The task owner can call `cancel()` while either read is running. That closes the input to new readers and discards late results. A host using `Application::propose` can instead withdraw approval through its `current` callback, which Stane checks before and after the pair. Keep enforcing approval at the destination when the write is committed. A revoked run cannot recall data already sent or force an unresponsive adapter to stop. Reconcile any unresolved attempt before starting a new run.

The [Rust tests](../../tests/concurrency.rs) pause both readers, release them in either order and count calls to the consuming writer. They also withdraw the run while one reader is still active. Only a complete, current proposal can reach the guard and obtain a one-use permit.

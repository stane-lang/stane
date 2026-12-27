# Keep private inputs private through a handoff

[Learning path](README.md) · [Grants example](../../examples/flow/grants.stane) · [Support example](../../examples/flow/support.stane)

An application register holds income figures. A reviewer needs only a reference and a flag for further review. Even a yes or no can reveal something about income. Mark both the original figure and the derived flag as sensitive.

```stane
stane "next"

type Application { reference: Text, sensitive income: Int }
type Review { reference: Text, sensitive needsReview: Bool }

fn prepare(application: Application) -> Review {
    return new Review {
        reference: application.reference,
        needsReview: application.income < 10000
    }
}

handoff prepare from GrantsRegister to ReviewDesk
```

The final line binds one function, one trusted source and one approved receiver. The entire input comes from that source. The output keeps the same source attribution. The numbers here are fictional.

## Try it locally

Run these from the repository root with Rust installed.

```text
cargo run --locked --offline -- inspect examples/flow/grants.stane
cargo run --locked --offline -- inspect --sensitive examples/flow/quotes.stane
cargo run --locked --offline -- test examples/flow
cargo test --locked --offline --test handoff
```

The first example calls a helper and tests both sides of the threshold. Delete `sensitive` before `needsReview` in a scratch copy and check it with `stane check`. Expect `ST341` on the return. In the support example, even the count of a list containing private notes keeps its classification.

## What the compiler checks

- Put a single `handoff` last, after any native tests. Use a stand-alone file containing pure functions. The entry takes one named record and returns a named record. Construct the result with `return new` on every path.
- Project public fields directly from the original parameter. Passing a whole mixed record through an alias or helper conservatively carries all its labels. Calculations, built-ins, containers, recovery values and helper results inherit sensitivity from any private operand. There is no automatic release for a count, hash or threshold result.
- If a nested output contains a sensitive field, mark its top-level container sensitive too. This keeps the classification visible even to a receiver that reads only the outer record.
- An `if` or `match` on a sensitive input makes all fields returned under that choice sensitive. This includes fallthrough after a possible early return. A sensitive assertion in the entry is rejected. Put loops and mutation in pure helpers with explicit parameters. Unsupported entry shapes give `ST340`.
- Mark private data on the input record. A label added only to a temporary record cannot protect an earlier public input. Keep source code, literal values and native test fixtures free of secrets. Ordinary programs without a handoff keep their existing field metadata and guard behaviour.

The sensitive inspection of `quotes.stane` reports `Batch.quotes` and `Brief.payable` with `"handling":"handoff"`. It reveals field names and no fixture values.

## Combine units, generics and a handoff

In [quote review](../../examples/flow/quotes.stane) a buyer needs one quote. The register supplies a public reference, private whole-pound amounts and a discount. `select_one<Pounds>` distinguishes a missing quote from duplicates. A single £12 quote with a 10% discount becomes `Selection<Pence>.Single(Pence(1080))`. The result is sensitive even when the list is empty, because its case reveals information about the list.

Try removing `sensitive` from `Brief.payable` in a copy. Expect `ST341`. Restore it and change the call to `select_one<Pence>(quotes)`. The element type now disagrees with the input, so expect `ST120`. The [combined Rust test](../../tests/handoff.rs) also tries a plain integer, a mislabelled amount, a negative quote, overflow and a discount above 100%.

## Connect the Rust host

Load a reviewed program and pin the route independently in the adapter. In this example the host has already authenticated the grants register connection and selected its review desk. It supplies the data separately.

```rust
use stane::program::{Data, Delivery, EvalError, Program};

fn prepare_review(program: &Program, record: Data) -> Result<Delivery<'_>, EvalError> {
    program.handoff_data("prepare", "GrantsRegister", "ReviewDesk", record)
}
```

The adapter must establish these identities from trusted connections. Never accept them from a model, a body field or an unauthenticated header. A mismatch gives `ST342` before input decoding. Ordinary `eval`, typed evaluation and trace entry points are disabled for the entire file. Native tests can still call helpers on source fixtures. The [Rust tests](../../tests/handoff.rs) exercise both allowed and rejected routes.

`program.handoff_signature()` returns the input and output schemas for a host adapter. `delivery.route()` retains the function, source, receiver and record names. `delivery.sensitive_fields()` lists sensitive top-level output fields. `delivery.data()` gives the host the actual result. Keep the labels with it and use only the approved connection. The host owns authentication, storage, logs and delivery. Stane opens no connection and performs no write.

## Know the boundary

This check covers dependencies in successful returned data. An arithmetic fault, a failing helper assertion, a budget limit, timing or the absence of a delivery could still reveal information. Treat errors and operational traces as sensitive. Send no partial output on failure. The check does not provide encryption, erasure, protection against a dishonest host, or proof of origin beyond the trusted adapter. Recheck those trust assumptions before forwarding data to another service.

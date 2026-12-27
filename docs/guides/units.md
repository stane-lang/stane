# Keep pounds, pence and percentages separate

[Learning path](README.md) · [Pricing example](../../examples/units/pricing.stane) · [Invoice guard](../../examples/units/invoice.stane)

An agent submits `12` for an invoice. Does that mean £12, 12 pence or a 12% discount?
Give each quantity a name. Stane can then catch a unit mix-up before a guard runs.

## 1. Write an explicit conversion

```stane
stane "next"

unit Pounds
unit Pence
type Percentage = Int within 0..100

fn to_pence(amount: Pounds) -> Pence {
    return Pence(amount.value * 100)
}

test "twelve pounds in pence" {
    assert to_pence(Pounds(12)) is Pence(1200)
}
```

Run the [pricing example](../../examples/units/pricing.stane) from the repository root.

```text
cargo run --quiet --locked --offline -- test examples/units/pricing.stane
cargo run --quiet --locked --offline -- eval examples/units/pricing.stane to_pence examples/units/amount.txt
```

The second command reads `Pounds(12)` and prints `Pence(1200)`. Try changing
`Pounds(12)` to `Pence(12)` in a copy of the input. The function requires pounds,
so Stane rejects the input before running the conversion.

## 2. Separate invalid data from a policy decision

```text
cargo run --quiet --locked --offline -- scenario examples/units/invoice.stane
```

The [invoice guard](../../examples/units/invoice.stane) compares the proposed amount
with a ledger entry and the proposed discount with the agreed maximum. Its four
scenarios cover a match, a one-penny difference, an excessive discount and a
missing approval. They simulate the ledger and approval. They never submit a write.

| Proposal | What happens |
| --- | --- |
| `Percentage(101)` | The domain rejects the input before the guard can decide. |
| `Percentage(11)` with an agreed maximum of `Percentage(10)` | The guard returns `Reject(DiscountTooHigh)`. |
| `Percentage(5)` and matching pence, without approval | The guard returns `Hold(NeedsApproval)`. |

Use a bounded type for an invariant every value must satisfy. Use a guard for
conditions that depend on the request, the register or the approval. A unit
label cannot establish whether the upstream system measured an amount correctly.
Keep the ledger independent and review the conversion factor and rounding policy.

## Language rules

```ebnf
unit-declaration   = "unit" name
domain-declaration = "type" name "=" "Int" "within" signed-int "." "." signed-int
constructor        = name "(" expression ")"
projection         = expression "." "value"
domain-input       = name "(" signed-int ")"
```

- A unit spans every signed 64-bit integer, including negative values. Both endpoints
  of a bounded type are inclusive. A reversed range fails compilation with `ST230`.
- Declarations introduce distinct types even if their bounds are identical.
  Comparisons accept two values of the same type. Mixing them with a bare `Int`,
  another unit or a different bounded type fails with `ST120`.
- Arithmetic requires explicit extraction with `.value`. Construct a new result
  to check its bounds again. Stane supplies no exchange rates, scaling factors
  or implicit rounding. Integer overflow and zero division still raise `ST202`.
- Literal constructors are checked at compile time. Computed values are checked
  when evaluated. Out-of-range values raise `ST231`. A fault stops evaluation.
  If a bad number should produce a decision, accept an `Int` and branch before
  constructing the bounded value.
- Units work in record fields, lists, generic records and guard contracts. Existing
  `satisfies` constraints take an `Int`. A sensitive guard check still requires its
  dedicated `sensitive Int` input. Domain typing does not erase or encrypt values.
- Use `pub unit` or `pub type` in a library and import the declaration by name.
  A second declaration with the same spelling creates a different type. Domains
  count towards the 128-declaration limit.

## Embedding in Rust

`Program::signature` exposes `Schema::Domain { name, minimum, maximum }`.
Pass `Data::Domain { name, value }` to `evaluate_data`, using the full name from
the schema, such as `finance::Pence`. A plain `Data::Int`, a different name or an
out-of-range number produces `EvalError::Input`. A computed value outside the
range produces `EvalError::Program`. The domain name counts towards the host
conversion budget. Text input uses the short name and a signed integer literal
such as `Pence(18450)`. It cannot evaluate expressions.

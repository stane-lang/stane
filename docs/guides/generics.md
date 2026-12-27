# Reuse a decision across record types

A queue returns candidate records. Sending the first one for review can hide a duplicate. Write the selection rule once and keep the fields and business checks for each queue in its own function.

## Choose exactly one

The [selection example](../../examples/generics/selection.stane) uses the same helper for inspections and repair tickets. You can also save this smaller program and run its test.

```stane
stane "next"

enum Pick<T> { Empty, Found(T), Ambiguous }

fn exactly_one<T>(items: List<T>) -> Pick<T> {
    if len(items) > 1 { return Pick<T>.Ambiguous }
    match at(items, 0) {
        None => { return Pick<T>.Empty }
        Some(item) => { return Pick<T>.Found(item) }
    }
}

type Repair { ticket: Int }

fn ticket_number(items: List<Repair>) -> Option<Int> {
    match exactly_one<Repair>(items) {
        Pick.Empty => { return None }
        Pick.Ambiguous => { return None }
        Pick.Found(repair) => { return Some(repair.ticket) }
    }
}

test "duplicates supply no ticket number" {
    let repair = new Repair { ticket: 173 }
    assert ticket_number([repair]) == Some(173)
    assert ticket_number([repair, repair]) == None
}
```

`T` stands for one type. Calling `exactly_one<Repair>` fixes both the input element and the payload of `Pick.Found` to `Repair`. The helper can count items or return an item. It cannot read `item.ticket` because another caller may supply inspections. The concrete function `ticket_number` can read that field.

The small program deliberately maps two cases to `None`. The full example routes duplicates to a separate queue. Both programs require an explicit arm for each case. Choosing a candidate grants no permission to write.

## Run the examples

From the repository root, try these commands.

```console
cargo run --locked --offline -- test examples/generics/selection.stane
cargo run --locked --offline -- eval examples/generics/selection.stane route examples/generics/inspection.txt
cargo run --locked --offline -- test examples/generics/delivery.stane
```

Expect `Route.Queue` for the single due inspection. Change the input to `[]` for `Route.NoWork`. Repeat the same record twice inside the list for `Route.ResolveDuplicates`.

The [delivery example](../../examples/generics/delivery.stane) adds a second parameter. In `Reply<Parcel, Delay>`, the received case carries a `ReceiptNote<Parcel>` and the deferred case carries a `Delay`. The compiler rejects a parcel supplied as a delay.

## Read the syntax

| Form | Example | Meaning |
| --- | --- | --- |
| Type parameters | `fn exactly_one<T>(items: List<T>) -> Pick<T>` | Declare names between angle brackets after the function name. |
| Generic enum | `enum Pick<T> { Empty, Found(T), Ambiguous }` | A case can carry one value, including a record. |
| Call | `exactly_one<Repair>(items)` | Supply each type argument explicitly, in declaration order. |
| Constructor | `Pick<Repair>.Found(repair)` | Write the type arguments even for a case such as `Pick<Repair>.Empty`. |
| Match | `Pick.Found(repair) => { return Some(repair.ticket) }` | The matched value determines the arguments. Bind the payload inside the arm. |

Use `pub fn` and `pub enum` in a library and import both names when matching the returned enum. Keep a concrete wrapper for CLI evaluation, task steps and Rust host calls. For example, `select_repair` accepts a list of repairs and returns `Pick<Repair>`. Literal data uses `Pick.Empty` because the entry signature supplies the type. Rust hosts use `Schema::Tagged` and `Data::Tagged` for generic enums, including cases with no payload.

## Limits

- Declare one to four distinct type parameters. A parameter cannot shadow a declaration or import. Type arguments are explicit. This version has no trait bounds or type inference for generic calls.
- Every function body is checked at declaration time, including unused functions. Only earlier definitions are callable. Recursive functions, recursive enums and forward references are rejected.
- Each expanded type must fit depth 12 and 512 nodes. The compiler rechecks types inside the function after substitution, including nested helper calls. A function can depend on at most 128 distinct types containing parameters across those checks.
- The usual pure expression, loop and evaluation limits apply to every call. Generic helpers share the caller's evaluation budget.

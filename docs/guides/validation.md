# Check a booking and decide when evidence expires

[Learning path](README.md) · [Booking](../../examples/validation/booking.stane) · [Evidence](../../examples/validation/evidence.stane) · [Reference](../SPECIFICATION.md#text-and-calendar-validation-m35)

An agent suggests 29 February 2027. A booking system has returned the same date and a reviewer has approved it. February has only 28 days that year. The guard can catch the mistake even when all three agree.

## Start with a date

Save this as `dates.stane` and run `stane test dates.stane`.

```stane
stane "next"

test "check the calendar before offering a visit" {
    assert is_valid_date("2028-02-29")
    assert not is_valid_date("2027-02-29")
    assert not is_valid_date("2028-02-29 ")
}
```

The format is exactly `YYYY-MM-DD`. A trailing space changes the value. The [repair guard](../../examples/validation/booking.stane) also checks the time, matches the offered slot and verifies the six-digit job number. `is_ascii_digits("001273")` keeps leading zeroes meaningful. The booking uses UTC throughout.

## Supply the time as a fact

In the [evidence guard](../../examples/validation/evidence.stane), the register supplies the expiry date and the instant of the check. The service has decided that evidence expires at the **start** of that date in UTC. That policy belongs in the guard. The standard library checks the calendar and compares two instants.

| Register value for an expiry of `2028-02-29` | Decision with matching evidence and approval |
| --- | --- |
| `2028-02-28T23:59:59Z` | `Apply(QueueEvidence)` |
| `2028-02-29T00:00:00Z` | `Reject(Expired)` |
| `2028-02-28T23:59:59` without the UTC marker | `Hold(InvalidClock)` |

`timestamp_before(checkedAt, expiresAt)` returns `Some(true)` only for an earlier instant. Equality and later times return `Some(false)`. Malformed input returns `None`. Here the guard checks each value first to give the reviewer a specific reason, then uses `recover(..., false)` so an invalid comparison cannot grant permission.

## Run both guards

From the repository root, run these offline with Rust 1.89 or newer.

```text
cargo run --quiet --locked --offline -- scenario examples/validation
cargo run --quiet --locked --offline -- coverage examples/validation/booking.stane examples/validation/evidence.stane
```

Expect 12 passing scenarios and a passing case for every outcome. In a copy of the evidence example, advance the first `checkedAt` by one second to midnight. Run it again. The first scenario now fails because the guard rejects expired evidence. Change its expectation to `Reject(Expired)` to record that boundary.

The fixtures make no writes. For a real deployment, authenticate the register and obtain a fresh decision time independently of the agent. Replaying recorded facts explains a past decision. A new action needs fresh evidence and authority. A matching `.pdf` suffix checks only a name. Verify the file contents separately.

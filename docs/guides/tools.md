# Follow a decision from the editor to the result

[Learning path](README.md) · [Notice application](modules.md) · [Trace tests](../../tests/trace.rs)

Build the CLI once in the repository root with `cargo build --locked --offline`. On Windows use `.\target\debug\stane.exe` for the executable in these commands.

## See exactly which code will run

```sh
target/debug/stane inspect examples/modules/publish.stane
```

Find `module review exports check` and `pure main(notices::Review) -> notices::Decision`. The source list shows the entry file and its two dependencies. The private helper `valid` stays out of the export list. Inspection verifies locks and checks types without running tests or issuing effects.

Try `target/debug/stane inspect examples/controls/invoice.stane`. Look for the limits on `InvoiceAmount`, the trusted field `recordedPence`, two requirements in `MatchLedger` and four scenarios. Run `target/debug/stane scenario examples/controls` to exercise all 14 [scenarios](controls.md). The `test` command runs scenarios alongside ordinary tests.

For an adapter that needs [sensitive field labels](guards.md), use `target/debug/stane inspect --sensitive examples/guards/screen.stane`. Its machine-readable output lists marked fields and their handling. For a [checked handoff](flow.md), `handling` is `handoff` and ordinary inspection shows the declared route. Full inspection also reveals the purpose and bounds of a one-time check. Keep that report private.

For live feedback, [connect the Stane language server](editor.md) and follow an imported function to its definition. Use [lint and coverage](guard-diagnostics.md) to distinguish a missing expectation from a failing scenario.

When several entries might reach the same operation, check for overlapping actions. The audit verifies the selected sources and locks without running them. Use `stane scenario` to compare the expected and observed decisions. The trace below shows how a particular input reached its result.

## Compare rules and inspect packages

Run `target/debug/stane --version` and record the source revision alongside it. Several preview builds share a version.

- [Generate a failing test](generated-tests.md) with `stane generate`. A difference returns exit 1 and saves a scenario you can run again.
- [Inspect a local package](packages.md) with `stane package inspect examples/controls/invoice.stane`. Review the source and permissions before you pin, verify or install. A pin contains source text and grants no authority.

## Format code and point an editor at the checker

```sh
target/debug/stane fmt examples/collections/grid.stane > formatted.stane
target/debug/stane fmt --check formatted.stane
target/debug/stane diagnostics formatted.stane
```

Use a different output file. The shell truncates the destination before launching Stane. Formatting prints to standard output. The checker returns 0 for an exact match, 1 for formatting changes and 2 for errors. Formatting a library changes its bytes, so review and renew the locks of every importing app. Recorded task replies keep their original spelling and whitespace because bytes count against the budget.

Save the following deliberate type error in `bad.stane` and run `target/debug/stane diagnostics bad.stane`.

```stane
stane "next"
fn score() -> Int {
    return true
}
```

```json
{"path":"bad.stane","line":3,"column":5,"code":"ST120","message":"expected Int, got Bool"}
```

An editor can run this command on save and highlight the first error. Lines and Unicode character columns start at one. On success there is no output. Check the process exit status. A missing dependency lock produces `ST141`. Diagnostics never regenerate a lock.

## Open a trace

```sh
target/debug/stane trace examples/modules/publish.stane main examples/modules/publish.txt > notice.html
target/debug/stane trace tests/fixtures/programs/guards/close.stane plan tests/fixtures/programs/guards/close.txt > case.html
```

Open the HTML files in a browser. The [Rust renderer](../../src/program/trace.rs) produces the report on demand. CI checks the result and confirms the notice text stays out of the report. The notice reaches `review::check`, passes the private board check, and returns `Reject` when the proposed time differs. Follow the source locations back to [review.stane](../../examples/modules/review.stane). The second report shows `Hold / UnfinishedWork`. Change the test data and generate a second report to see where the path changes.

To trace the [invoice](../../examples/controls/invoice.stane), run `target/debug/stane trace examples/controls/invoice.stane ReviewInvoice examples/controls/invoice.txt > invoice.html`. Follow the failed constraint to `Reject / InvalidAmount`.

Keep the trace local. Treat exported data as sensitive until a reviewer has checked it.

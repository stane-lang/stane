# Share a rule between applications

[Learning path](README.md) · [Previous lesson on types](types.md) · [Pin and install a package](packages.md)

An editor approves “Open at 9”. An agent changes the message to “Open at 8”. You want the same check to catch that edit whether the notice goes out now or later. In this lesson you will run both apps, see where the shared check lives and change a library safely.

## 1. Run two entry files

Start in the repository root with Rust 1.89 or newer. The examples already include their dependency locks. Each command runs offline.

```sh
cargo run --quiet --locked --offline -- eval examples/modules/publish.stane main examples/modules/publish.txt
```

```output
Decision.Reject
```

Here is the exact [input](../../examples/modules/publish.txt). The two messages differ by one digit.

```input
new Review {
    proposal: new Post { board: "staff", message: "Open at 8" },
    approved: Some(new Post { board: "staff", message: "Open at 9" })
}
```

Now try the scheduler. Its [input](../../examples/modules/schedule.txt) contains the unchanged message and requests a 30-minute delay.

```sh
cargo run --quiet --locked --offline -- eval examples/modules/schedule.stane main examples/modules/schedule.txt
```

```output
Decision.Accept
```

In each command, the first path selects the application, `main` names the function to call and the last path contains its argument. Neither application posts a notice.

## 2. Read the three pieces

Each excerpt below stops before the tests. Open the linked source to see what each file checks.

**Shared types.** [notices.stane](../../examples/modules/notices.stane) declares a module matching its filename. `pub` makes a name available to other files. Each app imports the same `Review` type. Defining a lookalike record in another file would produce a different type.

```stane
stane "next"
module notices

pub type Post { board: Text, message: Text }
pub type Review { proposal: Post, approved: Option<Post> }
pub enum Decision { Accept, Hold, Reject }
```

**Shared code.** [review.stane](../../examples/modules/review.stane) imports exactly the names between braces. Its private helper `valid` checks the board and message. Only `check` is exported from this file.

```stane
stane "next"
module review
import notices::{Post, Review, Decision}

fn valid(p: Post) -> Bool {
    return p.board == "staff" && nonempty(p.message)
}

pub fn check(r: Review) -> Decision {
    if !valid(r.proposal) { return Decision.Reject }
    if r.approved == None { return Decision.Hold }
    if r.approved == Some(r.proposal) {
        return Decision.Accept
    }
    return Decision.Reject
}
```

**Entry file.** [publish.stane](../../examples/modules/publish.stane) imports the data types directly, then the function. Importing `check` alone would leave the type names out of scope. The tests in this file also use `Post`.

```stane
stane "next"
import notices::{Post, Review, Decision}
import review::{check}

fn main(r: Review) -> Decision {
    return check(r)
}
```

[The scheduler](../../examples/modules/schedule.stane) adds its own rule. It checks the delay first, then gives the same `Review` to `check`. Try changing `minutes` to `14` in a copy of the scheduler input. Passing that copy as the final argument should give `Decision.Reject`.

```stane
stane "next"
import notices::{Post, Review, Decision}
import review::{check}

type Scheduled { notice: Review, minutes: Int }

fn main(job: Scheduled) -> Decision {
    // This queue accepts a delay of 15 minutes to one day.
    if job.minutes < 15 || job.minutes > 1440 {
        return Decision.Reject
    }
    return check(job.notice)
}
```

## 3. Try an edit in a practice folder

Copy the files directly inside `examples/modules` into a new `practice` directory in the repository root. Include both `.stane.lock` files. You can leave the `cases` subdirectory behind. Run the following commands from the repository root.

First check the unmodified copies.

```sh
cargo run --quiet --locked --offline -- check practice/publish.stane practice/schedule.stane
```

In `practice/publish.stane`, replace line 3 with `import review::{check, valid}`. Repeat the check. You should see `publish.stane:3:24: ST140 review does not export valid`. The numbers identify the line and column of the private name. Restore the original import. A type error inside a library points to that library's own file, line and column.

Now append `// Reviewed for staff notices` to `practice/review.stane`. Check again. Both apps should report `ST141` because even a comment changes the imported bytes. Inspect the edit before accepting it.

```sh
cargo run --quiet --locked --offline -- lock practice/publish.stane
cargo run --quiet --locked --offline -- lock practice/schedule.stane
cargo run --quiet --locked --offline -- test practice/publish.stane practice/schedule.stane
```

Expect `12 passed, 0 failed`. Each app runs its two tests and four library tests. A shared library is loaded once within each application. The same library tests run again for the second application.

The `--locked` flag belongs to Cargo. The `lock` command after `--` belongs to Stane. It writes a snapshot of every direct and indirect import next to the entry file, for example `publish.stane.lock`. Only the importing entries need locks here. The snapshot excludes the entry itself and its input data. Review and commit source and lock changes together. A lock cannot protect against someone who can replace both files.

Imports resolve under the entry file's directory. For example, `import shared::review::{check}` looks for `shared/review.stane` with the header `module shared::review` after the edition. Missing files, mismatched names and import cycles stop compilation. Libraries can export types, enums, pure functions, integer constraints and guard checks. Imports never fetch code or grant access to tools.

The [finance library](../../examples/controls/finance.stane) exports a guard called `MatchLedger`. Each application brings it into scope with `import finance::{MatchLedger}`, then runs its checks with `use MatchLedger` inside the application's guard. See how [invoices and expenses](controls.md#4-share-a-check-across-applications) share those checks while choosing separate registers, operations and time limits.

## 4. Return a proposed action

The case closure app uses the same pattern for a different purpose. Its [entry](../../examples/modules/cases/main.stane) takes a proposal and a separate case snapshot. The [closure library](../../examples/modules/cases/closure.stane) checks the case ID, version, approval and outstanding work.

```sh
cargo run --quiet --locked --offline -- test examples/modules/cases/main.stane
cargo run --quiet --locked --offline -- eval examples/modules/cases/main.stane main examples/modules/cases/input.txt
```

The eight tests should pass. The sample returns a precise action to consider.

```output
Decision.Accept(new CloseCase { caseId: "CASE-0042", expectedVersion: 7 })
```

Change `unresolved` to `2` in a copy of [the input](../../examples/modules/cases/input.txt) and run `eval` against that copy. You should see `Decision.Hold(Reason.PendingWork(2))`. A caller can show a reviewer exactly why the case stayed open.

The CLI fixtures provide both the proposal and the evidence for practice. A real host must obtain evidence independently. The read-only server example shows how to keep approval data out of a caller's request. An authorised writer still needs to verify current facts and the exact target before changing a record.

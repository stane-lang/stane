# Check Stane while you edit

[Learning path](README.md) · [Share a rule between applications](modules.md)

Open a notice for review, follow the rule into its module and see the compiler catch a bad return value before you save. The experimental [stane-analyzer](../../tools/stane-analyzer) companion speaks the Language Server Protocol (LSP) over standard input and output.

## Connect an editor

From the repository root, use Rust 1.89 or newer. Cargo fetches the companion's locked JSON dependency on the first build. The language crate still builds offline without extra dependencies.

```sh
cargo build --locked --manifest-path tools/stane-analyzer/Cargo.toml
```

In an editor that supports custom language servers, register the absolute path to `tools/stane-analyzer/target/debug/stane-analyzer` (add `.exe` on Windows). Choose stdio, no arguments, language ID `stane` and file pattern `*.stane`. Open the repository as a local folder so the editor supplies a workspace root. The client must support full document synchronization.

## Follow an approval decision

1. In a scratch copy of [examples/modules](../../examples/modules), open [publish.stane](../../examples/modules/publish.stane) first. Keep both sibling modules and the entry's lock beside it.
2. Put the cursor inside `check` in `return check(r)`. **Go to Definition** opens the public function in [review.stane](../../examples/modules/review.stane). Its private helper `valid` stays out of the entry's completion list.
3. In the entry, shorten `check` to `ch` and request completion. Select `check` to repair the call.
4. Replace the entire return statement with `return true`. Expect `ST120` on the return statement. The function promises a `Decision` and received a `Bool`. Save the scratch copy to compare the same source with the CLI.

```sh
cargo run --locked --offline -- diagnostics path/to/copy/publish.stane
```

Restore `return check(r)`. The error clears on the next full edit. The CLI reports one-based lines and Unicode scalar columns. LSP ranges start at zero and count UTF-16 code units.

## What the server checks

- The compiler checks the active buffer on open, change and save. Older or repeated versions are ignored. Closing a document clears its diagnostics.
- An entry uses saved dependencies and its reviewed lock. An open library can preview one unsaved edit against a verified, open application that imports it. Open the entry first. Other unsaved buffers are excluded. Recheck the entry after saving a dependency. Only run `stane lock` yourself after reviewing the change.
- A dependency error shows its file and location on the entry. Navigation covers top-level declarations and explicit public imports. While editing a broken entry, suggestions can use its last verified on-disk graph. Local bindings, member resolution, automatic imports and background indexing are outside this version.
- The server accepts up to 32 open files under one local folder. It rejects parent traversal, remote file hosts and symlinks below the root. Each source has the compiler's 65,536-byte limit. A malformed header, header over 8 KiB or frame body over 512 KiB ends the session.
- Checks never execute native tests, agents or tools. The server opens no network listener and never saves a file, updates a lock or authorizes an action.

Run the protocol tests after the first build with `cargo test --locked --offline --manifest-path tools/stane-analyzer/Cargo.toml`. Run `cargo test --locked --offline --test editor` for compiler and CLI parity.

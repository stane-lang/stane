# Try Stane without installing Rust

[Learning path](README.md) · [The one-penny test](controls.md) · [Build from source](README.md#install-the-cli)

The native preview includes the CLI, licences and a locked invoice example. You can run it without a model, credentials or an internet connection once downloaded. This guide uses `0.1.0-dev`. There is no stable release yet.

## Choose a build you trust

For a reviewed preview, sign in to GitHub and open [CLI candidates](https://github.com/stane-lang/stane/actions/workflows/distribution.yml). Choose a successful **main** run for the reviewed commit. Download the artifact for your system and unzip it into an empty directory. Each artifact contains one `.tar.gz` and its own `SHA256SUMS`. Candidates expire after 14 days. If no reviewed build is available, use the source instructions above.

| System | Artifact prefix | Archive name |
| --- | --- | --- |
| Linux x86-64, glibc, built on Ubuntu 24.04 | `stane-ubuntu-24.04` | `stane-0.1.0-dev-x86_64-unknown-linux-gnu.tar.gz` |
| Apple silicon, built on macOS 15 | `stane-macos-15` | `stane-0.1.0-dev-aarch64-apple-darwin.tar.gz` |
| Windows x64, built on Server 2022 | `stane-windows-2022` | `stane-0.1.0-dev-x86_64-pc-windows-msvc.tar.gz` |

The checksum detects a changed archive. Anyone who can replace both files can also replace the checksum. Check the repository, workflow and exact commit independently. PR artifacts are for isolated testing only. The preview has no publisher signature or notarisation. Leave platform protections enabled. If a policy blocks the executable, stop and use an approved build route.

## Verify before extracting

Open a terminal in the directory containing the two files. Check that the name in `SHA256SUMS` matches your archive. Stop on any error. Use a fresh directory for each build.

**Linux**

```sh
sha256sum -c SHA256SUMS &&
tar -xzf stane-0.1.0-dev-x86_64-unknown-linux-gnu.tar.gz &&
cd stane-0.1.0-dev-x86_64-unknown-linux-gnu
```

**macOS**

```sh
shasum -a 256 -c SHA256SUMS &&
tar -xzf stane-0.1.0-dev-aarch64-apple-darwin.tar.gz &&
cd stane-0.1.0-dev-aarch64-apple-darwin
```

**Windows PowerShell**

```powershell
$bundle = 'stane-0.1.0-dev-x86_64-pc-windows-msvc'
$archive = "$bundle.tar.gz"
$sum = (Get-FileHash -Algorithm SHA256 -LiteralPath $archive -ErrorAction Stop).Hash
if ((Get-Content -LiteralPath SHA256SUMS -Raw -ErrorAction Stop).Trim() -ne "$sum  $archive") {
    throw 'Unexpected archive name or checksum'
}
tar.exe -xzf $archive
if ($LASTEXITCODE -ne 0) { throw 'Extraction failed' }
Set-Location -LiteralPath $bundle
```

## Run the example

Keep the extracted directory as a portable installation. On Windows use `.\stane.exe` in place of `./stane`.

```text
./stane --version
./stane scenario examples/controls/invoice.stane
./stane eval examples/controls/invoice.stane ReviewInvoice examples/controls/invoice.txt
```

Expect `stane 0.1.0-dev`, four passing scenarios and `Decision.Reject(Reason.InvalidAmount)`. The reviewer approved £184.51 against a ledger entry of £184.50. In a copy of `invoice.txt`, change `18451` to `18450` and evaluate the copy. Expect `Decision.Apply(Operation.QueueReview)`. Evaluation simulates the decision and never writes to the queue.

To use `stane` elsewhere, copy the executable into a trusted user-owned directory on your PATH. Keep the examples alongside their lock in the extracted folder. Check `stane --version` from a new terminal. To uninstall, remove just that copy and the extracted folder. Keep personal rules elsewhere.

## Rebuild a candidate

Maintainers need a clean checkout, Rust 1.89 or newer, native tar and the system SHA-256 utility. Run these commands from the repository root. On Windows append `.exe` to the helper names. Choose a new output directory for each run.

```text
cargo build --release --locked --offline
rustc --edition=2021 --test tools/dist/main.rs -o target/dist-tests
./target/dist-tests
rustc --edition=2021 tools/dist/main.rs -o target/stane-dist
./target/stane-dist target/dist
```

The [Rust helper](../../tools/dist/main.rs) packages an explicit file list, extracts it, checks the version and invoice decision, and verifies the archive again before writing checksums. The [workflow](../../.github/workflows/distribution.yml) retains temporary artifacts. A [release decision](../ROADMAP.md#the-first-release) still needs separate human review.

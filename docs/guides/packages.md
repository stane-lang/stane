# Pin and install a local package

[Learning path](README.md) · [Module imports](modules.md) · [Package specification](../SPECIFICATION.md#local-packages)

A finance team reviews an [invoice guard](../../examples/controls/invoice.stane). Another team wants to install the same rules on a machine with no network connection. How can they tell if the supplier changed the spending limit or redirected the request?

## Inspect the request

From the repository root, run the following with Rust 1.89 or newer.

```text
cargo run --quiet --locked --offline -- package inspect examples/controls/invoice.stane
```

```output
package invoice 1.0.0
dependency finance 1.2.0
permission read FinanceRegister
permission read FinanceRegister.duplicate
permission read FinanceRegister.recordedPence
permission write QueueReview on localQueue once expires 60s
```

The first two lines come from [invoice.stane.package](../../examples/controls/invoice.stane.package). The rest come from the compiled guard. The guard can request one review at the local queue. The host still controls the register, approval and destination. Inspection runs no tools.

For your own package, start with a lower-case filename such as `invoice.stane`. Run `stane lock invoice.stane` if it imports modules. Add `invoice.stane.package` alongside it. Give the package an exact version. List every imported module once in alphabetical order, including imports of imports. For a nested module, use its full name such as `shared::limits`. The author supplies the version labels. The pin also checks the actual source bytes.

## Create a review candidate

```text
cargo run --quiet --locked --offline -- package pin examples/controls/invoice.stane invoice.pin
```

Use a fresh filename. **A pin contains the full source in plaintext**, including comments and scenarios. Use invented data. Review the code, versions, tests and requested permissions before accepting the candidate. Keep the reviewed pin under separate control. An attacker who can replace both pin and source can change both together.

## Install and run offline

For this walkthrough the same checkout plays both roles. In a deployment, receive the source and the trusted pin independently. Choose a new directory under a parent you control. Keep other writers out while installing and checking.

```text
cargo run --quiet --locked --offline -- package install examples/controls/invoice.stane invoice.pin invoice-demo
cargo run --quiet --locked --offline -- package verify invoice-demo/invoice.stane invoice.pin
cargo run --quiet --locked --offline -- scenario invoice-demo/invoice.stane
```

Expect four passing scenarios. The installer copies the entry, manifest, imports and dependency lock from the verified snapshot. It refuses an existing directory. If an I/O error interrupts installation, discard the incomplete copy and retry in a fresh directory.

Verify again before use. Ordinary Stane commands still check import locks independently. They do not look up a package pin. For a library package, add your application entry to the new project, import the installed library, then review and lock that application's own dependencies.

## Try a change

In the installed copy, replace `localQueue` with `otherQueue` in the permit line. Repeat the verify command. Expect `ST145` with the new write request. The original dependency lock still matches because the entry changed.

Restore the permit. Change the version of `finance` to `1.2.1` in the installed manifest and verify again. Expect `ST144`. A dependency edit can stop earlier with `ST141`. Refreshing that import lock will still leave a mismatch against the reviewed pin.

A deliberate update needs a separate candidate, review and new install directory. This offline workflow supports pure programs, libraries and guards. It has no package registry, install hooks or automatic upgrades.

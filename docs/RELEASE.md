# M43 · Prepare the first Stane release

[M43 tracking issue](https://github.com/stane-lang/stane/issues/28) · [Roadmap](ROADMAP.md) · [Compatibility policy](COMPATIBILITY.md) · [Report a concern](../SECURITY.md)

**We are preparing an experimental `v0.1.0`.** This is a checklist for a candidate. Main currently identifies itself as `0.1.0-dev`. A successful workflow creates test evidence. Only a maintainer can decide to publish.

## 1. Name the candidate

- [ ] Record the full source commit and a clean working tree. List the package version, source editions, Rust versions, supported platforms and exclusions. The edition `stane "0.1"` is independent of the release tag.
- [ ] Review the [grammar](grammar/program.ebnf), [specification](SPECIFICATION.md) and [migration notes](COMPATIBILITY.md#changes-to-account-for). Check naming conflicts, checked handoff routes and clients that interpret diagnostics.
- [ ] Align the intended version in the manifests, locks, installation examples and expected CLI output before building a final candidate. Any change to the reviewed files calls for another build and review.

## 2. Check the source and native archives

- [ ] Follow [the contributor checks](../CONTRIBUTING.md#run-the-checks) on a clean checkout. Record the [core workflow](../.github/workflows/ci.yml) results on Rust 1.89 and stable, the scan, the archive rehearsal and the separate [analyzer tests](../.github/workflows/analyzer.yml).
- [ ] Repeat the [compatibility suite](COMPATIBILITY.md#reproduce-the-checks) against the pinned M34 examples. Record any changed decision, reason, diagnostic, recipient or writer count.
- [ ] The CI review job uses a temporary source archive. It does not upload that file. Recreate it from the pinned commit using the [review job](../.github/workflows/ci.yml), retain the archive and its SHA-256 digest, and repeat the archive checks on those bytes in an empty directory. The [source guard](../tests/fixtures/source.stane) must hold an unapproved candidate for review.
- [ ] Check the [native build workflow](../.github/workflows/distribution.yml) for each advertised target. Follow the [installation guide](guides/install.md) on a clean machine. Verify the checksum, version and bundled example. Point `STANE_COMPAT_CLI` at the extracted executable when repeating the historical suite. A cancelled job leaves that target unverified.
- [ ] Record which exact archives were tested. The native CLI artifacts expire after 14 days. A replacement archive needs its own verification.

## 3. Give the instructions to a new user

Ask a person who has not worked on Stane to start with the README. Give them the reviewed build or checkout and let them work without hints. Record the first point where they get stuck.

1. Install Stane and reproduce the one-penny rejection. Explain why the scenario passes even though the invoice is refused.
2. Use a scratch copy of the example to produce both a hold and an allowed decision. Check the decision text. A successful `eval` can still return a rejection.
3. Write a new rule with at least one refusal and one permitted case. Run both and explain what evidence the host would need before writing to a real system.

The walkthrough simulates decisions. Observing durable writes and retries belongs to the [database trial](ROADMAP.md#the-experiment).

## 4. Record the decision

Copy this table into the candidate review. Include links to evidence and keep private data out of the record.

| Field | Evidence to attach |
| --- | --- |
| Candidate | Commit, versions, editions and platforms |
| Build | Workflow runs, exact archive names and SHA-256 digests |
| Behaviour | Compatibility results, installation observations and new rule |
| Limitations | Missing targets, untested integrations, known issues and reporting route |
| Independent review | Reviewer, date and verdict on the exact source archive and proposed binaries |
| Decision | Hold or approve, rationale and outstanding work |

If evidence is missing or a refusal changes unexpectedly, keep the candidate on hold. Keep the previous reviewed source, locks and host configuration together. Follow the [rollback steps](guides/upgrading.md#4-upgrade-a-real-project) before resuming any affected workflow. For a first installation with no previous build, remove the candidate and keep writes disabled.

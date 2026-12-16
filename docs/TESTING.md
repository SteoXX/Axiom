# Test strategy

## Before and after bootstrap

This planning commit contains no Cargo workspace. Verify documentation links, issue references and templates now. Issue #1 establishes exact toolchain versions and prerequisites. Once the workspace exists, start with these checks from the repository root.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
```

Use Nextest for parallel suites once installed and retain doctest coverage separately. Tests that require live accounts must be explicit, isolated and excluded from routine PR jobs.

## Deterministic suite

| Boundary | Positive case | Failure to induce |
| --- | --- | --- |
| Planning | One simple task and a valid fork/join | Invalid edge, cycle or unknown target |
| Scheduler | Parallel independent projects | Resource contention, exhausted quota and starvation |
| Policy | Defaults and scoped overrides | Retry exhaustion, stale approval and duplicate finding |
| Adapter | Structured event and answered question | Missing provider, unknown field and lost response |
| Git | Owned worktrees and dependent commits | Dirty original tree, conflict and changed base |
| Persistence | Upgrade and replay | Crash before acknowledgement and unsupported schema |
| Delivery | Exactly one authorized PR | Existing matching PR, wrong head and rejected merge |
| UI | Keyboard navigation and locale switch | Narrow screen, long text and disconnected T3 |

Use temporary Git repositories, a controllable clock, scoped synthetic provider transcripts and disposable test databases. Reorder or repeat events. Assert durable outcomes and observable behavior over internal call counts.

## Live qualification

- M1 records the actual T3 version, structured operations, human question, linked environment and reconnect behavior. Separate closing the UI, shutting down the local controller and stopping the T3 service.
- M2 records one authorized feature in a real test repository with a check that proves its behavior and one PR.
- M7 exercises multi-project work, a real recovery and one correction. Verify that no local substitute runs on a T3 outage.
- M9 runs the same adapter contract against every direct integration. A missing account is untested.
- M12 covers Ubuntu x64, Windows 11 x64 and macOS arm64 with native builds, launch, clean installation, upgrade and removal. macOS Intel is optional pending evidence. Record OS, architecture, toolchain, package, signing status, checksums and screenshots.

Use artifacts without personal data, raw conversations or credentials. Record failed trials as well as successes. See the [benchmark protocol](BENCHMARKS.md).

# M12E · Native Windows CI

[Follow-up #110](https://github.com/SteoXX/Axiom/issues/110) covers the [native workflow](../.github/workflows/native.yml) on Windows Server 2025 x64. [#89](https://github.com/SteoXX/Axiom/issues/89) stays open. This is offline CI with synthetic workers. It cannot qualify Windows 11 or provider interoperability.

## Where the time went

The Windows jobs on 2026-12-21 reported the following timings. Job and step durations use Actions timestamps. Cargo and libtest report their own nested durations.

| Measurement | [50810813805 · 111c1ed](https://github.com/SteoXX/Axiom/actions/runs/50810813805/job/156808153680) | [50828173039 · c8a627a](https://github.com/SteoXX/Axiom/actions/runs/50828173039/job/156868205462) |
| --- | ---: | ---: |
| Job | 86m03s success | 90m05s cancelled |
| Windows runner-minutes | 86.05 | 90.08 |
| Clippy step including downloads | 2m32s | 2m39s |
| Native worker step / test body | 1m38s / 9.77s | 1m46s / 10.29s |
| Schedule step | 27s | 28s |
| Workspace test step | 79m10s | 84m42s interrupted |
| Cargo test compilation within that step | 4m34s | 5m09s |
| Infrastructure parallel integration binary | 122.91s | 130.50s |
| Infrastructure planning integration binary | 4202.89s, 184 passed | over 4482s, 180 passes logged before interruption |
| Workspace build / desktop smoke | 88s / 19s | neither reached |

In the completed run 53 planning tests crossed libtest's 60-second threshold. Two surviving-owner repair histories and the pinned composed revision check each ran for more than 24 minutes **after** their warning. These tests run concurrently. Adding their durations would overstate elapsed time.

A Linux trace at `c8a627a` with Git 2.53.0 and Rust 1.99.1 counted 19,375 successful executions of `/usr/bin/git` in the single pinned composed check. The untraced test took 24.34s locally. To reproduce, locate the binary with `cargo test --locked -p axiom-infrastructure --test planning --no-run` and use `strace -f -qq -e trace=execve,fsync,fdatasync -o trace BINARY pinned::composed_checks`. Count successful execve calls by executable. Keep local traces private.

The [fixture](../crates/infrastructure/tests/review_tests/graph/inspection/pinned.rs) uses real worktrees, a 50-file change, detached checks, repeated revision validation and a reopened SQLite journal. The historical Windows logs do not time Git, other subprocesses, fixture setup or SQLite separately. The Linux process count motivates removing launcher overhead. It cannot quantify Windows savings. Keep the actual checks, persistence, crash boundaries and assertions.

## Coverage and cost

On pull requests and pushes to main the three Windows jobs have no dependency on each other.

- **Windows x64** builds the locked workspace and launches the desktop first. It retains formatting, all-target Clippy, the hosted native worker fixture, the schedule example and locked workspace tests excluding only the infrastructure package. Its limit is 30 minutes.
- **Infrastructure (recovery)** runs the failure, reported and publication groups. **Infrastructure (remaining)** takes the exact complement. Both run the same locked package with normal Cargo target and doctest discovery. Each has a 90-minute ceiling. No command, test or smoke deadline changes. The scheduler can run both jobs even if one fails.
- The [partition script](../scripts/m12e/windows_tests.py) compares the unfiltered libtest inventory with both filtered multisets, including existing ignored entries. An empty group, overlap or missing entry fails the check. New names automatically fall into one group. Run `python -B scripts/m12e/windows_tests.py` with `verify`, `recovery` and `remaining` in turn. The inventory pass lists tests without running their bodies. Linux and macOS keep the unpartitioned workspace command. Manual discovery remains separate.

Infrastructure jobs omit debug symbols and prefer the same installation's version-matched native Git binary on their process PATH to avoid a launcher per command. Debug assertions stay enabled. Only the main Windows job saves the registry index and compressed crate downloads, keyed by runner image, architecture, toolchain, lockfile, manifests and Cargo configuration. Both shards can restore this cache. No fallback key, target directory, executable, Git checkout, journal or profile is shared. Each job compiles its own revision. The extra cost is two package builds and runner setup. Neither shard needs to build the desktop. An additional short Ubuntu reporting job reads job metadata only.

For each new run open **Summary → Windows x64** for observed per-job outcomes, seconds, elapsed span from first Windows start to last finish, and summed Windows runner-minutes for that attempt. The span includes any gaps between jobs. Runner-minutes use unrounded job seconds divided by 60, before billing rules. Compare successful complete runs separately from interrupted or partial attempts. No complete post-change timing was available at implementation time. The PR links the candidate run and records the observations available at integration. Do not infer a speedup or total cost from the build alone.

## Follow-up measurement of Git ownership checks

The [ownership check](../crates/infrastructure/src/git.rs) now asks Git for the checkout root and administrative directory in a single `rev-parse` per checkout. A path containing a line feed can make the output ambiguous. In that case the two queries remain separate. Each invocation still checks both canonical roots, the common directory, worktree registration, branch and receipt. There is no reuse across calls, checks, retries or restarts. See [ADR 005](adr/005-local-feature-worktree.md) and [ADR 006](adr/006-implementation-evidence.md).

Compared with `4c387c4` on Linux x86_64, Git 2.53.0, Rust 1.99.1, unoptimized with debug symbols and incremental compilation off. Timing runs used warm binaries, alternating the order of the two versions. Git counts were measured separately.

| Workload | Git invocations before → after | Median elapsed before → after |
| --- | ---: | ---: |
| `planning` integration test, filter `pinned::composed_checks` | 19,375 → 16,165 | 23.96 → 20.78 s |
| One production `Git.inspect` on a completed local candidate | 20 → 16 | 68.65 → 63.96 ms |

For the first row run the compiled integration binary three times per version without tracing, timing the whole process. Count direct Git launches separately with a PATH counter that immediately executes the original Git binary. For the second row use five fresh disposable local clones per version of the same Axiom revision. Leave a private README edit in the source, create an owned worktree with a completed synthetic binding, edit its README and call `Git.commit`. Warm up once, then time 30 consecutive `Git.inspect` calls, checking equality to the committed candidate each time. Verify that the private edit survives. Report the median of the five per-call averages. Count Git launches between consecutive commit-object reads in a separate execve trace.

The second measurement exercises the production adapter with real Git and filesystem operations. It excludes desktop rendering, provider activity and initial checkout creation. Individual batches varied widely. These observations cannot establish an end-to-end Windows speedup.

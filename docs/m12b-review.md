# Complete multi-file review · M12B

[Issue #82](https://github.com/SteoXX/Axiom/issues/82) extends [the independent review contract](adr/026-review-context.md). The measurements below use deterministic fixtures on Linux x64 at `51ca6b7d14a08b3150a88f70d9e6adbb468af920`. No model or account was used. The existing-project feature trial and native install results are independent checks.

## Operator path

In **Plan review**, choose **Review only** for one independent T3 turn. **Review and repair** also authorizes eligible fixes and follow-up reviews under the existing limits. The engine first schedules missing mandatory checks on the combined head. It then measures the entire prompt and its JSON echo, verifies the remaining reviewer allowance and rechecks the approved revision after provider preflight. No file is sent separately.

Open **Review evidence** to compare the file index and owners, input and patch byte counts, SHA vector, checks, criteria and integration assessment. A finding cites an exact changed line or a Git mode operation from that file, including mode-only changes and empty files. For an interrupted turn choose **Check original review**. If the original user message or binding cannot be verified, keep the original reservation. Avoid a second start.

An incomplete review blocks delivery. Preserve the checkout and inspect the original record. For an unsupported patch or a request beyond the envelope, prepare smaller independently testable changes and retain cross-component checks. Each resulting candidate needs its own complete review. Combining previous approvals cannot clear a new head.

## Reproduce offline

Use the [workspace prerequisites](TESTING.md#prerequisites) and a populated Cargo cache.

```sh
cargo test --locked --offline -p axiom-engine --lib inspection -- --nocapture
cargo test --locked --offline -p axiom-providers --lib threads::inspection
cargo test --locked --offline -p axiom-infrastructure --test planning graph::inspection -- --nocapture
cargo test --locked --offline -p axiom-infrastructure --lib -- archive verbose_checks --nocapture
cargo test --locked --offline -p axiom-desktop inspection
```

The [engine fixture](../crates/engine/src/inspection/tests.rs) adds 32 UTF-8 JavaScript lines per file. The 24-file input exercises the earlier refusal under both protocols. Each new job admits one reviewer turn. Byte counts include the full envelope for input and JSON quoting of that input for echo. The real Git runs can vary by a few bytes with measured command durations and object IDs.

| Fixture | Git patch bytes | Input bytes | Echo bytes | Result |
| --- | ---: | ---: | ---: | --- |
| 4 files | 8,392 | 13,102 | 14,066 | Pass |
| 10 files | 21,015 | 27,323 | 29,415 | Pass |
| 24 files | 50,877 | 60,951 | 65,675 | Pass |
| 50 files | 106,335 | 123,408 | 133,020 | Pass |
| 60 KiB of backslashes in a text patch | — | 127,050 | 250,199 | Pass |
| Integrated 50-file Git merge | 79,053 | 98,386 | 103,898 | Pass |
| Single large product file | 75,751 | 83,980 | 87,107 | Pass |

The [three-writer test](../crates/infrastructure/tests/review_tests/graph/inspection/pinned.rs) combines frontend, backend, contract, migration, generated data and a lockfile. A detached check exceeds its display allowance. The saved patch remains complete. The test loses the launch response and reopens SQLite on the two-parent commit. A scripted reviewer flags the client’s incompatible contract requirement. The original owner corrects it, affected checks rerun and a second independent review covers all 50 files. The first receipt cannot clear the new revision. Exactly one start is observed per assessment.

The [scripted CLI](../crates/infrastructure/tests/review_tests/graph/inspection/consent.rs) captures real stdin and returns a heavily escaped request through the production T3 adapter. A truncated echo and a mismatched effort cannot complete the job. The original full echo and matching settings can. The same suite verifies that a lost start consumes the one-turn reviewer allowance across restart, repair and catalog reset.

The [failure tests](../crates/infrastructure/tests/review_tests/graph/inspection/context.rs) cover external checkout edits during preflight, a binary replacement, an over-budget text patch, a patch beyond Git capture, an incomplete assessment, an oversized worker task and rollback of a repair too large for its worker, including a two-repository repair whose checkout path would exceed the brief limit. No unsupported packet reaches provider preflight. The [product workflow](../crates/infrastructure/tests/review_tests/graph/inspection/product.rs) advances only a reviewed head and reopens its ZIP.

## Limits by origin

| Owner | Enforced boundary and observed behavior |
| --- | --- |
| Axiom planning | Each bounded text field accepts 4,096 UTF-8 bytes. Earlier planning uses 8 KiB and current desktop and product planning use 16 KiB of rendered input. A plan whose composed writer input is already too large stays editable and cannot be approved or enqueued. |
| Axiom worker | A 4,096-byte composed brief, 4,096-byte joined criteria and 7,500 bytes combined. Profile instructions are limited to 2,048 bytes. Count known scopes before approval and validate again with actual prerequisite paths before launch. The T3 wrapper retains its 8 KiB cap. Oversized repair evidence stays in the journal and costs no cycle when the batch rolls back. |
| Axiom review | Up to 131,072 bytes on stdin and 262,144 bytes as a JSON string echo. A 128 KiB file plus metadata is refused. A smaller observed model allowance also stops dispatch. The estimate is one turn. Actual token use, latency, cost and model context remain unknown on the scripted route. |
| Git capture in Axiom | A 1 MiB per-repository patch limit includes Git headers. The test writes a 1 MiB file and verifies failure with the committed branch retained. Binary markers, embedded NUL, submodules and undecodable UTF-8 stop automated review. Generated files and lockfiles count in full. |
| Local checks | Five-minute timeout. Retain up to 32 KiB per stream with an explicit overflow marker. Tests drain 32 KiB and 384 KiB, marking only the latter. The reviewer gets structured command, scope, revision, duration and exit evidence. Raw logs remain local. |
| T3 adapter | 512 KiB for structured thread reads, 100 messages, 4 MiB for project history and 64 KiB for ordinary streams. An over-limit or ambiguous response cannot be used as evidence. These are client bounds. The installed T3 version and actual account can impose additional limits. |
| Product export | Git stdout is capped at 16 MiB including the ZIP. A [72-module archive](../crates/infrastructure/src/bootstrap.rs) measured 14,209 bytes and a one-byte truncation failed verification. A separate 17 MiB poorly compressible file exceeded the archive cap. No partial ZIP was written. |

The tests validate transport, coverage accounting and revision binding. They cannot establish actual reviewer accuracy or a live provider's maximum accepted input.

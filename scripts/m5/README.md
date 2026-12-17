# M5 two-project fixture

This fixture supports the [two-project exercise](https://github.com/SteoXX/Axiom/issues/18) with [worktree integration](https://github.com/SteoXX/Axiom/issues/17). It uses synthetic data and starts three disposable local Git repositories without remotes. The Catalog project owns a .NET 11 Minimal API backend and a .NET 11 CLI client. The Unrelated project has its own backend checkout and independent SQLite seed.

## Run locally

Use Linux with Git, Python 3.11 or later including SQLite support, `libsqlite3.so.0`, and an installed .NET 11 SDK and ASP.NET Core runtime. The fixture clears NuGet feeds and needs no package downloads or account. Build outputs, CLI state, SQLite files, temporary files and application logs sit outside the repository. Active servers bind separate OS-assigned IPv4 loopback ports. Normal completion and check failure both stop the owned processes.

From the Axiom root, create a fresh fixture in a directory that does not exist yet.

```sh
m5_root=$(mktemp -d)
python3 scripts/m5/fixture.py init "$m5_root/repos"
python3 scripts/m5/fixture.py integrated "$m5_root/repos/backend" "$m5_root/repos/client" --version 1
```

Record the returned base revisions. Give both arms [the same brief](BRIEF.md), contract, and checks. Hand only the v1 source repositories to implementers. Keep the oracle in `simulate.py` out of both arms' implementation context.

Run independent checks on the v2 backend and client candidates, then run the journey on both integrated candidates. Supply the actual worktree paths when they differ from the seed paths.

```sh
python3 scripts/m5/fixture.py backend "$m5_root/repos/backend"
python3 scripts/m5/fixture.py client "$m5_root/repos/client"
python3 scripts/m5/fixture.py integrated "$m5_root/repos/backend" "$m5_root/repos/client"
```

The backend check starts the real API against a fresh SQLite database. The client check uses an isolated HTTP stub to verify the exact URL and rejects a different server digest. The journey uses the real API and client and checks that the pinned commit introduced v2 in the integrated backend history. The journey checks both the default and selected filter. Each check requires a clean checkout and verifies its revision again at the end. Use detached verification copies of each committed candidate and keep other writers out of them.

## Register checks for the schedule example

Put the verification scripts in a stable directory outside all fixture repositories and make the verification wrapper's path absolute in registered commands. From the Axiom root, generate a private input for the schedule example using the same scripts.

```sh
python3 -B scripts/m5/schedule_input.py "$m5_root/repos" "$m5_t3_project" > "$m5_private_input"
```

The schedule example accepts that file as its `plan` input for an authorized trial. The generator makes no planning call. It registers the actual source checkout paths and commands for both repositories. Review the proposed graph before approval. A has no dependencies, B and C depend only on A, and D depends only on B and C. Check that each task owns only its corresponding criterion, C can read only Backend's `contract` and can write only the listed files in Client, and D has no writes.

The registered command has four argv entries, `python3`, `-B`, the absolute path to `verify.py`, and the check name. The command runs from the verification checkout root and accepts detached HEADs.

| Checkout | Check | Expected result |
| --- | --- | --- |
| Backend | `contract` | Committed contract and read-only template match the frozen v2 bytes. |
| Backend | `backend` | Real API passes its independent assertions. |
| Client | `client` | CLI passes its independent assertions. |
| Backend | `integrated` | The single registered Client checkout passes the real API journey with Backend. |
| Unrelated | `sibling` | API serves the distinct seed, then the intended failing check exits with status 1. |

For `integrated`, the launcher supplies absolute checkout roots as `AXIOM_REPO_<uuid_with_underscores>` environment variables. The verifier resolves each binding and looks for the committed `Client.csproj` marker. Missing, invalid or ambiguous bindings fail the check. Keep the generated input, exact argv paths, and investigation logs private. Publish check labels, candidate SHAs and sanitized receipts.

To reproduce the Unrelated check from the Axiom root without the schedule launcher, run the fixture command directly.

```sh
python3 scripts/m5/fixture.py sibling "$m5_root/repos/sibling"
```

The offline self-test creates a disposable temporary directory, applies the reference implementation and prints a JSON report. Save the report outside the checkout.

```sh
m5_report=$(mktemp)
python3 scripts/m5/simulate.py > "$m5_report"
```

| Scenario | Offline observable | Product checks |
| --- | --- | --- |
| A · Shared contract | A commits v2. Backend B and client C have isolated, overlapping checks and each uses the frozen bytes. Verifier D checks the integrated vector and rejects a v1 source pin. | Record the source commit, both checkout heads and contract digests, actual worker start/stop events and the integrated evidence. |
| B · Independent failure | Both APIs are serving concurrently on different ports with distinguishable SQLite data. The Unrelated check fails on purpose. Catalog completes the journey after the Unrelated API exits. | Record the overlapping active project intervals and the unrelated failure preceding the successful journey. |
| C · Conflict | A conflicting merge affects one file, both commits survive as parents, and the unchanged client passes while the backend merge waits. The old vector becomes stale and the resolved vector passes the journey. | Inspect the paused dependency branch, preserved writer commits, continuing unrelated work and a fresh check for the resolved vector. |
| D · Recovery and partial delivery | A local child records intent, writes a Git ref, and exits before acknowledging it. Two new processes reconcile the same ref and observe one reflog entry. The report lists each candidate independently with a null PR. | Where approved delivery and recovery are available, interrupt before acknowledgement. Inspect the original effect and count occurrences after restart. Report per-repo PR keys or withheld status. |
| E · Limits | The report checks observed overlap under a two-agent ceiling and rejects traces that breach the global limit, project limit or two attempts on an unchanged problem. | Verify actual admission and counters with queued excess work and two known failures of a stable problem across restart. Record the blocked third attempt. |

The self-test covers the fixture and Git mechanics only. Run `python3 -B -m unittest discover -s scripts/m5 -v` from the Axiom root for offline regressions. See the [paired protocol](PROTOCOL.md) for a full exercise and the [Catalog pilot](../../docs/benchmarks/m5/results.md) for the actual live, simulated and withheld outcomes.

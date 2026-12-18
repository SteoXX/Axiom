# M7C desktop qualification · 18 December 2026

**Functional decision — pass for a supervised local Linux alpha. Overall [#25](https://github.com/SteoXX/Axiom/issues/25) decision — accepted with limitations for M7.** The project owner accepted the partial coverage, including simulated interaction time, offline publication checks and Linux-only live testing. Both projects passed independent acceptance after a real engine crash. The final review confirmed one repair. Active human time remains unknown because there was no human operator. These trials cannot establish a productivity gain or qualify a release.

The [preregistration](protocol.md) at `7c1ca6a531baaf6459bc9c62cd233c4719f9442c` preceded all nine starts. The application under test was [5d1c398](https://github.com/SteoXX/Axiom/commit/5d1c3981affade19467171b33f8800b90ca208bd). The test client, gate and scenario files are separate from that production tree. The client submitted typed commands to the real desktop engine, with a read-only journal connection. A GTK/WebKit window observed the same profile. The run mixed IPC automation with keyboard interaction, including the M2 test command and delivery preview.

## Paired observations

| Project | Direct Codex | Axiom with T3 | Independent acceptance |
| --- | --- | --- | --- |
| Inventory | 1 turn, 55.284 s | 6 turns, 278.976 s | Both passed the frozen backend, frontend and joined checks. Only the first Axiom integration failed the additional review case. |
| Expenses | 1 turn, 30.325 s | 1 turn, about 59 s | Both passed the exact CSV and input preservation checks. |

Direct ran first on fresh copies. Both used the same briefs, starting Git trees, Python checks and one-hour ceiling. The Axiom plan additionally specified the task split, write scopes and registered checks. Direct Codex implemented both modules in one session. We omitted the optional direct AI review after independent checks passed. There was no manual code editing or second implementation attempt in either arm. Axiom performed one separate repair.

**Timing caveats.** Direct intervals start before scripted submission and end at CLI exit, before external verification. Axiom Inventory starts before catalog registration and includes monitoring, interruption, acceptance, review and correction through the final review reply. Its first joined pass was about 144 s from registration. Expenses spans the implementation request through the journaled pass, with one-second timestamp precision. The two Axiom intervals overlap. Setup labor was unobserved, the operator was automated, and the direct CLI logged unrelated MCP startup warnings. These elapsed intervals are descriptive. Summing them or attributing their difference to orchestration would be misleading.

### Interaction estimate

The requested simulation allows 1 s per submission or confirmation, 0.5 s per navigation and 2 s per candidate inspection. We inserted short delays during the run and applied those weights to the following actions. This model excludes passive waiting, automated polling, screenshot collection, test-only fault injection and environment setup.

| Arm | Submissions | Navigation | Inspections | Estimated interaction |
| --- | ---: | ---: | ---: | ---: |
| Direct | 2 | 0 | 2 | 6 s |
| Axiom Inventory | 6 | 1 | 4 | 14.5 s |
| Axiom Expenses | 3 | 1 | 1 | 5.5 s |

Inventory counts create, attach, plan, enqueue, review and repair. Inspect the plan, integration, finding and resolution. Expenses counts start, reconcile and verify, then inspect the result. Navigation opens Pipeline and Implement. Direct counts one submission and result inspection per project. These are modeled command costs, not observations of reading, reasoning or typing. **No measured active-time reduction is available.** The estimated total is higher for Axiom on these small workloads. Keep the primary metric unknown in the [four trial rows](trials.csv).

## Evidence

The [recovery receipt](recovery.json) contains two concurrent sets of T3 reads in the same worker order, the signal time, digests of the matching private snapshots and the final attempts. The T3 reads are observations at two instants. They do not measure continuous utilization.

| Gate | Result | Observation |
| --- | --- | --- |
| Two projects and independent scopes | Pass | Two writers on Inventory and the separate M2 Expenses implementation were simultaneously running in T3. The second project used Local Tools in its own repository. |
| Window lifecycle | Pass | Two concurrent windows had one owner. After all windows closed, all three original turns were still running. A focus ambiguity in the X11 driver required targeting the second window by PID before closing it. |
| Crash and restart | Pass | At 13:23:24 UTC the test killed the engine with SIGKILL after confirming the three original bindings. A reopened desktop acquired a new owner. Independent T3 reads matched all three thread and turn IDs before and after the crash. No new turn was charged. |
| Interrupted work | Pass | The scheduler recorded Unknown at sequence 6, then the original worker succeeded at 7. Both writers passed at 8. The joined check passed at 10. The standalone worker required an explicit status check and verification. |
| M2 path | Pass locally | Only report.py changed at `c4314e7f40295e1e463c55dbfe013381968beba1`. Its detached check exited 0 and left its copy unchanged. |
| Integrated candidate | Pass | `0e648a6` and `c3cd473` merged into `2fb6a17`. The two contributions changed only catalog.py and view.py. The independent reviewer found a valid zero-padded lower bound rejected by Python's integer conversion limit. |
| Repair | Pass | One scoped repair to view.py at `cd652fe44cabed2d4dfa9becb4ddd04ad359b89b` converted the digits exactly through Decimal. All three checks exited 0. The independent follow-up accepted all criteria and marked the finding resolved. One cycle, eight scheduled operations including checks, one attempt each. |
| Persistence | Pass | After controlled shutdown and reopening, serialized plan, schedule, review and M2 snapshots matched byte for byte. The original source heads and working trees were unchanged. SQLite integrity returned ok with no foreign key errors or open recovery notices. Git fsck passed. |
| Provider outage | Partial | With the dedicated T3 server stopped, the paused engine reported Offline and the four snapshots and turn ledger were unchanged. Active linked-target outage and fallback exclusion were tested with fixtures only. |
| Publication | Offline | Preview required review, pointed at the repaired head and kept automatic merge off. Lost push, PR and merge receipts were tested with a simulated forge. No pilot push, PR or merge was authorized or attempted. See the [earlier M2 draft](../m2/results.md) for historical live publication. |
| Platforms | Partial | Ubuntu 26.04.1 x64 with real GTK/WebKit under Xvfb. [Native CI](https://github.com/SteoXX/Axiom/actions/runs/50289629167) passed on Ubuntu, Windows x64 and macOS arm64 on the product SHA. The two-project live exercise ran only on Linux. |

### Route and budget

T3 Code 0.1.16 and Codex CLI 0.178.0 used a private three-slot local profile. The installed default CLI was left unchanged. The account read returned ChatGPT and the model catalog contained Sol High and Medium. The direct commands requested GPT-6.2 Sol Medium. T3 showed Sol High for planning and Sol Medium for both writers, the standalone feature, two reviews and one repair. The [T3 receipt](t3.json) records seven distinct original threads with one run and one user message each. Direct CLI streams each contained one turn start and completion. **Nine of fourteen turns were reserved.** No probes, retries, extra review or paid API fallback were used. The [timeline](timeline.json) includes direct token reports. T3 token use, provider-internal identity, remaining quota and exact billing were unavailable.

## Desktop observations

The selected task stayed in view after reconnecting. The Inbox showed the temporary uncertainty and cleared it after reconciliation. The original interface displayed the start of the entire brief as the heading and machine-generated identifiers for each extra verification. Short task names would make completed runs easier to scan. A graph tooltip also covered part of a sibling during capture. These are usability observations from this run. They did not prevent completion.

## Native captures

All four captures show the running product at 1440 × 900 with synthetic project content and live model execution. The [earlier gallery](../../design/alpha/README.md) covers offline layout and accessibility.

![Inventory with both writers running and the verifier waiting](running.png)

![Reopened pipeline with the first outcome unknown and one Inbox notice](reconnected.png)

![Verified backend task and file diff](reviewed.png)

![Resolved finding, eight completed tasks and the local delivery preview](result.png)

## Reproduction without live turns

From the repository root on Linux with Git and Python 3.11 or newer, run the following. The replay uses disposable local repositories and executes the included Python candidates. It verifies all five Git tree IDs from the [manifest](candidates.json), including the original integration and both uncommitted direct results. It requires the post-review case to fail on the original integration only.

```sh
python3 -B scripts/m7c/replay.py
python3 -B scripts/m7c/test_gate.py
cargo test --locked -p axiom-infrastructure --test feature lost_receipts_reconcile
cargo test --locked -p axiom-infrastructure --test planning lost_receipts_reconcile
cargo test --locked -p axiom-background --test reattach --test process
```

The [live procedure](live.md) documents the separate opt-in route. Replaying a patch does not test T3 interoperability.

## Local checks

On Ubuntu the locked workspace build passed, as did formatting and Clippy with warnings denied. The offline workspace run passed 368 Rust tests with one opt-in synthetic desktop seed ignored. The live desktop used the repositories above instead of that seed. The M6 gate passed seven Python tests and the M7C counter passed three. The native WebKit smoke check completed in English and Italian. After the trial, the example client gained an isolated profile check and exclusive run-ID creation. The updated example built, passed strict Clippy and read the saved snapshots with the server offline. No further live starts were made.

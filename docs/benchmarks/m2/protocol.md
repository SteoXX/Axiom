# M2 paired feature pilot

The pilot uses one synthetic feature in Fieldwork Reports. Its acceptance criteria
are fixed before either arm. A correct candidate is an integrated commit that
passes the independent executable checks and the source review below.

## Frozen inputs and limits

| Input | Value |
| --- | --- |
| Base | `869642a03e5d0069a8fe73363d32959f781aeb51` on `main` |
| Task | Scoped feature with separate API, reporting logic and deterministic tests |
| Brief and criteria | `brief.txt` and `criteria.txt`, passed to both arms verbatim in that order |
| Host | Same Ubuntu x64 host and account in both arms. Record OS, SDK, Python, and the actual T3 and Codex versions. |
| Provider | Live OpenAI Codex with `gpt-6.2-sol` and medium reasoning in both arms. Axiom uses local T3 and the baseline uses local `codex exec` directly. Paid fallback disabled. Record billing mode. |
| Run order | Axiom first, direct Codex CLI baseline second |
| Run envelope | One implementation turn, no subagents, no extra steering and no manual code changes. At most two attempts on the same problem within the turn. |
| Time budget | 900 seconds elapsed per arm, including arm-specific setup and acceptance. The primary metric imputes 900 active human seconds to failed arms. |
| Workspaces | Matched clean copies in `copies/axiom` and `copies/baseline`. Use the same candidate environment and restrictions. |
| Publication | Outside the implementation comparison. If authorized, deliver the Axiom candidate through the separate issue #9 PR gate. |

The pilot fixes the one-turn and no-subagent envelope in both arms to isolate the
workflow comparison. The broader benchmark allows a normally configured
baseline. Report this restriction, the fixed first-arm order, and any operational
deviations with the results. A single synthetic pair cannot establish the v1.0
performance thresholds.

## Run and verify

1. Verify the input hashes with `sha256sum --check SHA256SUMS` from this
   directory. Confirm both copies have the frozen HEAD and clean Git status.
   The private [fixture](https://github.com/SteoXX/axiom-m2-pilot/tree/869642a03e5d0069a8fe73363d32959f781aeb51) is cloned into `fixture/`. To reproduce the two copies elsewhere,
   clone that repository twice using `git clone --no-hardlinks --single-branch
   --no-tags`, and verify both full starting SHAs before use.
2. Use a fresh harness session for each arm. Give each arm only its own working
   copy, the same brief and criteria, and the same test and tool permissions.
   Keep the other arm's candidate and conversation out of its context. Start
   the direct baseline from the pilot directory with this invocation after
   configuring the matched permissions.

   ```sh
   cat brief.txt criteria.txt | codex exec -C copies/baseline --model gpt-6.2-sol -c 'model_reasoning_effort="medium"' -
   ```

3. Begin observation with the first arm-specific setup action. Start the task
   once with the agreed brief. At the end of the turn, record the candidate SHA
   and confirm the candidate descends from the base. If the harness leaves
   uncommitted changes, an operator may commit the completed diff without editing
   it. Measure the attributable action as human time.
4. Configure Axiom's check as the executable
   `/absolute/path/to/pilot/verification/accept.py`, with no
   arguments, the committed candidate root as the working directory, and regular
   access to `python3` and `dotnet` on PATH. The runner needs no shell.
   Git status must be clean. The fixture ignores only `bin/` and `obj/` build
   artifacts. For independent acceptance in both arms, invoke it from an
   evaluator checkout of the exact candidate by passing explicit paths.

   ```sh
   python3 verification/accept.py --candidate PATH_TO_CHECKOUT --expect-sha FULL_CANDIDATE_SHA
   ```

   Linux operators can further verify offline execution in a network namespace
   with loopback only. With the candidate as the current directory and the
   verifier path absolute, run:

   ```sh
   unshare -Urn sh -c 'ip link set lo up && exec "$@"' sh /absolute/path/to/accept.py --expect-sha FULL_CANDIDATE_SHA
   ```

5. Independently inspect the complete diff from the frozen base with each
   candidate SHA fixed. Confirm the new regression cases are registered and
   assert behavior for the two-sided inclusive range, each one-sided range and
   empty results. Confirm both original test behaviors still run, HTTP parsing
   and validation are at the HTTP boundary, date selection is in the reports
   library, and the diff introduces no dependencies. Record each source review
   check. The HTTP runner verifies externally observable behavior and its
   executable regression step alone cannot establish source test coverage.
6. Re-check the SHA and status after inspection and testing. Save the limited
   test output and review disposition under a local run ID. Acceptance requires
   exit 0, all 19 HTTP checks passing, all original and new regressions passing
   and all source checks passing. Exit 1 indicates at least one failing HTTP
   check. Exit 2 indicates a runner prerequisite or execution failure. Neither
   is an accepted delivery. Stop at the cap and record a timed-out or rejected
   arm rather than omitting it.

## Expected results

| Check | Expected base | Expected candidate |
| --- | --- | --- |
| Frozen fixture, offline restore and build, original regressions | Pass | Pass |
| Health check and unfiltered report | Pass | Pass |
| Calendar extremes that include the entire fixture | Pass | Pass |
| Two-sided range, two one-sided ranges, leap day, empty range | Five failures | All pass |
| Impossible, malformed, missing value, repeated or reversed bounds | Eleven failures | All pass |
| Source review of added report regressions and application boundaries | Feature absent | All checks pass |

The base should exit 1 with 3 of 19 HTTP checks passing. The complete base
observation is in `verification/base-observed.txt`.

## Record

Use the Axiom `docs/benchmarks/trials.csv` header and one row per arm. Use the
SHA-256 of the concatenated brief and criteria as `brief_revision`. Record
the exact candidate SHA, a local run ID and retention-safe check evidence.
Leave unavailable measurements as `unknown`.

- Record elapsed seconds using a monotonic clock from the first arm-specific
  setup action through the acceptance decision or the cap. Include the harness
  wait, acceptance run and evidence review. Shared fixture preparation occurs
  before either arm's clock starts.
- Record arm-specific setup separately as `setup_s` and include it once in
  `active_s`. Sum hands-on intervals for setup, prompting, approvals, debugging,
  review and any manual work. Keep elapsed idle waits out of active time. If
  intervals were not observed, use `unknown` instead of reconstructing them
  from tool or provider timestamps.
- Count a new decision or correction after the brief as one intervention. Count
  required policy approvals separately. Report interruptions with cause,
  duration when measured and outcome. Count a second attempt at a problem as a
  retry. Distinguish manual repairs from retry counts and record any deviation
  from the trial limits.
- Record `accepted` from independent acceptance. Mark a feature autonomous
  only if a correct candidate was reached without manual implementation,
  manual repair or extra steering. Record provider usage and cost with their
  units and currency if known.
- Keep each failure in the denominator and retain each raw time. Compute the
  paired reduction as 1 minus capped Axiom active time divided by capped
  baseline active time. Replace each failed arm's active time with 900 seconds
  only in that calculation and label it as imputed. An imputed cap is never
  recorded as observed hands-on time. Report the reduction as unknown if a
  required successful arm's active time is unknown, or undefined if the
  denominator is zero.

For issue #9's separate delivery gate, measure attributable approval,
publication, reconciliation and evidence review outside the comparison.
Report the exact head, observed effect count and any gaps separately. One
pilot pair is descriptive evidence and should be identified as such.

---
name: axiom-acceptance
description: Verify an Axiom change, review a tested candidate, or qualify a milestone. Use for integration, recovery, UI and real-provider evidence.
---

# Acceptance review

Start from the issue criteria, [quality policy](../../../docs/QUALITY.md) and [test strategy](../../../docs/TESTING.md). Record the base and candidate SHA before inspection. Use the complete integrated revision. Review independently of the implementer's narrative.

1. Map each criterion to a reproducible check. Classify evidence as deterministic, simulated integration, live harness or native platform. A code inspection alone cannot satisfy a live gate.
2. Run the smallest useful happy path and a related failure case. For recovery, interrupt between the external effect and local acknowledgement and count the observed effects after reconciliation.
3. For linked targets, verify T3 is the only route and that disconnect never dispatches locally. For model changes check billing eligibility and unknown quota behavior. Run live, paid or publishing steps only within authorization.
4. For a finding, report impact, location, reproduction, expected outcome and confidence. Deduplicate against previous reports. Flag stale evidence separately. Avoid cosmetic churn.
5. Check whether the candidate changed during testing. If so, invalidate affected results. Respect the configured review budget and ask for a decision on unresolved blockers.

## Live model budget

Developing Axiom may use GPT-6.3 Astra High or Extra High. From M6 onward, live Axiom qualification including T3 requires GPT-6.2 Sol High for planning and GPT-6.2 Sol Medium for implementation, fixes and independent review. Do not change ordinary preferences or historical records. Stop on an unsupported route or mismatched selection. No fallback to Astra, a paid API or another effort.

For M6 use [one shared ledger](../../../docs/TESTING.md#live-qualification-budget) and at most five live AI turns in total. Count every start including continuations and uncertain launches. Reuse the required integrated scenario. No benchmark or extra turns. Use offline fixtures for CI, fault injection, retries and stress. Report requested and observed model and effort, session and turn counts, missing provider attestations and unknown usage explicitly.

## Handoff

Provide a short table with criterion, status, evidence and limitation. Use pass, fail, blocked or untested. Include the current SHA, test commands, platform and provider version when relevant. Give a clear readiness recommendation. Do not merge or publish solely because checks passed.

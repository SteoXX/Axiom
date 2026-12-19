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

For every new live qualification that launches agents through Axiom, including T3 Code, require GPT-6.2 Sol Medium (`gpt-6.2-sol`, `medium`) for planning and GPT-6.1 Terra High (`gpt-6.1-terra`, `high`) for implementation, review, fixes and every other role. Verify the exact pair in the available catalog without probe turns. Stop only the affected check on a mismatch, unsupported route or uncertain billing. Never substitute a model, effort or paid API. Keep product preferences, development agents and historical evidence independent of this test policy. Do not compare with direct Codex unless essential to diagnose a specific problem. Explain the need before starting.

M10 has at most five real T3 turns across all issues, retries, restarts and revisions. Use a separate M10 ledger. The historical M8 allowance cannot be transferred or reset. Use deterministic fixtures, mocks and replay first. Skip unnecessary turns and previously verified scenarios. Count continuations and uncertain starts. Record roles, requested and observed models, reasoning and available usage with units. Mark missing data unknown. Follow the [shared ledger procedure](../../../docs/TESTING.md#live-qualification-budget).

## Handoff

Provide a short table with criterion, status, evidence and limitation. Use pass, fail, blocked or untested. Include the current SHA, test commands, platform and provider version when relevant. Give a clear readiness recommendation. Do not merge or publish solely because checks passed.

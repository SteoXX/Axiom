# Development workflows

Every workflow consumes a request, a project context and effective permissions. It produces a verified candidate, a decision, a cancelled run or a documented failure. A passing model response alone cannot deliver a change.

## Existing feature · M2 onward

Read project conventions and inspect the relevant code. Convert the request into acceptance criteria. For a narrow change allocate one worker. For a cross-module feature agree the shared contract first, then split independent tasks. Integrate, run repository checks and exercise an end-to-end user journey. Review the current diff and prepare the authorized delivery.

**Example.** Add a date filter to an existing report. Verify inclusive boundaries, an empty range and consistency between the UI, API and export. A passing API unit suite alone leaves the export criterion open.

## Reported bug · M10

Capture the expected and actual results, inputs and environment. Reproduce on the original revision. Prefer a failing regression test that fails for the intended reason. Apply a focused fix and run the same test and wider suite on the candidate. When a deterministic test is impractical, document a repeatable scenario and the residual uncertainty.

**Stop condition.** If the issue cannot be reproduced, request the missing evidence or report the result. Do not treat a speculative edit as a verified repair.

## Functional bug finding · M10

Exercise agreed user journeys on disposable data. Keep the source tree unchanged during analysis. Collect steps, impact, expected and actual outcome, revision and evidence. Deduplicate observations and distinguish confirmed defects from hypotheses. In analysis-only mode, end with a report. In repair mode, create bounded child requests only for eligible confirmed defects. Public filing is a separate permission.

**Example.** Reopen a saved draft, change its timezone and check that the displayed date still matches the saved local date. Report the exact input and output.

## New software · M11

1. Clarify users, essential journeys, constraints and exclusions. Preserve accepted decisions in the brief.
2. Offer technology tradeoffs and comparable mockups when relevant. Record the chosen reference.
3. Propose ordered milestones with a runnable first increment. Confirm consequential choices under the selected mode.
4. Create only authorized repositories in a verified destination. Preserve any existing files.
5. Implement each increment through the feature workflow. Update the roadmap with verified commits and unresolved decisions.
6. Install the package in a clean environment and exercise the primary journey. Supply run instructions, limitations and the evidence record.

Progress checkpoints allow resuming after interrupted work without replanning completed milestones. Packaging does not imply publication or deployment.

## Common output

Show criteria with evidence, reviewed revision, remaining risks, per-repository delivery links, user time and provider usage where available. For partial results distinguish usable work, blocked work and the next decision.

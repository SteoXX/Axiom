# 017 · Reconcile publication per repository

## Status

Proposed. Extends [016](016-inspection.md) without superseding the standalone draft flow.

## Context

A verified graph can produce independent tips in several repositories. CI may appear after a push. GitHub may perform a write even when the response is lost. A review of an earlier graph cannot authorize publication.

## Decision

Use the graph and its immutable check and review receipts to build a local preview. Show only repositories with changes. Revalidate the schedule revision, Git tips, original and current policy and project opt-in before acting. Treat every graph change as important when independent review is enabled. Keep the approved repository, base, run branch, title and observed PR identity together. Require explicit permission for each publication.

Persist intent in schema 16 with a conditional write per run and repository. Only the successful writer can dispatch that step. A leased push of the exact commit can start branch CI. Require passing CI at that commit to open a PR or merge it. Reuse an existing PR, including after updating its branch. Reject unexpected heads, changed bases, ambiguous results, forks, drafts and replacement of a closed PR. Reconcile each step against the remote. An uncertain action permits inspection only. A matching merged PR can settle after the base advances and the source branch disappears.

Only Full Autonomous with explicit project consent and effective authorization at both snapshots can request a regular merge commit. Require a clean mergeable PR and compatible rules. Pass the approved head SHA to GitHub. Never request an administrative override.

## Consequences

There is no transaction across repositories. A successful repository retains its receipt if another stalls. GitHub checks the expected head at merge time. A concurrent change to the base after the final read is subject to GitHub's own enforcement. Require up-to-date branches in repository rules where that guarantee is necessary. A missing receipt with no matching effect needs manual investigation. No background loop retries a write.

A repository running checks only on PR creation may require manual intervention. Missing, truncated, skipped or neutral CI contexts cannot authorize automatic delivery. Merge queues, linear-only histories and administrative bypasses are outside this adapter.

## Verification

Run the [offline publication checks](../TESTING.md#graph-publication). Verify recovery after each lost response, an unauthorized merge, a changed head and partial delivery to two independent repositories.

For an authorized update, bind the PR number even when the first observation of that PR is at the previous leased head. A refreshed old head does not establish publication of the current candidate. A matching merged head settles the original operation after branch deletion.

Before a review exists, a failed read-only verification added by **Run missing checks** can use the normal explicit retry command. The scheduler retains its attempt count and verifies predecessor inputs again on the next grant. The exception excludes writers and any schedule containing corrective work.

After local reconstruction and the journal grant check, compare the remote snapshot again immediately before dispatch. A change during reconstruction prevents the write. When the remote read returns, recheck the recorded intent, current schedule, policy and project consent in one local transaction. Release it before dispatch. A change to effective authority during the read prevents the write. GitHub creates PRs from branch names and offers no expected head field for that operation. A change after the final observation can still race creation. Read back the exact PR head before recording success or considering a merge.

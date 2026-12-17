# 007 · Publish one reviewed local candidate as a GitHub draft

**Proposed** · Extends [ADR 006](006-implementation-evidence.md). No decision is superseded.

## Context

A push or a draft creation may succeed without returning a receipt. A second attempt can overwrite work or open another pull request. The desktop needs to identify the original operation after a restart.

## Decision

Bind explicit approval to the current revision, verified head, criteria, title, repository and base branch. Use a single HTTPS GitHub.com origin, the operator's Git credential helper and the authenticated GitHub CLI. Axiom stores no credentials. Check the original base and the dedicated branch before publication. Push the exact object with a lease requiring a new ref. Do not send other branches or tags.

Store the approved destination and head in the feature journal before push. Record creation intent only after confirming the push and rechecking the local evidence. Use the same SQLite compare-and-swap as the worker and test. Schema version 4 prevents an older engine discarding this intent. Upgraded runs have no prior authorization.

Read back the remote after each effect, including on client failure. Confirm repository, head and base names and SHAs, open draft state, number, URL and expected title and body. Include closed PRs when looking for ambiguity. Reconciliation of a pending push can complete the authorized creation once. Reconciliation of a pending create only reads. Opening the desktop does not contact GitHub. No merge operation is provided.

## Consequences

The operator publishes the commit history, title, criteria, optional verification note, revisions and check outcome. Review those for sensitive information. The local command, paths, output and raw conversation are excluded from the generated summary. Keep the repository configuration, remote base and dedicated head exclusive and stable through confirmation. The GitHub draft request identifies branches by name. A concurrent change can create a draft at a different revision before readback detects the conflict. Axiom cannot undo that external effect and never resubmits an uncertain create. A changed destination or unconfirmed write can require manual investigation. Preserve the journal and checkout. A saved link describes the last confirmation and is not a continuous remote status check.

## Verification

Run the [offline publication tests](../../crates/infrastructure/tests/feature.rs) and the [authorized live procedure](../WORKFLOWS.md#one-github-draft). Include loss of the successful POST response, delayed visibility, restart, a changed head and a conflicting destination. Count remote effects separately from local messages.

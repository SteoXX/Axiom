# Development workflows

Every workflow consumes a request, a project context and effective permissions. It produces a verified candidate, a decision, a cancelled run or a documented failure. A passing model response alone cannot deliver a change.

## Existing feature · M2 onward

Read project conventions and inspect the relevant code. Convert the request into acceptance criteria. For a narrow change allocate one worker. For a cross-module feature agree the shared contract first, then split independent tasks. Integrate, run repository checks and exercise an end-to-end user journey. Review the current diff and prepare the authorized delivery.

**Example.** Add a date filter to an existing report. Verify inclusive boundaries, an empty range and consistency between the UI, API and export. A passing API unit suite alone leaves the export criterion open.

## Reported bug · M10

Use **Defects → [Report a bug](reported-bugs.md)**. Capture the expected and actual results, inputs and environment. Reproduce on the original revision. Prefer a failing regression test that fails for the intended reason. Apply a focused fix and run the same test and wider suite on the candidate. When a deterministic test is impractical, document a repeatable scenario and the residual uncertainty.

**Stop condition.** If the issue cannot be reproduced, request the missing evidence or report the result. Do not treat a speculative edit as a verified repair.

## Functional bug finding · M10

Use **Defects → [Analyze user journeys](journeys.md)** to exercise agreed user journeys on disposable data. Keep the source tree unchanged during analysis. Collect steps, impact, expected and actual outcome, revision and evidence. Deduplicate observations and distinguish confirmed defects from hypotheses. In analysis-only mode, end with a report. To [repair confirmed defects](journeys.md#repair-confirmed-defects), select an explicit group with a common write scope. Request manual approval or authorize policy-eligible repair and independent review. A separate opt-in allows bounded corrections on the same candidate lineage after failed integrated checks. Without that opt-in, inspect the [contextual decision](journeys.md#inspect-a-failed-integration) in Inbox. An uncertain operation requires inspection before further effects. Public filing is a separate permission.

**Example.** Reopen a saved draft, change its timezone and check that the displayed date still matches the saved local date. Report the exact input and output.

## New software · M11

1. Clarify users, essential journeys, constraints and exclusions. Preserve accepted decisions in the brief.
2. Offer technology tradeoffs and comparable mockups when relevant. Record the chosen reference.
3. Propose ordered milestones with a runnable first increment. Confirm consequential choices under the selected mode.
4. Create only authorized repositories in a verified destination. Preserve any existing files.
5. Implement each increment through the feature workflow. Update the roadmap with verified commits and unresolved decisions.
6. Install the package in a clean environment and exercise the primary journey. Supply run instructions, limitations and the evidence record.

Progress checkpoints allow resuming after interrupted work without replanning completed milestones. Packaging does not imply publication or deployment.

### Desktop walkthrough

Open **New software** in a catalog project. Save a brief with or without a visual interface. Choose one authorized planning turn or write a roadmap locally. Review questions, references and designs in the project or **Inbox**. Use **Roadmap** to review each increment’s stable ID, requirements, dependencies, write paths and commands. Resolve open decisions before approving. Keep changes small enough for the worker and independent review packets. The [design guide](DESIGN.md#new-product-decisions) describes local mockups.

Open **Build and delivery** and enter an absolute path to a new, empty folder outside another checkout and the Axiom profile. Check the planned commands and routing. A path of `.` grants the entire repository. Local checks and agents require a trusted environment. The separate grant initializes Git, records working conventions, registers checks and starts execution. Enable automatic advance for subsequent verified batches when project policy permits. Assisted mode requires another confirmation. Compatible writers within a milestone can run together. Their combined revision still needs integrated checks and independent review.

Use **Pipeline** to inspect tasks, review findings, checks and agent activity. **Analytics** uses the existing run records. Pausing stops new assignments. Already admitted work can finish. At an editable checkpoint, change the brief and inspect affected increments before saving. Review and approve the revised roadmap. A previous head is retained, and new work starts there. Unaffected verified branches remain complete.

After a restart, inspect the saved operation first. Compare the original checkout and receipts. Check the original thread on quota, disconnect or an uncertain launch. Resume the displayed revision once resolved. A partial setup can be released without removing any files. Choose a new empty directory and grant setup again. Resolve failed checks or blocking findings in the existing Pipeline within its repair budget before resuming the product. External changes or a mismatched review block delivery. Preserve the user’s changes and reconcile against the recorded commit. Never reset a checkout as a recovery shortcut.

When a single changed line fixes one case and still breaks another, Pipeline keeps the problem open and retains the attempt count. For a failed follow-up review with one previous blocker, open **Pipeline → Changes & delivery** and choose **Check original review**. Axiom can recover that overlapping citation as a confirmed blocker. Inspection alone cannot approve delivery or start another repair.

**Package ready** means the ZIP matches the local reviewed Git revision. Open its path and read the launch instructions. Verify the primary journey in an isolated environment before calling the product qualified. See the [M11 exercise](m11-product.md) for what was actually tested.

## Common output

Show criteria with evidence, reviewed revision, remaining risks, per-repository delivery links, user time and provider usage where available. For partial results distinguish usable work, blocked work and the next decision.

## Review a local plan

1. In **Projects**, bind the local T3 project UUID and attach each local checkout with its allowed checks. Use an isolated project and an authorized Codex account. The host CLI cannot attest to billing, remaining quota or the provider sandbox. T3 may run with full access.
2. Open **New request**. Enter a brief. Add optional references, criteria and conventions. Without separate criteria the brief is the criterion. Select local repositories and a planning model. Use **Proposed permissions** to inspect commands and set the scope separately for each repository. Reading starts at the repository root. Writing starts empty. A dot covers the entire repository. Choose one relative path per line. An empty write field means read-only. Mark applicable product, shared contract and data changes.
3. Check the T3 destination before authorizing one turn. Choose **Generate plan**, then **Check original thread**. After switching projects, use **Reopen last planning run** on the original draft. Reopen from **Runs → Plan review** after a restart. Refresh reads saved state. Checking the thread observes the existing operation. Never repeat a launch after a lost receipt.
4. Select graph nodes or use the task list and arrow keys. The inspector shows the projected route, scope, outputs and criterion checks. **Edit task** lets you change its title, objective, outputs and prerequisites. Saving validates the graph and creates another revision. If a change would cause a cycle, correct the highlighted dependency error or choose **Cancel**. Finish editing before selecting another task or approving the plan. **Ask in Inbox** records a blocking task question. After answering, reopen the run, check the destination and authorize **Update plan with answer**. A native T3 question stays in its original thread.
5. Check the [impact and policy](PRODUCT.md#autonomy) labels. Approve the displayed revision or decline it. Simple requests can be accepted by policy. A planning-only request stops here.

To opt in before starting, follow [Start feature](GETTING_STARTED.md#authorize-the-first-plan-to-continue). This additional grant is available for eligible Autonomous and Full Autonomous requests. It covers the first automatically approved plan through independent review and bounded repairs. Use **Revoke automation** to pause future starts. No grant survives an engine restart or authorizes GitHub delivery.

## One local implementation

Use a trusted disposable Git project with a committed base. Prepare the [dedicated local T3 environment](PROVIDERS.md#local-feature-checkout) with its unmodified defaults and an authorized Codex login. Start the server from outside the repository. Launch Axiom with the same absolute `T3CODE_HOME`, an independent private `AXIOM_DATA_DIR` outside all Git checkouts and the required development tools on PATH.

1. Choose the local implementation view. Enter the absolute repository root, development request, acceptance criteria and one required test command. Keep the combined request and criteria with their headings within 4,096 UTF-8 bytes. The clarification workflow remains separate.
2. Authorize only commands and repositories you trust. Starting runs a local Codex worker through T3, prepares a commit and executes your test with your permissions. It never uses the agent's test report as proof. Keep the checkout and T3 thread exclusive until the check finishes.
3. Review the thread state, original request, changed files, diff, candidate SHA and check evidence. A failed, missing, interrupted or stale result cannot pass. A successful command is one piece of evidence. Review the criteria before authorizing any delivery.
4. Reopen with the same local profile. Inspection verifies the saved commit and checkout without writing another commit or executing another test. A completed turn or a recovered commit can require explicit verification. A test whose receipt was lost remains unverified. An abrupt exit can leave a local child process running. Check the original operation and confirm process exit before explicitly abandoning an interrupted check. Axiom will retain its files and allow a fresh request. T3 can keep running after the window closes.

The command uses shell-style word splitting with single or double quotes and no implicit shell, expansion, pipes or redirection. Quote Windows paths with single quotes to preserve backslashes. Use a native executable on Windows. The engine tests a clean local clone of the committed branch, with a detached HEAD at the candidate SHA. Ignored worker files stay behind. This separate verification directory is retained for inspection and creates no additional Git worktree registration. The engine retains up to 32 KiB per pipe. The check has a five-minute deadline. Use foreground commands that terminate their children and avoid secrets in inputs, tracked files or output. The private journal stores the brief, criteria, command, changes and results under [ADR 006](adr/006-implementation-evidence.md). A patch over 1 MiB or an unreadable patch cannot qualify.

## One GitHub draft

1. Use an authorized disposable project. Configure a single HTTPS origin of the form `https://github.com/OWNER/REPO.git`. Configure Git authentication and sign in to GitHub.com with `gh` outside Axiom. Use a clean, trusted local environment. The selected base branch must still point to the source commit. Keep Git configuration and both remote refs under exclusive control until confirmation.
2. Finish [one local implementation](#one-local-implementation). Review each criterion, the tested commit, files, diff, test output and any independent review required by the project. Make sure the commit, history, title and criteria are safe to share with the repository audience. The engine includes the base, head, exit status and duration in the draft. It omits the private brief, test command and output.
3. Enter the repository slug, base branch and PR title. Optionally add a public verification note with a safe reproduction command, result and coverage gaps. Confirm the review and authorize the displayed branch and commit. Publish once. The command creates a new branch and an open draft. Inspect its saved URL on GitHub. Verify the head independently and include reproducible checks, untested platforms and recovery observations in the associated qualification report after confirmation. Merging is outside this workflow.
4. After interruption reopen the same profile. Check the saved destination before requesting reconciliation. A confirmed push may continue to the approved draft. A missing creation receipt leads only to lookup. Never republish an unresolved operation. If GitHub cannot confirm the effect, retain the profile and inspect the original branch and PR history with the repository owner.

For live qualification on a disposable project, place a test double for the GitHub CLI transport ahead of the normal executable on the desktop PATH. Forward the real request and body unchanged. Only after a successful draft POST, discard its stdout and return an error. Observe a subsequent lookup by owner and head. Require one POST, one matching PR across all states and the exact saved URL after restart. Remove the fault from the desktop environment. See [ADR 007](adr/007-github-draft.md).

# Desktop interaction design

**Approved direction · A · Canvas**. Use a vertical pipeline graph with the task inspector on the right. See [the screen studies and state gallery](design/README.md).

## Product owner decision

The product owner approved Canvas in the M0 project coordination session on 2026-12-16 after reviewing the [gallery at 16d3a0c](https://github.com/SteoXX/Axiom/blob/16d3a0c84c0d8727a412c68d022c3b874cf3dd11/docs/design/README.md). The [decision on issue #3](https://github.com/SteoXX/Axiom/issues/3#issuecomment-7769613905) calls for keeping the vertical graph and the right-hand inspector. No additional feedback or changes to the compact layout were requested.

**A · Canvas** keeps the project rail and task inspector visible together. The graph reads top to bottom. In compact windows, show the synchronized task list first and place the inspector below it.

**B · Ledger** remains available for comparison. Its graph reads left to right with the inspector below. The inbox puts the two pending items above the options.

The decision covers visual direction only. Desktop behavior and provider support require separate qualification.

## Visual language

Use a charcoal workspace, quiet borders, a fine dotted canvas and restrained connectors. Prefer a readable sans-serif such as Geist with a matching monospace for revisions, timings and logs. Verify font licensing before bundling. Keep interface copy concise. Reserve saturated color for meaningful changes.

| Semantic role | Starting value | Additional indicator |
| --- | --- | --- |
| Canvas | `#101113` | Dotted texture only behind the graph |
| Surface | `#191B1F` | Thin border and consistent padding |
| Primary text | `#F2F4F7` | Clear type hierarchy |
| Secondary text | `#ADB3BE` | Role, time and model labels |
| Running | `#88B9FF` | Activity icon and text |
| Verified | `#69D8B1` | Check and status label |
| Needs input | `#FFC66D` | Highlighted border and action |
| Failed | `#FF8D8D` | Error icon and explanation |

Validate contrast, high scaling, reduced motion and keyboard focus on real devices. Initial color values are design inputs.

## Shell

The left rail switches between Overview, Projects, New Request, Runs, Pipeline, Inbox, Changes, Agents, Providers, Environments, Analytics and Settings. A command palette supports common actions without the mouse. Keep the active project, run state and waiting decision count visible.

### Project navigation

The alpha rail exposes Overview, Projects, New request, Runs, Pipeline, Inbox, Changes & delivery, [Defects](WORKFLOWS.md#functional-bug-finding--m10), History, [Analytics](BENCHMARKS.md#project-analytics), [Agents](AGENTS.md#using-project-profiles) and Settings. Use Ctrl+K or Command+K to jump between available destinations. See the [native screenshot gallery](design/alpha/README.md). Use the project picker above these views to switch context. With no projects, Overview offers setup and Inbox can still show unassigned work. With a selection, Inbox opens on that project. Choose **All projects** to see the workspace queue. Local tools keep the separate clarification, implementation and linked-environment workflows available with their original targets. An in-flight local operation stays with the original tool while the user visits another project. Returning to the tool shows that operation without launching a second one.

Overview shows recorded decisions, active and waiting runs, recent draft deliveries and repository registrations. Runs filters the project history and opens the selected execution. Pipeline pairs a keyboard-accessible task list or vertical graph with the inspector. Use the arrow keys, Home and End on a node. Narrow windows put the list first and the inspector below it. Fit resets zoom and pan. Engine state changes refresh the projections while preserving the selection. Proposed tasks remain labeled until execution is available. Only project, view and selection identifiers are saved as navigation preferences. Restoring them cannot convey permission.

The inspector distinguishes the requested execution profile from observed usage. Current worker receipts do not attest cost or token counts. The activity log translates known journal events without exposing provider transcripts. Changes & delivery follows the selected operation, including its evidence and current publication controls. An earlier attempt cannot supply the patch of a later retry. Inbox orders blocked task questions before T3 handoffs and planning requests, then by arrival within each group. Inbox shows historical questions as read-only, with resolved and expired entries separated from actionable decisions.

A New request draft keeps its brief, criteria, repository conventions and selected repositories for the current desktop session. Switching projects or languages preserves each draft and task selection. Removing or editing a repository registration clears that selection so the user can check the new destination before including it. Closing Axiom clears unsent drafts. Saved history and effective settings use the project journal.

Local repositories show their branch and checkout status, with separate guidance for missing folders and denied access. A linked registration displays its T3 reference without probing the local filesystem. Drafting and browsing remain available when T3 Code is offline. See [project navigation checks](TESTING.md#project-navigation).

## Primary screens

1. **Overview.** Surface decisions first, then active work and recent deliveries. Avoid empty decorative charts. An empty workspace offers a project setup action.
2. **New Request.** Project and branch context, a large brief editor, criteria, attachments, suggested workflow, execution profile, autonomy and destination. Show billing and unresolved setup before launch.
3. **Pipeline.** Lay out Brief → Plan → independent Frontend and Backend tasks → Verification → Approval. Use curved edges, compact role cards and a footer for repository, SHA and elapsed time. Real plans may have one step or many. Support fit, zoom, keyboard navigation and a synchronized list. Selecting a node reveals agent, model, target, progress, changes, logs, evidence and available controls.
4. **Inbox.** Show the pending decision, why it matters, scope, recommended option and alternatives. Allow free text, side-by-side previews and a link back to the original task. Keep unrelated work moving.

## Review checklist

Use English and Italian message catalogs from the first UI increment. Test long translated labels, 200% scale, keyboard-only operation and reduced motion. Provide compact and wide examples including offline T3, waiting for approval, unknown completion and a changed candidate. Never render a simulated run as real evidence.

### Model routing

In Agents expand **Model routing** to compare execution profiles, role eligibility and the effect of priority changes before saving. The [English](design/m8/routing-en.png) and [Italian](design/m8/routing-it.png) views use an offline Linux profile with a synthetic project. All controls, including move and remove, are keyboard accessible. Each model opens its recorded inputs in Runs and Pipeline. Configuration previews and historical decisions have distinct labels. See the [policy and scoring rules](AGENTS.md#choosing-a-project-policy).

### Analytics

The [English report](design/m8/analytics-en.png) and [Italian report](design/m8/analytics-it.png) show a synthetic Linux desktop session. One of the two runs has a test value of 95 measured seconds. The other has no recorded active time. The [expanded route](design/m8/decision-it.png) shows adapter readiness separately from the account entitlement and missing costs. Follow the [analytics walkthrough](TESTING.md#run-analytics) to reproduce the keyboard flow.

## Functional defects

The native Linux WebKitGTK captures use a synthetic checkout with T3 absent. The [Italian report form](design/m10/report-it.png) accepts observations before confirmation. The [English analysis view](design/m10/analysis.png) separates one confirmed defect from a request for evidence and a passing control. The [expanded record](design/m10/details-en.png) retains the original revision, steps, per-attempt receipts and earlier observations. A separate action opens the [fixed repair plan](design/m10/proposal-it.png). Its route is a product preference preview. Creating this plan consumes no AI turn.

In [English](design/m10/selection-en.png) and [Italian](design/m10/selection-it.png), expand the selection with Enter. Tab to a confirmed defect, select it with Space, enter the path, choose an impact with the arrow keys, and opt into automatic repair with Space. Tab reaches the approval or repair button. The captures use a synthetic project on Linux WebKitGTK. Reopening the [English](design/m10/verified-en.png) or [Italian](design/m10/verified-it.png) result after the live qualification shows the reviewed commit with T3 offline. The original observation and current repair outcome remain separately readable.

## New product decisions

Review the brief independently of any repository. Only the idea is required to start. Group material questions in the Inbox and keep recommendations, consequences and a custom answer next to their original context. Inspect the roadmap by milestone, including the requirements and commands that each increment covers.

A visual project uses local previews even when T3 is disconnected. Compare a sidebar, a board and a single focused view. A reference image is optional. Decode a PNG or JPEG up to 1 MiB and 4096 pixels per side, then keep a reduced PNG without the original path or metadata. No image service is called. Annotations, rejection and variations create new revisions. Only an accepted concept can supply the implementation and visual review reference. A product without an interface skips this step.

Open [the brief](design/m11/brief-en.png), select a visual interface and save. In [Roadmap](design/m11/roadmap-it.png) or Inbox, [compare three layouts](design/m11/design-it.png). Use Tab and Enter to [enlarge a concept](design/m11/detail-en.png), return, annotate, request a variation or select it. Choosing a concept leaves roadmap approval separate. The examples use a synthetic offline profile. [Build and delivery](design/m11/progress-it.png) shows the reopened trial with T3 disconnected. An independent review blocked delivery on a reproducible keyboard issue. See the [trial record](m11-product.md).

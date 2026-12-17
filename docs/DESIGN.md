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

The current rail exposes Overview, Projects, New request, Runs, History, Inbox and Settings. Use the project picker above these views to switch context. With no projects, Overview offers setup and Inbox can still show unassigned work. With a selection, Inbox opens on that project. Choose **All projects** to see the workspace queue. Local tools keep the separate clarification, implementation and linked-environment workflows available with their original targets. An in-flight local operation stays with the original tool while the user visits another project. Returning to the tool shows that operation without launching a second one.

Overview shows recorded decisions, active and waiting runs, recent draft deliveries and repository registrations. Refresh rereads the local journal. Runs pairs a keyboard-accessible task list with a right-hand inspector that moves below the list at compact widths. Proposed tasks remain labeled until execution is available. The project, run and task IDs together identify the selection.

A New request draft keeps its brief, criteria, repository conventions and selected repositories for the current desktop session. Switching projects or languages preserves each draft and task selection. Removing or editing a repository registration clears that selection so the user can check the new destination before including it. Closing Axiom clears unsent drafts. Saved history and effective settings use the project journal.

Local repositories show their branch and checkout status, with separate guidance for missing folders and denied access. A linked registration displays its T3 reference without probing the local filesystem. Drafting and browsing remain available when T3 Code is offline. See [project navigation checks](TESTING.md#project-navigation).

## Primary screens

1. **Overview.** Surface decisions first, then active work and recent deliveries. Avoid empty decorative charts. An empty workspace offers a project setup action.
2. **New Request.** Project and branch context, a large brief editor, criteria, attachments, suggested workflow, execution profile, autonomy and destination. Show billing and unresolved setup before launch.
3. **Pipeline.** Lay out Brief → Plan → independent Frontend and Backend tasks → Verification → Approval. Use curved edges, compact role cards and a footer for repository, SHA and elapsed time. Real plans may have one step or many. Support fit, zoom, keyboard navigation and a synchronized list. Selecting a node reveals agent, model, target, progress, changes, logs, evidence and available controls.
4. **Inbox.** Show the pending decision, why it matters, scope, recommended option and alternatives. Allow free text, side-by-side previews and a link back to the original task. Keep unrelated work moving.

## Review checklist

Use English and Italian message catalogs from the first UI increment. Test long translated labels, 200% scale, keyboard-only operation and reduced motion. Provide compact and wide examples including offline T3, waiting for approval, unknown completion and a changed candidate. Never render a simulated run as real evidence.

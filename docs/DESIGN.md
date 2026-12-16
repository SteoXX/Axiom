# Desktop interaction design

**Status** · [Issue #3](https://github.com/SteoXX/Axiom/issues/3) is open for product owner review. Compare the [two screen studies and state gallery](design/README.md) before expanding the desktop UI.

## Product owner decision

| Review item | Record |
| --- | --- |
| Product owner feedback | Pending. No feedback recorded yet. |
| Approved direction | Pending. Neither study has been selected. |
| Reviewed revision and source | Pending. Record the reviewed commit and link the owner’s decision here. |

**A · Canvas** keeps the project rail and task inspector visible together. The graph reads top to bottom. This favors switching between a decision and its task, with less width available for parallel branches.

**B · Ledger** uses a compact rail and reads left to right. The task inspector spans the lower pane. This leaves more horizontal space for the graph, while tall windows are useful for keeping details in view. The inbox puts the two pending items above the options.

For review, follow the date filter from Overview to the pending Frontend decision, then inspect the Backend task in Pipeline. Which layout makes it easier to tell what can still run? Record a choice, any changes needed for compact windows and any elements to retain from the other study. Approval of a design does not qualify desktop behavior or provider support.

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

## Four screens to approve

1. **Overview.** Surface decisions first, then active work and recent deliveries. Avoid empty decorative charts. An empty workspace offers a project setup action.
2. **New Request.** Project and branch context, a large brief editor, criteria, attachments, suggested workflow, execution profile, autonomy and destination. Show billing and unresolved setup before launch.
3. **Pipeline.** Lay out Brief → Plan → independent Frontend and Backend tasks → Verification → Approval. Use curved edges, compact role cards and a footer for repository, SHA and elapsed time. Real plans may have one step or many. Support fit, zoom, keyboard navigation and a synchronized list. Selecting a node reveals agent, model, target, progress, changes, logs, evidence and available controls.
4. **Inbox.** Show the pending decision, why it matters, scope, recommended option and alternatives. Allow free text, side-by-side previews and a link back to the original task. Keep unrelated work moving.

## Review checklist

Use English and Italian message catalogs from the first UI increment. Test long translated labels, 200% scale, keyboard-only operation and reduced motion. Provide compact and wide examples including offline T3, waiting for approval, unknown completion and a changed candidate. Never render a simulated run as real evidence.

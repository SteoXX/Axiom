# Axiom screen studies

**[A · Canvas approved](../DESIGN.md)** · The product owner selected the vertical graph and right-hand inspector in the M0 project coordination session on 2026-12-16. See the [decision on issue #3](https://github.com/SteoXX/Axiom/issues/3#issuecomment-7769613905) and [reviewed gallery at 16d3a0c](https://github.com/SteoXX/Axiom/blob/16d3a0c84c0d8727a412c68d022c3b874cf3dd11/docs/design/README.md). No further feedback or compact layout changes were requested. Ledger remains available for comparison.

Open [index.html](index.html) locally in a browser. No server, account or build is needed. Open **Mockup A** or **Mockup B** to switch designs, change language or choose a scenario. The two designs share fictional Northstar data. Choosing a scenario from the study menu starts a fresh snapshot. Navigating away discards edits. No action persists state, opens a repository, runs an agent or grants permission.

## Compare the primary screens

| A · Canvas (approved) | B · Ledger (comparison) |
| --- | --- |
| ![Canvas Overview with two decisions above the open runs](previews/a-overview.png) | ![Ledger Overview with a decision column beside the run list](previews/b-overview.png) |
| ![Canvas New Request with a large brief and settings on the right](previews/a-new.png) | ![Ledger New Request with the routing summary on the left](previews/b-new.png) |
| ![Canvas Pipeline with Frontend selected and its inspector on the right](previews/a-pipeline.png) | ![Ledger Pipeline with a horizontal fork and task details below](previews/b-pipeline.png) |
| ![Canvas Inbox with two date picker previews and a queue on the left](previews/a-inbox.png) | ![Ledger Inbox with the question beside the options](previews/b-inbox.png) |

Select an image to inspect the full-size capture. In both studies, Backend is working while Frontend waits for a decision. **View task** returns to the blocked branch. Review a proposed date picker or type another option. The separate export approval belongs to R-081. Expand **View task · R-081** to see its scope, repository and original candidate. Approval cannot authorize merging.

## State gallery

| Snapshot | A · Canvas (approved) | B · Ledger (comparison) | Check |
| --- | --- | --- | --- |
| First launch | [Empty](previews/a-empty.png) | [Empty](previews/b-empty.png) | Add a project before connecting a provider. |
| Missing setup | [Offline](previews/a-offline.png) | [Offline](previews/b-offline.png) | T3 Code is offline. Draft editing remains available and planning is disabled. |
| Interruption | [Unknown outcome](previews/a-interrupted.png) | [Unknown outcome](previews/b-interrupted.png) | Keep Atlas and the two original T3 thread IDs. Do not retry locally or infer a failed launch. |
| Known failure | [CSV mismatch](previews/a-failed.png) | [CSV mismatch](previews/b-failed.png) | Verification blocks delivery at the identified revision. |
| Waiting for approval | [Review](previews/a-approval.png) | [Review](previews/b-approval.png) | Review the candidate before authorizing a single pull request. |
| Expired approval | [Changed revision](previews/a-stale.png) | [Changed revision](previews/b-stale.png) | The previous question becomes read-only. The new revision needs fresh checks and review. |
| Narrow window | [Italian list](previews/a-list.png) | [Italian list](previews/b-list.png) | The inspector follows the selected task list. Both prerequisites remain visible on step 05. |

## Keyboard walkthrough

1. Use Tab and Shift+Tab to move between controls. Enter opens a link. Ctrl+K or Command+K opens the study menu where the browser allows the shortcut. Escape closes it. The **Mockup** button always opens the same menu.
2. On Pipeline, tab to a task. Enter or Space selects it. Arrow keys move selection in dependency order. Home and End take you to the first and last tasks. The numbered graph and list share focusable buttons, accessible names, selection and a live inspector.
3. Switch between Graph and List. Check that tasks 03 and 04 both follow 02 and that 05 requires both. Zoom and Fit apply to the graph. The compact layout starts in List at widths up to 760 CSS pixels for Canvas and 950 for Ledger.
4. From Frontend, activate **Review decision**. Use arrow keys to compare options, Tab to enter text and activate **Send answer**. The study confirms that nothing was sent.
5. Choose **Candidate changed**. Reopen R-081, switch to R-084 and return. The expired approval remains read-only. Choose **Awaiting approval** explicitly in the study menu to inspect the earlier snapshot.
6. In **T3 disconnected** and **Check failed**, activate the R-084 header link and the current Pipeline navigation link. Both preserve the warning and run state.

Other rail entries illustrate the future shell. The four named screens are linked. The status examples, run settings and file attachment are illustrative. No fonts or external assets are downloaded by the study.

## Reproduce the checks

The optional [browser checks](check.cjs) use Node.js, Google Chrome and Playwright Core. From the repository root, install the test tool in a temporary directory if needed. Only that installation needs the network.

```sh
tools_dir="$(mktemp -d)"
npm install --prefix "$tools_dir" playwright-core@1.58.2
NODE_PATH="$tools_dir/node_modules" node docs/design/check.cjs
```

Append `--capture` to replace the 22 PNGs with full-page screenshots. The wide captures use English at 1500 × 1000. List captures use Italian at 540 × 1000. Rendering varies with local font availability and browser version.

The suite loads 11 scenarios in each design and language at 320, 540, 750 and 1500 CSS pixels with reduced motion and offline browsing. The 750 × 500 viewport uses a device scale factor of two to emulate a 1500 × 1000 display at 200%. It checks page width, task selection, keyboard controls, answer options and blocked actions. Native scaling, assistive technology, live T3 and actual engine recovery still require separate qualification.

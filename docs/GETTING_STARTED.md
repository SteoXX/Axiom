# Your first project in Axiom

Start with a trusted Git project and a change you can check locally. The examples below use a sales report. You can try the project browser, write drafts and run local checks without signing in. AI work needs a verified T3 Code service. This internal build has been exercised primarily on Ubuntu x64.

## Install on Ubuntu

1. Download the Ubuntu x64 artifact from a successful [Native installation candidates run](https://github.com/SteoXX/Axiom/actions/workflows/packaging.yml). Extract it into an empty folder. Check the revision in `manifest.json` and both results files. Use only a build you trust. The package is unsigned.
2. If upgrading, choose **Settings → Quit Axiom**, confirm shutdown and back up your stopped profile and separate worker folder. Follow the [update and rollback instructions](INSTALL.md). Never open a newer profile with an older build.
3. From the extracted folder, verify the checksum and install the deb. APT resolves desktop libraries. The hosted build targets Ubuntu 24.04 x64.

```sh
sha256sum -c SHA256SUMS
sudo apt install ./axiom-desktop_0.2.0_amd64.deb
```

Open **Axiom** from the applications menu. The language switch at the top changes English and Italian. Press **Ctrl+K** to find a screen, use **Tab** and **Shift+Tab** to move between controls and **Enter** to activate one.

![First launch with the provider deliberately unavailable](images/m12c/start.png)

## Connect your existing account

Install Git and your project's build and test tools. For AI tasks the qualified Linux setup also needs T3 Code 0.1.16, Codex CLI 0.178.0, Python 3.10+ and Bubblewrap with temporary overlay support. For Windows and macOS see [native setup](m12b-setup.md#windows-and-macos) and its administrator policy requirement. Use the existing ChatGPT sign-in in Codex on this machine. If signed out, complete the sign-in in that tool first. Check the account, subscription, model access and quota in T3. Never paste passwords, keys or session data into a request.

1. Open **Settings → Setup and diagnostics → Connect T3 Code**. Check the reported paths and versions. Leave executable paths blank for discovery or select trusted absolute paths. Keep the Codex launcher name `codex` or `codex.exe` on Windows.
2. Accept the suggested private folder or choose a new one outside your projects, Axiom data and existing provider directories. Choose **Create private profile and save paths** once. Keep this folder. [Setup](m12b-setup.md) explains how to recover a previous configuration.
3. Resume starts if paused. Select **Start dedicated T3 service**. Wait for verification. A model in the local catalog alone cannot confirm entitlement or cost. If the service is blocked, use local features and check the troubleshooting table below. A new engine needs a fresh service start.

## Add a project once

In **Projects**, choose **New project**, give it a name and **Save**. Choose **Attach repository**. Enter the absolute path to the top of the checkout, the committed base branch (for example `main`) and trusted check commands, one per line. Save and check the displayed branch and local changes. Repeat for other repositories belonging to this project.

A command such as `python3 -B check.py` must work in a clean copy of the committed revision. Use your own project's check. Commands run with your permissions. Avoid secrets, production data, background services and shell pipelines. Local edits in the source checkout stay there.

Choose **Create T3 planning project** if you have no existing binding. Otherwise enter the matching T3 project ID and save. Registration needs the dedicated service and an idle local project. If confirmation is lost, inspect the original project in T3 before doing anything else.

![Project details and a local repository](images/m12c/projects.png)

## Choose agents and limits once

Open **Agents**. The three cards show planning, implementation and fixes, and independent review. Leave an appropriate assignment in place. To pin a different model, select **Developer** in the built-in list, set **Model for the project copy**, choose **Duplicate**, then select **Implementation & fixes** under **Use for new runs**. Repeat with **Code Reviewer** and **Independent review**. A copy becomes active only when you assign it. Check the three cards after leaving and reopening Agents.

![Project assignments after choosing the worker and reviewer in the desktop](images/m12c/agents.png)

**Run selection** lets the request use its planning model or the project's routing rules. A fixed planner must match the request. Each model choice includes a reasoning level. Use **Model routing** to inspect alternatives. Keep subscription billing and no fallback if uncertain. Saved revisions affect future runs. The screenshot shows example choices for this sample project.

Open **Settings → Automation & Quality → Project**. Start with the defaults of three agents per project, five overall, three repair cycles and two consecutive attempts per problem. A smaller service or policy limit wins. Zero attempts disables retries. Keep independent review on. **Next run** applies once to the next saved run in this project. Save changes after checking the preview. Keep automatic merge off until you intend to authorize it.

| Mode | When to use it |
| --- | --- |
| Assisted | You want to approve the plan and major stages. |
| Supervised | You want to approve a plan before routine work proceeds within the authorized scope. |
| Autonomous | You allow a routine plan to proceed. Shared contracts, multiple repositories or consequential data changes require confirmation. |
| Full Autonomous | You allow policy-approved complex plans to proceed too. A separate project opt-in and current checks are still required for automatic merge. |

**Always confirm plans** takes precedence. Selecting a mode alone grants no repository access, paid usage or publication authority.

## Make your first feature

1. Select the project and choose **New request**. Try “Filter the sales report by an inclusive date range. Apply the same range to the CSV export. Show an error for reversed dates.”
2. Check the suggested workflow. Add paths, links or notes under **References** if useful. Axiom includes these as text. Axiom does not fetch links. Expand the criteria and conventions section if you want separate checks for each outcome. Otherwise the request is the acceptance criterion.
3. Select each repository in scope. Review the read paths. Write access starts empty. For an implementation, enter a narrow relative path such as `src/reports`, one per line. A dot covers the entire repository. These limits constrain accepted changes. They cannot sandbox a tool running with your account.
4. Keep the project mode or change and save **Next run**. Inspect the model, repository access and **Which changes apply?**. Mark shared API or data changes explicitly. Check the destination and authorize only the operations you intend.
5. For a planning-only request choose **Generate plan**. Open the plan in **Runs**. Approve if asked, then authorize execution and review. For eligible requests you can instead authorize the scoped automatic sequence described below.

### Authorize the first plan to continue

With **Autonomous** or **Full Autonomous**, check the planning permission, then the optional permission for local work, checks, independent review and fixes. Read the displayed cycle and attempt limits. Select **Start feature** once. These two choices submit one request. Only an automatically accepted first plan can proceed this way. You can close the window.

Use **Pipeline → Revoke automation** to stop new starts. Already admitted work may finish. A question, mandatory approval, settings change, uncertain receipt, failed check or engine restart can stop the sequence. Inspect the same run and choose any further actions explicitly. Publication and merge are always separate.

![A feature draft with optional references and repository permissions](images/m12c/request.png)

### Follow the work

**Overview** shows which projects need attention. **Runs** opens a single request's history. A new product can have multiple milestones. A milestone can contain several tasks. Each task shows the role responsible for it. A proposed task has no execution evidence yet.

![Overview with two synthetic projects](images/m12c/overview.png)

In **Pipeline**, read from top to bottom. In this example the contract comes first, then the backend and interface can proceed together once the design question is answered. Side-by-side tasks may run together. A join waits for every incoming dependency. Select a node or switch to **Task list**. Use arrow keys, Home and End. The inspector shows the selected task, dependencies, checks and activity. **Changes & delivery** opens its evidence. The graph's percentage control changes zoom.

![Pipeline showing dependencies and a task inspector](images/m12c/fork.png)

Use **Inbox** to answer questions. Check the affected request and options, then save an answer once. If a revised plan is needed, reopen it and choose **Update plan with answer**. Use **Open in T3 Code** for a provider-owned question when a link is available. Otherwise locate the original project and thread in T3. Check its status in Axiom after answering. A missing reply is never a reason to launch again.

![Recovery guidance for a pending operation](images/m12c/inbox.png)

## Find and fix a bug

Open **Defects**. Select a repository and a registered check under **Analyze user journeys**. Choose **Analyze selected**. The check must exercise a meaningful assertion with disposable data. A normal passing command is a control. To identify a specific failure automatically, it must implement the [journey report format](journeys.md). Axiom repeats a suspected failure in a fresh copy. Analysis ends at the report.

![Selecting trusted checks for an offline analysis](images/m12c/defects.png)

For a known problem choose **Report a bug**. Give the steps, expected and actual result, environment and a reproducible assertion. Choose **Run regression**. An unconfirmed report needs more evidence. For confirmed defects choose a narrow write scope, a separate wider test suite and the correct impact. Use **Repair and review** for one eligible repair, or prepare a plan and approve its scope first. For automatic corrections after failed integrated checks, select the extra authorization and choose **Repair with recovery**. Check the [recovery limits and evidence](journeys.md#inspect-a-failed-integration) in Pipeline or Inbox. See the [reported bug walkthrough](reported-bugs.md) for a generated assertion. Public filing is separate.

## Start new software

Create a separate empty project. Open **New software**, describe the audience, core journey and what to exclude. For example, “Build an offline reading list. I can add a title, mark it complete and reopen the same list.” Enable a visual interface if you want design options. Choose **Save brief**. You can work on the roadmap locally or authorize a planning turn and select **Generate roadmap**.

![New software brief and planning controls](images/m12c/product.png)

Answer open questions and choose a design when relevant. In **Roadmap** check what each milestone delivers, its prerequisites, paths and checks. Approve only a plan you accept. In **Build and delivery** give a new empty destination outside other checkouts. Authorize creation separately. Enable automatic advance if you want verified batches to continue under policy. An unresolved review or failed check stops progress. Reopen the current milestone to address it. When **Package ready** appears, extract the ZIP separately and try the primary journey using the supplied instructions.

## Review and deliver

Open **Plan review**. Choose **Review only** for one independent assessment, or **Review and repair** to permit bounded fixes and fresh checks. Inspect the exact commit, changed files, integrated checks and unresolved findings in **Review evidence**. A new revision needs fresh evidence.

Keep the result local or choose **Preview locally** in **Plan review**. For GitHub, configure a trusted HTTPS origin and sign in to Git and GitHub CLI outside Axiom. Verify the repository, base, title and exact commit for each destination. Authorize **Publish** only when ready to share. Check the recorded PR and its CI. Merge requires Full Autonomous, explicit project opt-in, authorization covering the candidate, current evidence and passing repository rules. Otherwise handle merge in GitHub. If CI is pending, refresh the original destination first. A refresh reads status only.

In **Analytics**, open **Decisions and permissions** to distinguish operator actions, approvals, individual permissions, automatic plan approvals, repairs and test actions. One action can grant several permissions. Older or partially covered selections show unknown.

![Historical runs with unknown operator activity](images/m12c/analytics.png)

**Analytics** separates elapsed time, operator input and provider receipts. You can enter measured or estimated seconds yourself. Leave unknown values blank. A turn count cannot determine account cost or time saved.

## Resume safely

Closing a window leaves the engine running. **Pause all starts** stops new admissions. Already admitted work can continue. **Quit Axiom** stops the engine and its owned service. On reopening, inspect Inbox and the original operation before you resume.

| What you see | Next step |
| --- | --- |
| T3 unavailable or policy blocked | Check versions, login and private service in Settings. Use **Check again**. Keep OS protections in place. Windows and macOS require a verified administrator policy for profiled work. Offline tools remain available. |
| Model unavailable or quota exhausted | Check the original account in T3. Wait for a known reset. Do not switch accounts or start a replacement for an unconfirmed turn. |
| Lost start, review or delivery reply | Use **Check original status**, **Check original review** or **Refresh from GitHub** for that operation. Verify identifiers and commit before any new action. |
| Changed checkout or Git conflict | Keep both branches and local edits. Compare the recorded base and current head. Resolve the cause and reverify the affected work. |
| Input too large or binary patch | Split future work into independently testable changes. The [size limits](OPERATIONS.md#size-limits) apply to the complete review. |
| Startup or upgrade failed | Stop, check disk space and permissions, preserve the profile and follow [recovery instructions](OPERATIONS.md#migration-and-recovery). Never delete a lock or edit the database to force a retry. |

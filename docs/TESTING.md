# Test strategy

## Prerequisites

Install [rustup](https://rustup.rs/) and a native linker. From the repository root, rustup selects [Rust 1.99.1 with rustfmt and Clippy](../rust-toolchain.toml). The first build needs access to the toolchain and crates unless already cached. Commit [Cargo.lock](../Cargo.lock) with dependency updates. No Dioxus CLI is required.

- **Ubuntu x64** · Install the development packages below. The preview was tested on Ubuntu 26.04 with GTK 3.24.52, WebKitGTK 2.52.6 (API 4.1) and OpenSSL 3.5.5.
- **Windows 11 x64** · Use the MSVC Rust host with Visual Studio Build Tools, Desktop development with C++, a Windows SDK and the WebView2 Runtime.
- **macOS arm64** · Install Xcode Command Line Tools with `xcode-select --install`. The app uses the system WebKit.

```sh
sudo apt-get update
sudo apt-get install build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev libxdo-dev libssl-dev
```

## Native worker verification

Run the workspace checks below. [Native checks](../.github/workflows/native.yml) on pull requests and main use synthetic tools. Tests cover private save and reload, missing tools, account-free policy probes, missing, stale, future and managed account reports, login rejection, stale identity, crash and replacement, launch and descendant shutdown, a detached client, one lost synthetic acknowledgement and inspection after eligibility is withdrawn. The macOS guardian tests also exercise parent death and a surviving descendant. Windows tests cover protected ACLs, aliases, junctions and exclusive locking. Run the existing Linux integration separately with `cargo test --locked -p axiom-background --test setup -- --include-ignored` where temporary overlays are available.

Only disposable GitHub-hosted Windows and macOS runners provision a temporary system file for the ignored native test. The step refuses an existing policy directory and removes its own fixture. Never install a fixture on a personal workstation. A manual workflow dispatch instead runs [pinned discovery](../scripts/m12e/discover.py) using checksum-verified upstream archives and empty homes. It checks version and policy output with the real release tools and then uses the actual T3 service with a synthetic Codex executable. The fixture accepts local prerequisites, records only whether the expected flags arrived and exits before provider initialization. Check loopback identity, reconnection, zero available slots and shutdown. Ordinary workspace tests do not fetch or contact a provider. Neither discovery nor the synthetic integration qualifies a live account, a real model turn or Windows 11. Record results against the exact head in [#89](https://github.com/SteoXX/Axiom/issues/89).

Offline desktop references with a synthetic profile on Linux are available in [English](images/m12e/setup-en.png) and [Italian](images/m12e/setup-it.png). Use the native runner checks for platform-specific behavior.

## Workspace checks

Run `cargo test --locked -p axiom-engine` first. The integration test queries a fresh workspace and expects zero projects. It needs no desktop libraries, display, database or credentials.

Run the full checks from the repository root with the desktop dependencies installed. The tests do not open a window.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
python3 scripts/check_docs.py
```

Use Nextest for parallel suites once installed and retain doctest coverage separately. Tests that require live accounts must be explicit, isolated and excluded from routine PR jobs.

## Offline AI usage and context

Run the workspace checks above and the [JavaScript checks](#offline-verification-profiles) below. For the [M12F.3 comparison and native captures](m12f3.md), use a Unix checkout containing commit `55803f51077a16f8cc541d6ff72f366e48297585`, cached Cargo dependencies, Python 3.12 or newer and Git. The driver extracts the pinned tree into a temporary directory and runs both sets of fixtures offline. No provider, qualification directory or private profile is needed.

```sh
python3 -B scripts/m12f3/compare_context.py
cargo test --locked -p axiom-engine multi_file_reviews -- --nocapture
cargo test --locked -p axiom-infrastructure --test planning review_tests::analytics
cargo test --locked -p axiom-infrastructure --test history real_v6_upgrade
python3 -B scripts/m5/test_fixture.py
python3 -B scripts/m7c/test_gate.py
for suite in m8 m10 m11 m12b m12d m12d2 m12d3; do
    python3 -B "scripts/$suite/test_qualify_t3.py" || exit 1
done
```

Compare corresponding `CONTEXT` lines. Keep criteria, required checks and independent review starts fixed. Count UTF-8 bytes at the scripted adapter and repeated nonblank lines separately. The wide review must keep the entire patch or reject it. These cases measure no live tokens.

On Linux with Xvfb, run the built desktop against the disposable smoke fixture.

```sh
GDK_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1 WEBKIT_DISABLE_DMABUF_RENDERER=1 \
    xvfb-run -a python3 -B scripts/smoke_desktop.py \
    "${CARGO_TARGET_DIR:-target}/debug/axiom-desktop" linux/x86_64
```

Check both languages, project override inheritance, feature selection, imported run labels, incomplete totals and the expanded receipt. For a keyboard check, focus the feature row and press Space. Focus the launch summary and press Enter. Verify that focus stays visible and only matching runs appear.

## Offline verification profiles

Use the [M12F.2 fixtures and measurements](m12f2.md) with Node 22 or newer, Git, Python 3 and cached Rust dependencies. The WebView fixture needs a native Node executable on PATH. The desktop smoke uses a disposable checkout with a build-script sentinel. A fresh profile must present the command preview and wait for approval in both languages.

With Bash, check each tracked JavaScript file as a module, including the scripts embedded in Rust.

```bash
bash -o pipefail -c '
git ls-files -z "*.js" | while IFS= read -r -d "" file; do
    node --input-type=module --check < "$file" || exit 1
done
'
```

## Offline repair qualification

Use a normal development checkout with Git and Python 3 available. The [M12F.1 fixtures](m12f1.md) create disposable repositories and profiles. They require no account, service, provider launcher or live ledger.

```sh
cargo test --locked -p axiom-providers --lib criteria_tests
cargo test --locked -p axiom-engine --lib verification
cargo test --locked -p axiom-infrastructure --test planning reported
cargo test --locked -p axiom-background --test reattach grouped_recovery
cargo test --locked -p axiom-desktop contextual_consent
```

On Linux the synthetic adapter captures the actual worker input. The [journal fixtures](../crates/infrastructure/tests/review_tests/graph/inspection/reported/promotion/recovery.rs) check three successive Git revisions and an independent review response. Compare the failed receipts, cycle and attempt counts, and the final delivery preview. The [detached workflow](../crates/background/tests/reattach/automation.rs) expects three simulated worker starts and a separate review. Losing the first correction acknowledgement must leave only two starts after restart. A separate local command sentinel detects a check started without a committed intent.

## Live qualification budget

For every new live qualification that launches agents through Axiom, including T3 Code, require GPT-6.2 Sol Medium (`gpt-6.2-sol`, `medium`) for planning and GPT-6.1 Terra High (`gpt-6.1-terra`, `high`) for implementation, review, fixes and every other role. Verify the exact pair in the available catalog without probe turns. Stop only the affected check on a mismatch, unsupported route or uncertain billing. Never substitute a model, effort or paid API. Keep product preferences, development agents and historical evidence independent of this test policy. Do not compare with direct Codex unless essential to diagnose a specific problem. Explain the need before starting.

M10 has at most five real T3 turns across all issues, retries, restarts and revisions. Use a separate M10 ledger. The historical M8 allowance cannot be transferred or reset. Use deterministic fixtures, mocks and replay first. Skip unnecessary turns and previously verified scenarios. Count continuations and uncertain starts. Record roles, requested and observed models, reasoning and available usage with units. Mark missing data unknown.

On Linux run `python3 -B scripts/m10/test_qualify_t3.py` for the [offline gate checks](../scripts/m10/test_qualify_t3.py). The [launcher](../scripts/m10/qualify_t3.py) accepts only known T3 operations. It checks the active Codex model catalog and dedicated local server receipt before each launch. A catalog entry confirms advertised support only. Inspect the actual thread and read-only configuration to attest the selected model and reasoning. Confirm the subscription account separately. Never run direct Codex as a routine baseline.

For any necessary M10 turn use one trusted Linux [worker server](#scheduled-workers), the authorized ChatGPT account and a private directory outside the checkouts for the entire milestone. Set `PRIVATE` to that directory (mode 0700). Configure all engines and clients before startup. Check both model pairs and each needed role with `catalog`. No probe turn is needed.

```sh
export AXIOM_M10_T3="$(command -v t3)"
export AXIOM_T3_PATH="$PWD/scripts/m10/qualify_t3.py"
export AXIOM_M10_LEDGER="$PRIVATE/m10.turns"
for role in plan feature review fix finding; do "$AXIOM_T3_PATH" catalog "$role" || exit 1; done
"$AXIOM_T3_PATH" init  # Once only, before the first M10 turn
```

Leave the [historical M8 checks](../scripts/m8/test_qualify_t3.py) and any previous reservations intact. The M10 launcher uses distinct environment variables and a distinct header. Journey analysis and fixed repair plans use no AI turn. The finding catalog entry checks the same Terra High requirement without enabling a new launcher.

Set the test project's worker and reviewer copies to Terra High before requesting the plan. Use Sol Medium for planning. Choose no fallback. The launcher checks the exact arguments and reserves a turn under a file lock before exec. Scheduled repairs share the feature transport. Use the recorded task type to report fixes separately. Never recreate, replace or reset the ledger. Read-only inspection is free. Reconcile a lost acknowledgement against the original thread. Duplicate titles, unrecognized operations, manual sends and starts beyond five are refused. Never bypass the gate. If an earlier procedure below cannot satisfy this policy, use its offline fixtures only.

Report the tested SHA, versions, session and turn counts, reservations without a confirmed result and any unverified provider metadata. Do not publish the private ledger or conversations.

### M11 product trial

The M11 trial used nine turns on its own ledger. The original five were followed by two authorized repair and review pairs. The trial is complete and no further starts are authorized. The [Linux launcher](../scripts/m11/qualify_t3.py) shares the file lock, route checks and reservation code above. M8 and M10 histories are independent. Run `python3 -B scripts/m11/test_qualify_t3.py` offline. The original setup used the [dedicated server](#scheduled-workers), subscription and a protected directory. Never point a live client at an unguarded launcher.

```sh
export AXIOM_M11_T3="$(command -v t3)"
export AXIOM_T3_PATH="$PWD/scripts/m11/qualify_t3.py"
export AXIOM_M11_LEDGER="$PRIVATE/m11.turns"
for role in plan feature review fix finding; do "$AXIOM_T3_PATH" catalog "$role" || exit 1; done
"$AXIOM_T3_PATH" init  # Once only for M11. Never run again after a restart.
```

The original five starts covered planning, two implementations and two independent reviews. For each authorized follow-up, a private launcher verified the entire preceding ledger prefix and allowed one scheduled repair followed by one independent review. The shared guard enforced caps of seven and then nine for those reservations only. The repository launcher retains its five-turn default. Stop and seek separate authorization before any further start. Follow the [product workflow](WORKFLOWS.md#new-software--m11) and [trial record](m11-product.md). Verify the journal, checkout and original T3 thread on any interruption. Offline examples and qualification profiles must never change user defaults.

### M12B installed feature trial

Use the [frozen protocol and observations](m12b.md). This trial has a separate six-start limit across all roles, branches, retries and restarts. Earlier ledgers remain closed. The [M12B guard](../scripts/m12b/qualify_t3.py) accepts the exact embedded loopback serve command under the worker policy. It preserves the supervised PID. A service start consumes no turn. A lost thread receipt still consumes its reservation. Run `python3 -B scripts/m12b/test_qualify_t3.py` offline first. No additional real turns are authorized by these instructions.

## Native CI

See [Windows CI timings and test partitions](m12e-windows-ci.md) for the independent desktop path, complete infrastructure coverage and per-attempt runner usage.

The [native workflow](../.github/workflows/native.yml) runs formatting, Clippy, locked tests and a locked build on Ubuntu 24.04 x64, Windows Server 2025 x64 and macOS 15 arm64. It runs on pull requests and pushes to `main` with read-only repository access. The smoke step opens the built desktop in the runner's graphical session (Xvfb on Ubuntu). It requires a nonzero layout rectangle from the Overview heading in the WebView, matching WebView metadata and missing-CLI setup guidance before and after a language switch, the expected OS and CPU architecture, and a clean exit within 30 seconds. The smoke script uses an isolated `AXIOM_DATA_DIR` and sets `AXIOM_T3_PATH` to an absent file in a temporary directory, so no installed T3 is queried. It prints captured desktop output in the job log. The smoke probe emits `AXIOM_SMOKE_STAGE` at launch, mount and navigation boundaries. These diagnostics cannot satisfy the rendering assertion. The probe watches DOM mutations, scheduling a three-second timeout for selectors and two seconds for metadata. WebView timers can be delayed. The outer 30-second process limit includes startup, navigation and exit. Before switching projects the probe checks that each edited request field has been rendered back from the draft and the selected repository has a grant. The restored draft must still match all three fields and the repository selection.

On Windows in GitHub Actions only, the smoke process requests software rendering with the WebView2 [test flag](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/webview-features-flags) `--disable-gpu`. Set `GITHUB_ACTIONS=true` for the Windows smoke command to reproduce that VM configuration. Ordinary desktop launches keep the system defaults. This check does not qualify hardware acceleration. Before mount, look for event loop initialization, native window creation before WebView construction, the first event loop pass and the first Dioxus render. The first pass alone does not establish WebView readiness.

To exercise delayed timers on a disposable copy, insert `const setTimeout = (cb, delay) => window.setTimeout(cb, Math.max(delay, 1000));` immediately inside the opening `try` in [the smoke probe](../apps/desktop/src/smoke.js). Rebuild and run the platform command below. This limits only the probe's timers. Require the full rendering marker and clean exit. For a negative control, replace its `#implementation-heading` selector with `#missing-smoke-heading`, rebuild, and require a missing-element diagnostic and a failed smoke command. Keep both injections out of the shipped probe.

For a separate project-switch regression, in the same disposable build delay only the request textareas’ synthetic `input` dispatch in `enter` by 400 ms with `window.setTimeout`. Leave `enter` itself free to return immediately. The draft must survive switching from project 4 to 3 and back. As a negative control clear the brief in the WebView immediately after `await switchTo(4, "draft")`. Expect the restored-field assertion to fail. Rebuild the unmodified probe in the primary checkout before recording acceptance.

To reproduce after building, use the commands below. On Linux, install `xvfb` and `xauth` or run from an existing graphical session without `xvfb-run`.

```text
# Ubuntu x64
xvfb-run -a python3 scripts/smoke_desktop.py target/debug/axiom-desktop linux/x86_64

# Windows x64
python scripts/smoke_desktop.py target/debug/axiom-desktop.exe windows/x86_64

# macOS arm64
python3 scripts/smoke_desktop.py target/debug/axiom-desktop macos/aarch64
```

The automated launch exercises layout, metadata and shutdown. Use the manual checks below for the translated copy, keyboard and window controls, display scaling and offline isolation.

## Manual desktop smoke check

1. Build with `cargo build --workspace --locked`. From a graphical session, run `cargo run --offline --locked -p axiom-desktop`. To check runtime isolation, launch the built executable from an empty directory in a fresh user profile with external networking disconnected. Keep loopback available for Dioxus Desktop's local WebView connection. Cargo's `--offline` flag only affects dependency access.
2. Expect Overview with zero projects and a project setup action. With no T3 CLI installed, expect inline setup guidance without a blocking prompt. Choose **Clarification** under **Local tools**. At a wide width, look for Request → Clarification → Result beside the inspector. At compact widths it becomes a list above the inspector. The request editor works offline and **Start thread** stays disabled. The system locale selects Italian for `it` and its regional variants. Missing or unsupported locales fall back to English. On Linux, try `LANGUAGE=it` and `LANGUAGE=fr` before the command.
3. Tab to the language button and press Enter. Check the translated text, switch away from the window and return. Confirm focus remains visible. Repeat at a narrow width and 200% display scale. Discovery uses static text without animations, including with reduced motion enabled.
4. Tab to **Close window** or **Chiudi finestra** and press Enter. Expect only the window process to exit. Repeat with the native close control. Reopen and use **Settings → Quit Axiom** to stop the local engine.

## Discovery checks

Run `cargo test --locked -p axiom-providers` for the [synthetic transcript](../crates/providers/tests/fixtures/t3-0.1.16.json), missing executable, Unicode path, unsupported command, timeout and malformed output cases. A launcher fixture uses Python 3 to verify that cancelling a discovery task stops its sleeping subprocess. These checks do not require a T3 installation or desktop libraries. Use the [live procedure](PROVIDERS.md#local-discovery) separately.

## Local clarification checks

The [wide English inspector](images/clarification-en.png) at 1,140 px and [compact Italian editor with keyboard focus](images/clarification-it.png) at 536 px show the WebView on [5c78cf0](https://github.com/SteoXX/Axiom/commit/5c78cf040872c09a9048d2295045c5efbd7f5284) with synthetic data. Changing the fixture question and rechecking cleared the draft and disabled submission. Rapid typing and keyboard checks passed.

- Run `cargo test --locked -p axiom-providers -p axiom-infrastructure`. The [v0.1.16 fixture](../crates/providers/tests/fixtures/clarification-0.1.16.json) exercises structured replies, mismatched identities and turns, native input, interrupted and failed runs. The [temporary database tests](../crates/infrastructure/tests/clarification.rs) exercise racing submissions, timeouts, model rejection, missing threads and reattachment after losing both acknowledgements. The backup test copies a closed profile to a fresh directory and checks the pending answer cannot be replayed. These checks are offline.
- For a live check, follow [local clarification](PROVIDERS.md#local-clarification) in an isolated profile. Record the SHA, OS, CLI and provider versions. Check one start, one send and two completed turns on one thread. Record whether the question and result reappear after separate restarts. Verify the result reflects the answer. Do not publish the messages, profile paths, account details or thread IDs.
- For a simulated UI check, use a test launcher as `AXIOM_T3_PATH` and a temporary absolute `AXIOM_DATA_DIR`. Return synthetic reports and hide acknowledgements after recording the launch and answer separately. Close and reopen the desktop after each. Check the original thread is restored without another dispatch. Draft an answer, recheck the thread and verify the editor is blank with submission disabled. Test Enter twice, paste, rapid typing, the language switch and keyboard focus at wide and compact widths.

## Linked environments

The native smoke test also checks that a missing launcher leaves the linked view unavailable in both languages with no local thread controls. Follow the [linked environment checks](LINKED.md) for synthetic selection, the real two-machine procedure and outstanding gates.

## Local feature isolation

Run `cargo test --locked -p axiom-infrastructure --test feature` with Git on PATH. The [fixture](../crates/infrastructure/tests/feature.rs) creates disposable repositories and SQLite databases, then substitutes a synthetic T3 provider. It compares staged index bytes, tracked and untracked files and HEAD in two dirty checkouts, exercises duplicate requests, collisions and a moving base, and simulates lost receipts. Cancellation, ignored files and replacement of a registered worktree must leave user work intact. Only [inspection of previous T3 isolation evidence](PROVIDERS.md#live-isolation-check) remains available.

## Deterministic suite

| Boundary | Positive case | Failure to induce |
| --- | --- | --- |
| Planning | One simple task and a valid fork/join | Invalid edge, cycle or unknown target |
| Scheduler | Parallel independent projects | Resource contention, exhausted quota and starvation |
| Policy | Defaults and scoped overrides | Retry exhaustion, stale approval and duplicate finding |
| Adapter | Structured event and answered question | Missing provider, unknown field and lost response |
| Git | Owned worktrees and dependent commits | Dirty original tree, conflict and changed base |
| Persistence | Upgrade and replay | Crash before acknowledgement and unsupported schema |
| Delivery | Exactly one authorized PR | Existing matching PR, wrong head and rejected merge |
| UI | Keyboard navigation and locale switch | Narrow screen, long text and disconnected T3 |

Use temporary Git repositories, a controllable clock, scoped synthetic provider transcripts and disposable test databases. Reorder or repeat events. Assert durable outcomes and observable behavior over internal call counts.

## Live qualification

- M1 records the actual T3 version, structured operations, human question, linked environment and reconnect behavior. Separate closing the UI, shutting down the local controller and stopping the T3 service.
- M2 records one authorized feature in a real test repository with a check that proves its behavior and one PR.
- M7 exercises multi-project work, a real recovery and one correction. Verify that no local substitute runs on a T3 outage.
- M9 runs the same adapter contract against every direct integration. A missing account is untested.
- For M12A follow the [native installation checklist](INSTALL.md#reproduce-the-checks) and [operating limits](OPERATIONS.md). Run the manual [packaging workflow](../.github/workflows/packaging.yml) on an exact revision. Keep test profiles separate and use zero live turns. Record installation, launch, local discovery, service policy, each agent role and linked execution separately. Restore a verified snapshot on a disposable profile and compare old receipts after restart.
- M12 covers Ubuntu x64, Windows 11 x64 and macOS arm64 with native builds, launch, clean installation, upgrade and removal. macOS Intel is optional pending evidence. Record OS, architecture, toolchain, package, signing status, checksums and screenshots.

Use artifacts without personal data, raw conversations or credentials. Record failed trials as well as successes. See the [benchmark protocol](BENCHMARKS.md).

## Desktop implementation checks

Run `cargo test --locked -p axiom-infrastructure --test feature --test candidate`. The real Git and SQLite fixtures use a synthetic worker. A missing command blocks the request. A missing binary, nonzero exit, timeout or a modified checkout never passes. The interruption tests lose each acknowledgement separately and compare the candidate and test side effects after two inspections.

Follow the [implementation workflow](WORKFLOWS.md#one-local-implementation) for live qualification. Use a disposable repository with existing behavior, a request to change it, regression tests and an independent external foreground checker. Save the original repository status and SHA. Start from the desktop and verify a single worker, a direct child of the original base, the changed files, a readable patch and the independent command's exit, duration and output. Reopen with the same profile. Check the same thread, SHA and result, count launches and test effects, then edit a tracked file in the disposable checkout. Expect the previous result to become stale. Never publish a profile, real thread reference, machine path or raw conversation.

The [English implementation form](images/implementation-en.png) at 1,450 px and [Italian compact layout](images/implementation-it.png) at 590 px use synthetic input in the Linux WebView. Tab moved through the repository, request, criteria and command in order. Switching languages and narrowing the window preserved the draft.

## Draft delivery

Run `cargo test --locked -p axiom-infrastructure` for the offline GitHub adapter fixtures and SQLite publication tests. Simulate lost push and create receipts, delayed visibility and restart. Confirm a stale approval or conflicting remote cannot publish. Verify the migration from version 3 grants no delivery permission. Use the [live draft procedure](WORKFLOWS.md#one-github-draft) only with explicit authorization for the selected project. Keep the resulting PR open for inspection.

## Planning

Run `cargo test --locked -p axiom-engine --test planning`, `cargo test --locked -p axiom-infrastructure --test planning` and `cargo test --locked -p axiom-providers threads::planning`. These offline tests cover single and branching graphs, contradictory scopes, missing coverage, unsupported targets, malformed replies, native prompts, competing starts and reopening after a lost receipt.

The Linux offline smoke checks the Sol Medium default, Sol High selection and isolation across project drafts. With the UI from `ec07178504b0374f67051cd37f731300882e78be` and the synthetic smoke fixture paused for capture, Space opened the picker and Escape retained Sol High in [English](images/planning-sol-high-en.png) and [Italian](images/planning-sol-high-it.png). Verify grants and launch consent separately with an eligible local project.

Use [Canvas](#scheduled-workers) to make an executable plan under the [live policy](#live-qualification-budget). The standalone example below produces a non-executable proposal.

### Standalone planning reference

For a separately authorized standalone test, follow the [T3 setup and billing guidance](PROVIDERS.md#local-clarification) with a dedicated, disposable local T3 project and a fresh absolute Axiom profile. Use the existing authorized Codex account only. The prompt forbids tools and edits. T3 may still have full access. The example supplies synthetic permissions and conventions without reading any checkout. Keep its output private. For these examples and legacy protocols the combined prompt must fit 8,192 bytes. Desktop plan review (protocol 3) allows 16,384 UTF-8 bytes including previous tasks and answers. Over-limit input must fail before reserving a launch or starting a turn. Read-only T3 discovery may already have run. Keep the saved answer and start a narrower request if necessary.

```sh
cargo build --locked -p axiom-infrastructure --example plan
sample=crates/infrastructure/examples/planning/simple.json
target/debug/examples/plan "$PROFILE" "$T3_PROJECT" "$sample" start sol
target/debug/examples/plan "$PROFILE" "$T3_PROJECT" "$sample" inspect sol
target/debug/examples/plan "$PROFILE" "$T3_PROJECT" "$sample" read sol
```

New qualification launches require `sol` (Sol Medium). The example accepts `sol-high` (Sol High) and `astra` (Astra High) only to inspect or read matching older sessions. There is no fallback. Repeat only `inspect` while running. The `read` command works offline. On `NativePending`, inspect the original thread in T3. After a lost receipt keep the same profile, sample, model and project. A duplicate start must fail. An absent or ambiguous thread requires reconciliation.

Expect one task for [simple](../crates/infrastructure/examples/planning/simple.json), a four-task fork and join for [complex](../crates/infrastructure/examples/planning/complex.json) and a blocking question for [ambiguous](../crates/infrastructure/examples/planning/ambiguous.json). Each sample has its own run ID. Confirm one planning turn per run, the same state after restart, coverage of every criterion and no checkout changes. Record the candidate SHA, platform, CLI version, model, result and failures without publishing raw output or identifiers.

## Project navigation

The [native WebView check](../apps/desktop/src/smoke.js) opens a [temporary fixture](../scripts/smoke_desktop.py) with two active projects, each with a running turn and a proposal. It explicitly recovers the projects, attaches separate T3 references and switches between request drafts and task inspectors. The proposals share task IDs so the check can detect a selection crossing project boundaries. These fixtures exercise navigation offline. They supply no evidence of provider execution.

The [English draft](images/nav-request-en.png) and [Italian missing and unreadable folders](images/nav-fail-it.png) show the Linux WebView at 1,480 px on local capture revision `0bbc0bc0ef85517004e462a61257685249b3add6`. The [Italian run inspector at 680 px](images/nav-compact-it.png) shows local capture revision `8f396dff69e1ccf7a8d432050477469defbe94f9`. The keyboard check used an offline copy of two recorded planning intents for synthetic requests. Both drafts and repository selections survived project switches. The run status is the last recorded state.

Run `cargo test --locked -p axiom-desktop` to exercise a Dioxus task that finishes after navigation unmounts its initiating panel. The tests also cover observation of cancelled turns and duplicate inspection guards. For a live check with an authorized local turn, open another project while waiting, edit its brief and return to the original tool. Check the original run ID and confirm no duplicate launch. Use the existing [local clarification checks](#local-clarification-checks) for account and thread verification.

For a keyboard check, use a temporary profile with two projects and disposable repositories.

1. In **Overview**, inspect open runs, repository origins and any waiting questions. Open a run and a task with the keyboard. Switch projects with **Active project** and choose a different task. Return and check the original task title, run ID and inspector. Repeat in a compact window.
2. Enter different briefs, criteria and conventions and select different repositories in **New request**. Switch languages and projects. Confirm the fields and checkboxes follow their project. Change a repository base in an idle project and verify its checkbox clears while the brief stays intact.
3. Move a disposable checkout, then reopen Overview. Check missing-folder guidance. On a separate disposable checkout, revoke access to its `.git` directory for the current test account and verify permission guidance. Restore access afterward. Verify T3 references stay labeled as linked and never receive local checkout status. Repeat offline in English and Italian.
4. Compare **History** and **Inbox** in each project. Only the explicit **All projects** choice should show unrelated questions when a project is selected. Restart and verify saved history returns while unsent request drafts are empty.

## Project catalog

Run `cargo test --locked -p axiom-infrastructure --test catalog` for the [temporary SQLite profiles and real Git checkouts](../crates/infrastructure/tests/catalog.rs). The suite upgrades a version 4 profile with active clarification and implementation records, reopens it after moving a checkout and checks that neither work nor registrations can be discarded. It covers duplicate paths across projects and archives, spaces, Unicode, symlinks where available, separate check profiles, opaque T3 references and byte preservation of the index, HEAD, configuration and working files. The version 5 migration test retains the original plan, blocks only the project with a pending planning turn and releases it after interruption. The infrastructure unit tests reject racing appends from all three work journals.

The native smoke test creates a project offline, switches language with a draft open, archives and restores the project, saves separate T3 references and commands, then confirms removal. No T3 operation is issued. For keyboard verification use an isolated profile and a disposable dirty checkout.

1. Open **Projects**, enter a name and save. Add two local repositories with different base branches and commands. Try adding an alias to another project. Expect a duplicate warning and the draft to remain editable.
2. Move one checkout outside the app. Refresh, select the unavailable checkout and enter its new absolute path. Save, relaunch and check the same profile and both repositories. Tab through the controls at compact width and switch to Italian.
3. With a matching unfinished implementation or a bound local T3 clarification, reopen the same profile. Check the active work link and disabled removal. Reopen the original workflow without launching a second turn. Resolve the original work before continuing.
4. Detach one repository, then archive, restore and remove the project. Verify both checkouts, local changes, remotes and saved work remain intact.

The [English inspector at 1,440 px](images/catalog-en.png) and [Italian layout at 590 px](images/catalog-it.png) show the Linux WebView with disposable local checkouts. The keyboard check exercised two projects, three local repositories, alias rejection and archive/restore.

## Project history and settings

Run `cargo test --locked -p axiom-engine settings` and `cargo test --locked -p axiom-infrastructure --test history --test m2_upgrade`. The [history tests](../crates/infrastructure/tests/history.rs) use a version 6 profile with two unfinished workflows, two projects, repeated runs, reused paths and T3 bindings, persisted filters and competing SQLite connections. The [frozen M2 profile](../crates/infrastructure/tests/m2_upgrade.rs) retains an unresolved answer and draft creation receipt, exact evidence, files and original row bytes through two opens. All tests are offline.

The native smoke test saves a history filter and reopens the view, rejects zero concurrency and checks the translated source of a capped setting. To verify manually with an isolated profile, follow these steps.

1. Select **Projects → Settings**. Set the user preference for agents per project to two, the project override to three and the next-run override to seven. Leave the global ceiling at five. Check that the preview resolves to five and identifies global concurrency as the source. Save each layer separately.
2. Start a permitted request bound to that project. Check the original run in **History**. Change the project override and verify the run still shows the recorded revision and values. Confirm the next-run override was consumed only once.
3. Save different filters on two projects. Close and reopen the same profile. Check the projects, filter values, run IDs and settings again in both languages. Reusing an old registration in another project must not transfer its history. Do not publish profile contents.

The [English settings preview at 1,600 px](images/settings-en.png) and [Italian run history at 1,440 px](images/history-it.png) show the Linux WebView at source revision `760cf6242dfdc5cc97f0222abb1bc41b34d1db39`. The two-project check used separate live planning launches with local T3 Code 0.1.16 and Codex CLI 0.178.0 (Sol Medium). Each completed one turn. Northstar returned a single proposed task in Autonomous mode with one attempt. Orchard requested clarification in Supervised mode. A global ceiling of four applied to both projects. Northstar's planning filter survived a restart and Orchard retained its own unfiltered history. The runs used synthetic inputs and dispatched no workers.

The version 6 import also exercises a reused request ID across different project briefs and a planning run that shares an earlier clarification UUID. The original snapshots, pending work without catalog membership and recorded identities remain recoverable after a new revision and another restart.

## Decisions

Run `cargo test --locked -p axiom-engine -p axiom-infrastructure --test decisions` and `cargo test --locked -p axiom-providers threads::planning`. Exercise all four modes with and without project merge authorization. Check that enabling confirmation for every plan applies in Full Autonomous and disabling it preserves Autonomous confirmation for complex work. Verify stale verification and review SHAs, missing required criteria and unresolved blocking findings each block delivery. The [journal tests](../crates/infrastructure/tests/decisions.rs) race two writers and restore the only accepted answer. They cover an older profile, stale owner, request, run, revision and candidate, malformed options and native pending work. Run `cargo test --locked -p axiom-infrastructure --test planning` for concurrent native prompt replacement before and during inspection. The native smoke script seeds two synthetic text questions in a temporary v5 profile. It checks draft isolation and focus restoration after viewing the original request offline.

For a live check, use the [planning procedure](#planning) with [the visual sample](../crates/infrastructure/examples/planning/visual.json). Set `AXIOM_DATA_DIR` to that private profile, open **Inbox** and compare the previews. Select the second choice by keyboard and enter additional context. Switch languages. Open the same question in a second window before saving the first answer, then try saving a different answer there. Verify one clarified snapshot, the original question and one answer on restart. No worker should start.

The [English view at 1,500 px](images/decision-en.png), [Italian view at 650 px](images/decision-it.png) and [stale answer](images/stale-answer.png) show Linux WebKitGTK at source revision `0cda255031c0bcd4c68055f6ff33e35b4f75002d`. The real T3 Code 0.1.16 planner used Codex CLI 0.178.0 with Sol Medium on the synthetic date-filter brief. The profile was upgraded from v7 with two projects, two recorded requests and different autonomy settings. Two desktop processes offline submitted different choices. Only the first answer was recorded, including the selected option and its additional context. The other project’s question remained pending. Native T3 prompts and link checks have simulated coverage only.

## Plan review

Run `cargo test --locked -p axiom-infrastructure --test planning` and `cargo test --locked -p axiom-providers threads::planning`. The [journal tests](../crates/infrastructure/tests/planning.rs) use temporary local Git repositories and simulated model replies. Verify atomic settings capture, stale registrations, concurrent launches, invalid dependencies, transitive invalidation, retained independent evidence, decline and restored approval. Run `cargo test --locked -p axiom-desktop planning::tests` for late launch recovery after unmount, registration-specific permissions and queued task selection while editing. The [desktop smoke check](../apps/desktop/src/smoke.js) also verifies offline generation stays unavailable and a legacy proposal opens read-only.

For an authorized live run choose Sol Medium explicitly. Follow [Review a local plan](WORKFLOWS.md#review-a-local-plan) with isolated checkouts and a dedicated T3 profile.

1. With default Autonomous settings, request a narrow formatter change. Verify a single task is accepted by policy. Enable **Always confirm plans** and verify a new run requires approval.
2. Select two repositories for a shared contract change. Narrow the write path in one and clear write access in the other. Check the impact labels, task scopes, checks, projected models and unavailable cost. Compare keyboard selection in the graph and list. Attempt a cycle and verify the error appears next to **Save revision**. Cancel and verify the message clears and the saved revision stays unchanged.
3. Approve, edit a dependency, and check that the changed task and descendants lose approval. Submit an old action from another window and expect a stale notice. Approve the new revision. Change project preferences, reopen offline and confirm the same revision and original policy. On a separate copy change a registration. Refresh the plan and verify the read-only warning and disabled approval.
4. Ask a task question. Confirm the original graph survives the answer. Count one new turn only after explicit continuation. Verify distinct thread titles and the same run, request, model, effort, permissions and settings. Check the disposable repositories for unexpected changes. Never publish private IDs or raw prompts.

## Scheduled workers

Run `cargo test --locked -p axiom-infrastructure --test planning review_tests` for the offline [scheduler](../crates/infrastructure/tests/review_tests/scheduler.rs) and [worker](../crates/infrastructure/tests/review_tests/worker.rs) checks. Use two writers, reduced project and global limits, a weighted waiting project, simulated lost receipts and real Git checkouts. Expect a single launch, the original thread after restart and no check for a change outside the approved scope.

The [limit checks](../crates/infrastructure/tests/review_tests/limits.rs) cover numeric changes masked by inherited global clamping. For fairness, submit eight later planning starts for the slot just released while an older scheduled worker waits. Check that the tentative starts roll back. After the worker finishes a later request can start. With two exclusive resources held by two other projects, grant a disjoint sibling run of the waiting project, reopen SQLite, then verify the older waiter still receives both resources before either holder can reacquire one.

For an authorized live check on Linux, set an absolute private `AXIOM_DATA_DIR` and a separate empty `T3CODE_HOME`. Use a trusted T3 0.1.16 installation, regular Codex CLI 0.178.0 with an existing ChatGPT login and Bubblewrap with temporary overlay support. Start [the local test profile](../scripts/serve_workers.py) using `python3 scripts/serve_workers.py` from outside the test checkout. Keep this process running. It refuses to replace an installed Codex policy. The temporary mount applies only to the launched server and its descendants. Native delegation is disabled with the two feature requirements and the Codex agent launch flag. The empty MCP allowlist also disables both T3 orchestration servers injected at thread creation. CLI launch overrides for those servers alone did not survive thread creation in a synthetic control. The worker adapter checks the recorded T3 server PID and start time through `t3 policy show` before launch. Never reuse the receipt with another server. Treat this dedicated profile as private. No paid fallback, settings edits, or new links are required.

1. Register a disposable, empty local T3 planning project. In Axiom add a separate synthetic repository on main, configure a deterministic command and grant one write prefix. Choose Sol Medium and ask for a single developer task with that command. The optional [headless example](../crates/infrastructure/examples/schedule.rs) can create the project and submit the same M4 request with `schedule plan FIXTURE.json`. It assigns Terra High worker and reviewer copies before freezing the request. Verify these assignments offline with `cargo test --locked -p axiom-infrastructure --example schedule`. Its input contains name, t3 project UUID, brief, conventions, criteria and repositories with path, checks and write arrays. Inspect the printed run with `schedule inspect RUN_UUID`.
2. From Runs open Plan review. Confirm the plan if necessary. Authorize the worker and command, then activate Run plan by keyboard. Check the original branch and task badge in both graph and list. Close Axiom after binding. Reopen the same profile and choose Reconcile and continue. Compare the original T3 thread and turn, the dedicated Git branch and detached verification HEAD. Expect one turn, a zero exit and no source checkout changes.
3. On an ordinary profile or a server with a different startup identity, verify the worker route stays unavailable. No provider launch is needed for this check. Other native systems currently exercise offline admission and recovery only.

Set `AXIOM_T3_WORKER_SLOTS` before starting the dedicated server to impose a smaller local provider pool. The default is five. This is a trusted operational limit, independent of subscription quota. Normal profiles and invalid or expired receipts cannot start workers. Declare the same exclusive names on every task that shares a resource, for example `port:8100,db:inventory,output:fixtures`. Check that the second project waits without consuming a slot. The driver rechecks external capacity releases with a capped delay. A lower ceiling allows existing turns to finish.

Reconcile an interrupted prelaunch reservation. Without a persisted T3 launch intent the client fences the original operation, frees the reservation and retains any checkout. Retry is an explicit new attempt under the same plan and budget. A lost launch receipt still holds capacity. Alter a verified worktree or its source branch, reopen the plan and verify the historical evidence remains visible while the task loses its verified status.

The [English](images/m5-worker-en.png) and [Italian](images/m5-worker-it.png) Linux captures show the running Word spacing task on Axiom `bcd6a60dbdb8410590d4ba86eedd271bb003fd76`. The real M4 planner on `2b670e736379d648009c61b4ea53145fdecab66c` supplied one automatic approval. A keyboard launch reserved two named resources and one slot of a two-slot dedicated T3 pool. After closing Axiom, T3 first showed the original thread running and then completed. One lease remained. On reopening, Reconcile and continue checked the same thread and independently ran `python3 -B check.py` on a detached copy of `63a331f29ca2c9ac0da491b01d5beb212a104659` (exit 0, 8 ms). The worker branch matched that candidate, its parent matched the unchanged source at `2cdd27fad23b69800104f03c816ca2298fd1ef49` and the only changed file was `src/label.py`. T3 reported one project thread and one user turn. SQLite integrity passed with zero active leases. This is single-worker evidence only.

The [two-project receipt](https://github.com/SteoXX/Axiom/pull/58#issuecomment-7806769356) applies to `6a75400f96a921cf9291062dd1b20b94e100e262`. To repeat it, run two independent one-task requests with different exclusive resources in the same profile. Switch projects while the first worker runs. Query the two bound threads using the public T3 CLI and record the time before and after each pair of reads. Require the original thread, branch, project, a single run, a single user turn, running status and an active run ID for each worker. Count the interval from the end of the first matching pair to the beginning of the last matching pair. Close Canvas during overlap, reopen it and reconcile. Verify the detached check and unchanged source for both projects. This exercise covers two independent runs. The dependent join belongs to #17.

For the standalone fairness regression, occupy two slots with a bound implementation and a clarification in progress. Queue a worker capped at one global slot. Complete either turn and try replacing it while the other remains running. The replacement must wait until the worker has its turn. Repeat with an expired worker receipt and an available planning turn. The queued worker cannot veto planning, but a second planning start must still respect the recorded ceiling. On provider loss, verify that the affected run retains its lease and diagnostic across project changes. An unrelated successful command must leave that diagnostic intact, including a pause on the affected run. Rename a previously verified source branch in the disposable repository. Expect the pass to become historical even if resolving the original ref fails.

With one confirmed standalone turn in a two-slot pool, queue a one-slot worker whose global limit is one and a second independent worker whose budget allows two. Lose the standalone inspection. After reopening, the first must still wait and the second can use the spare slot. A new matching running receipt restores the first worker’s place in line. Also test a running holder of resource x, an older waiter needing x and y, and a younger waiter needing y. Standalone planning can use the spare slot while both wait. When the holder finishes, the older task gets the next grant.

For the schema 11 check, copy a closed v10 profile with outstanding work. Open it with the current client, compare the original grant and worker receipts and verify that the v10 client now reports a newer schema without writing. Use the original v9 backup only before dispatch. Never replay a launch from a backup. During a standalone implementation lookup, request cancellation from another client and fail the lookup. Expect an occupied, unresolved turn. Repeat with a fresh observation of the same cancelled turn before the late failure arrives. The newer receipt takes precedence.

Fail the last worker qualification after saving launch intent but before calling T3. Expect a durable rejection, zero turns and a released slot. In a separate attempt lose the acknowledgement after invoking T3. Keep the reservation until the original turn is identified and settled.

For the Linux pool change regression, take a two-slot snapshot and replace the synthetic server and its receipt with a one-slot instance before reserving either task. Both obsolete grants must settle without invoking a thread. After explicit retry, the new snapshot admits at most one worker. A restart with equal capacity must also invalidate the old launch authority. The isolated fixture runs only the test CLI. Verify the process boundary separately with a missing executable, an input rejected before spawn, failure after creating the child, and a lost or malformed receipt.

## Integrated plans

Use the [dedicated profile](#scheduled-workers) with at least two slots and a synthetic repository. For offline qualification run `cargo test --locked -p axiom-infrastructure --test parallel --test planning`. The [journal](adr/014-integration.md) upgrades a closed v11 profile to v12. Verify the earlier client refuses the upgraded copy and that no migration launches a command.

1. Give the M4 planner four criteria and four independent registered commands. A defines a shared constant. B implements the backend and C implements a client in separate directories. Both read A and depend only on A. D reads the result and runs the integrated check after B and C. Review scopes, checks and dependencies. Approve this exact revision.
2. Open **Run plan** in Canvas. Separate exclusive names with commas. A bare name applies to every task. For independent ports use `B=port:8101, C=port:8102`. Share a name to serialize competing tasks. The port number must be canonical, nonzero and unique per task. The checker receives its reserved port in `AXIOM_TEST_PORT`, a private `AXIOM_TEST_DB`, build and temporary directories, and `AXIOM_REPO_<uuid_with_underscores>` for each scoped detached checkout.
3. Check both T3 turns by their original identifiers and record a common UTC interval with both active. Close and reopen Canvas, reconcile and count attempts. Check that the parent of each writer commit equals A, the two worker paths differ and both tips are ancestors of D's integrated revision. For distinct repositories verify the contract SHA in the producer's detached copy and the client's consumption receipt.
4. Dirty B's verification copy. Refresh and expect the original B and D receipts to become historical. Inspect the cause and retry the affected tasks with budget remaining. Require new check receipts. In a separate conflict fixture both original tips must remain reachable. Also combine three siblings with a conflict on the last join. Verify both displayed commits remain reachable through `refs/axiom/conflicts/`, including the intermediate merge. Check that a plan containing only verifiers asks for local check permission in both languages. Inspect each retained branch before resolving in a new approved request. Never reset a user's checkout.

The [two active writers](images/m5-parallel-it.png) and [integrated result](images/m5-integrated.png) were captured on Linux x64 at `8d9feac343f6b4b2beffd2cedf737de0cecaeeed` after a real M4 review in Canvas. T3 Code 0.1.16 and Codex CLI 0.178.0 ran gpt-6.2-sol medium with a two-slot dedicated pool. Seven paired observations recorded both original sessions active from 13:51:17.794 through 13:51:33.999 UTC on 2026-12-17. Canvas exited while both ran. Reconciliation retained one user turn per writer. Both had parent `2704e4adf68e06262848c13990eca6de48d95c91`. The two-parent merge `f715f8d282af5f4e1242f7ff1aa8f0ca62560aa9` passed the detached round-trip check in 9 ms. These captures belong to that revision only.

Use the [M5 .NET 11 fixture](../scripts/m5/README.md) to check a cross-repository client against an exact API contract revision, inject an independent project failure and exercise partial delivery. The [pilot report](benchmarks/m5/results.md) separates offline checks from real T3 observations.

## Independent candidate review

Run `cargo test --locked -p axiom-engine inspection`, `cargo test --locked -p axiom-providers threads::inspection` and `cargo test --locked -p axiom-infrastructure --test planning graph::inspection`. Check the first assessment, an interrupted launch, stale Git evidence, an independent confirmation, the two-attempt stop, and the composed revision after one writer changes. The workflow tests create temporary repositories and use simulated T3 replies. No production login or network is needed.

[Review evidence in English](images/m6-review-en.png), [Italian details](images/m6-review-it.png) and [the Inbox dispute](images/m6-dispute-it.png) show the Linux WebKitGTK desktop at `b02a443b16694c1db1c3c5e51da465dfa1707d8b`. The synthetic fixture pauses after the disputed assessment in the [receipt recovery test](../crates/infrastructure/tests/review_tests/graph/inspection.rs). Use Tab and Enter to open Runs, Plan review and Inbox. Expand the evidence and finding rows to compare the accepted test result and the contested defect. Switching languages keeps those rows open. The submitted brief and evidence remain in their original language.

## Graph publication

Run `cargo test --locked -p axiom-engine publication` and `cargo test --locked -p axiom-infrastructure publication`. Use the [simulated forge](../crates/infrastructure/tests/review_tests/graph/inspection/publication.rs) with temporary Git repositories. Drop the response to each write in turn. Reopen the journal, inspect the original destination, and verify one effect per action. Repeat with a changed branch, unavailable CI and a previously opened PR. Verify that only an opted-in Full Autonomous project can merge and that a second repository can remain blocked independently.

The [English](images/m6-delivery-en.png) and [Italian](images/m6-delivery-it.png) Linux WebKitGTK captures use the desktop built at `33e1e7ec7d0ac04544a65c68659b34af09e31b66`. Retain the synthetic manual-merge fixture after a successful branch check and PR creation. Use Tab and Enter to open Runs, Plan review and Preview locally. Expect the approved head, matching PR, passing CI and a manual merge explanation in each language. The PR and CI are simulated. No live GitHub write is needed for this check.

## Integrated M6 qualification

The [live receipt](https://github.com/SteoXX/Axiom/pull/64#issuecomment-7816776413) applies to `e44564ce27388126a6c0d6823cc38a3fd36ad6a9`. A temporary repository with no remotes returned the wrong singular file label. On Linux x64 the schedule example and a local driver linked against the production crates ran one approved writer, one registered command and one independent review through T3 Code 0.1.16 and Codex CLI 0.178.0.

| Role | T3 model and reasoning selection | User turns |
| --- | --- | ---: |
| Planning | gpt-6.2-sol high | 1 |
| Implementation | gpt-6.2-sol medium | 1 |
| Review | gpt-6.2-sol medium | 1 |

The ledger recorded three starts. Each of three distinct threads had one completed run and one user message. T3 showed the requested model and effort. Provider-internal execution identity, token usage, remaining quota and billing were unavailable.

Only `src/label.py` changed. The detached `python3 -B check.py` verified counts 0, 1, 2 and 11 on `75435e3056aec554078f8c40bcffbd180ad715c8` with exit 0. Review recorded no findings. The local delivery preview required independent review and left automatic merge off. SQLite integrity passed. No fixer, re-review, publication or direct Codex comparison ran.

The [English](images/m6-live-en.png) and [Italian](images/m6-live-it.png) captures show that saved result reopened offline on `8c3e1382671be0d61fd5707b0f414b55c235f7e7`. Repairs, disputed findings, recovery and GitHub effects were exercised with deterministic fixtures. Later changes were checked offline without repeating the live scenario.

## Background engine

Run `cargo test --locked -p axiom-background` and `cargo test --locked -p axiom-infrastructure --lib`. The process tests use temporary profiles, local IPC and fake or missing provider executables. The [Unix clarification test](../crates/background/tests/reattach.rs) drops the only client while a scripted CLI waits at the launch barrier. It checks the original operation, one launch, the same engine instance, a recovered question and a rejected start while paused. The desktop smoke check pauses and resumes through native WebView controls and shuts down its disposable engine before deleting the profile.

For manual checks, use an absolute private `AXIOM_DATA_DIR` and an absolute, absent `AXIOM_T3_PATH`. Open the desktop twice. Change **Pause all starts** in one window and check the other reflects it. Minimize to keep the UI connected. Close a window to detach while coordination continues. Neither action cancels a run. Reopen the same profile to reconnect. An individual pause blocks future grants for that run. Cancel withdraws queued work and records the request against active leases. Only a confirmed terminal observation can settle a potentially active provider session.

**Stop engine** persists a global pause, stops admission and drains accepted work. The window stays available for inspection. **Quit Axiom** also closes the initiating window after shutdown. Other windows show a disconnected engine. An interrupted or unconfirmed stop needs inspection. Restart with **Start or reconnect** or open the application again, then resume explicitly. To stop the selected profile without a window, invoke `axiom-desktop --quit-engine` with that profile's environment. No startup service or tray is required. Power loss interrupts local steps and cannot stop a turn already owned by an external provider.

## Interruption recovery

Run the engine and journal tests on an isolated profile. All provider replies and GitHub actions in these tests are synthetic.

```sh
cargo test --locked -p axiom-background --test reattach --test process
cargo test --locked -p axiom-infrastructure --test recovery --test clarification --test feature
cargo test --locked -p axiom-infrastructure --test planning restart_
cargo test --locked -p axiom-infrastructure --test planning publication
```

The [worker process tests](../crates/background/tests/active/mod.rs) hold a foreground check while a second client tries to recover the same worker. The second observation is refused and the original check completes once. Another fixture reopens a paused engine with a completed turn and verifies that the pending local verification retains its lease and Inbox guidance.

The Unix process fixture kills the background engine after T3 records a start and before Axiom receives its receipt. It delays the original lookup and checks that new admission waits. After reconnect, temporary outage and duplicate matching threads keep the same operation in the Inbox. A separate case loses the receipt without killing the engine and checks that the Inbox updates during normal operation. In both cases a matching original reply settles the intent, and the fixture verifies a single start.

The lost review receipt fixture in [pinned checks](../crates/infrastructure/tests/review_tests/graph/inspection/pinned.rs) uses a real two-parent merge. Inspect the saved commit, history, worker inputs and patch. Recovery must not run `merge-tree`, `commit-tree` or `update-ref`. The [missing checkout test](../crates/infrastructure/tests/review_tests/worker.rs) rejects dismissal during an outage, observes the original completed turn and then dismisses only the diagnostic. The failed receipt and relocated files remain available.

The journal fixtures reopen earlier schemas, interrupt a commit or integrated check between writes, move a worker checkout, cancel a task through an outage and drop replies to push, pull request creation and merge. They compare the original operation, exact candidate and review budget. A foreign branch or PR head cannot settle an intent. The standalone draft fixture confirms a push without starting a PR from recovery. Live T3, live GitHub and an operating system reboot require separate qualification.

## Desktop alpha interaction checks

Use the [native walkthrough and gallery](design/alpha/README.md) to check GTK accessibility, keyboard focus, fork and join layout, 200% scale, reduced motion, language switching, engine reconnection and window reopening with an offline profile. The ignored seed only writes into an explicitly supplied empty fixture directory.

Run `cargo test --locked -p axiom-infrastructure --test decisions` for concurrent answers, expiration, archive and historical elapsed time. Run `cargo test --locked -p axiom-infrastructure --test planning parallel_writers_share_the_committed_contract` to verify that two sibling worktrees and a subsequent retry show only their own operation, files and evidence. The smoke check also switches from graph to list and back, follows a task into Changes and verifies that a read-only proposal cannot acquire execution permissions.

## Agent profiles

Run the following offline checks. The [engine suite](../crates/engine/tests/profiles.rs) tests immutable roles, bindings and nested grant intersections. The [journal cases](../crates/infrastructure/tests/review_tests/profiles.rs) cover races, restart, migration from v18, retained definitions and limits. Provider fixtures exercise exact configuration and receipt matching without login.

```sh
cargo test --locked -p axiom-engine --test profiles
cargo test --locked -p axiom-infrastructure --test planning review_tests::profiles
cargo test --locked -p axiom-providers
python3 -B scripts/m8/test_qualify_t3.py
```

The [native smoke](../apps/desktop/src/smoke.js) opens Agents on a synthetic project with no T3 executable. Check all twelve immutable roles, duplicate Developer, reject a zero start timeout, change the network permission and switch languages. Save, assign and confirm the warning before launch. Reset and compare the copy and original. For a keyboard walkthrough use the [alpha fixture](design/alpha/README.md#reproduce) and open Agents with the command menu. Tab to Developer, press Enter, duplicate and inspect the file scope and tool checkboxes. Compare the [English catalog](design/m8/agents-en.png) and [Italian editor](design/m8/tools-it.png). Verify Runs still shows the recorded revision after resetting a copy. Imported runs must report that a snapshot is unavailable.

## Model routing

Run `cargo test --locked -p axiom-engine --test routing` and `cargo test --locked -p axiom-infrastructure --test planning` with synthetic provider observations. Check all six modes, different permutations, missing measurements, exhausted quota, context, target and billing denials. Verify stored selections for planning, work, corrections and review survive restart. Changing the project must leave previously reviewed grants intact. No provider account is required.

In a temporary project open **Agents → Model routing**. Choose Custom with an empty list and verify save is disabled. Put Terra High before Sol Medium, save and open New request. Planning should retain its explicit Sol Medium selection while the two other roles prefer Terra High. Check the alternatives using only the keyboard. A disabled tool in the assigned profile should block an otherwise eligible route. Check the Italian controls and restore Automatic. The desktop smoke covers the custom choice in a disposable profile.

## Run analytics

Run `cargo test --locked -p axiom-engine --test analytics`, `cargo test --locked -p axiom-infrastructure --test planning`, `cargo test --locked -p axiom-background` and `cargo test --locked -p axiom-desktop analytics`. Check two windows saving the same observation, a cross-project change, migration of an existing profile and an unconfirmed turn reopened without another start. Compare the number of receipts, retries, corrective tasks and local checks with the original workflow. Unknown cost must survive aggregation and JSON export.

In a temporary profile, open Analytics, change the provider filter and inspect a run. Open a routing decision from the keyboard. Record active seconds as measured, then estimated. Verify that only the matching subtotal changes, and clearing the entry restores unknown. Reopen to check persistence. Export and inspect the new local file. The native smoke requires rejection of a negative duration, a measured 42-second entry, exactly one export, explicit units and absence of fixture paths, identifiers and private text. The values in screenshots are synthetic. They are not live qualification results.

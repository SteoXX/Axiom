# Product contract

## From first launch to delivery

The shell opens offline with an empty project list. A setup check distinguishes Git, an available harness, a T3 connection, and optional GitHub authorization. Only actions needing a missing capability are disabled. T3 Code is required for all AI execution while M9 is on hold. Local deterministic checks remain available offline.

1. Create a project and attach one or more local repositories. For linked work, select a target supplied by T3. Show branch, existing changes, active runs and check commands per repository.
2. Enter a request with criteria, attachments and optional constraints. Pick a [workflow](WORKFLOWS.md), or inspect the suggested one. A draft can be edited without running an agent.
3. Review a proposed plan when the selected mode requires it. Each task exposes its model, destination, dependencies, expected evidence and billing class. Display unavailable estimates honestly.
4. Follow work in the pipeline. Pause prevents new dispatch. Cancellation requests a stop and preserves recoverable work. Independent tasks may continue while a decision waits.
5. Inspect a concise result with accepted criteria, failing or skipped checks, PR links, changes and open concerns. A Git-only project can retain a candidate without publishing.

## Autonomy

[One-request automation](adr/028-feature-automation.md) can join an eligible local plan to execution and bounded independent review. Plan-only remains the default. The operator sees the destinations, limits and allowed actions, can withhold the additional grant and can revoke it while active. No mode or saved profile grants permission to run by itself. The [workflow audit](m12c.md#intervention-audit) describes other entry points.

| Mode | Plan | Routine work | Delivery |
| --- | --- | --- | --- |
| Assisted | Confirm | Confirm major stages | Confirm publication and merge |
| Supervised | Confirm | Continue within plan | Confirm delivery and merge |
| Autonomous (default) | Confirm complex or consequential plans | Ask only for material ambiguity, limits or missing permission | May open a preauthorized PR. Confirm merge |
| Full Autonomous | Continue within explicit policy | Same hard limits | Merge only with project opt-in and current passing gates |

A plan is complex if it creates a product, spans independent repositories, changes a shared contract with downstream impact or introduces consequential data changes. Explain the classification and allow stricter project settings. No mode authorizes new paid usage or broader permissions implicitly.

## Decision inbox

A question includes the request, affected task, blocking reason, recommended option, alternatives, consequences and a free-text answer. A visual decision includes comparable previews. Persist an answer once, tied to the exact plan or candidate revision. Expired questions explain what changed. If T3 owns a prompt that cannot be answered through a public interface, offer a link to the original thread and show the pending state until confirmed.

The [desktop inbox](../apps/desktop/src/inbox.rs) reads the latest planning decisions from the private profile. Use **View original task** to inspect prerequisites, repository scope, outputs, checks and request criteria, or **View original request** for planner questions. **Back to question** returns focus to the same control and keeps the draft. Choose an option with optional context or write another answer. A visual alternative uses labelled fields arranged side by side or vertically. Changing questions clears the draft. Changing language keeps the draft and the original question text. Saving an answer leaves planning paused until the plan is updated.

For a native T3 question, use **Open in T3 Code** when the authenticated project listing supplies an exact thread link. Otherwise search for the displayed title in T3 and match the project and thread IDs. Resolve it in T3, then use **Check original thread**. A missing or ambiguous observation leaves the decision pending. Background work alone keeps the run active without asking for input. See [ADR 011](adr/011-decisions.md).

The [autonomy policy](../crates/engine/src/decisions/policy.rs) evaluates each requested action against frozen run preferences and current limits. A denied permission, unapproved paid usage or exceeded limit blocks the action. Material ambiguity requires clarification in every mode. Autonomous always asks for confirmation on complex or consequential plans. **Always confirm plans** adds confirmation in any mode, including Full Autonomous. Publication and merge also need verification covering all required criteria for the current candidate, applicable review, resolution of all blocking findings and pending effects, an allowed destination and passing branch rules. Full Autonomous can skip human merge confirmation only when both the frozen settings and current project grant allow it. The policy returns a decision and never issues a delivery command.

## Project lifecycle

Create, edit, archive, reattach and remove catalog entries. Removal cannot delete source directories, remote repositories or unfinished work. Offer a recovery path for missing folders. Multiple projects run concurrently under shared [limits](QUALITY.md).

## New product

Start from an empty catalog project. A Git checkout is optional until the build. Save the idea first, add known requirements and indicate whether a visual interface is needed. A saved draft works offline. Authorizing one planning turn lets T3 use the project's local binding or register an empty directory in the private Axiom profile. Check subscription access first. Only the original thread can settle a pending generation.

Resolve the grouped questions in the product view or Inbox. Choices show their consequences and the planner's recommendation. An answer records a decision. A new planning turn requires its own authorization. Review the proposed specification, stack and alternatives. Inspect each milestone's scope, commands, criteria, requirements and predecessors. Edit the proposal, reject it with a reason or request a new revision. Approval requires coverage of the supplied fields, resolution of open decisions and an accepted design for a visual product.

The [product journal](adr/024-products.md) retains earlier decisions and approvals. A changed requirement affects the increments mapped to that field and their dependents. Review mappings before approval, especially shared requirements. A model can misunderstand a dependency. A new plan must be approved before further development.

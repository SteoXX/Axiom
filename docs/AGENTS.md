# Agent profiles and model selection

These are roles available to the product. For instructions on contributing to this repository, see [the root guide](../AGENTS.md).

| Profile | Primary output |
| --- | --- |
| Orchestrator | Proposed decomposition, coordination rationale and escalation |
| Product Analyst | Criteria, ambiguities and product decisions |
| Architect | Contracts, dependencies and design tradeoffs |
| Researcher | Relevant repository context and source references |
| Developer | Scoped implementation and tests |
| Frontend Developer | UI changes and interaction evidence |
| Backend Developer | Domain and API changes with integration tests |
| UI/UX Designer | Comparable layouts, states and design decisions |
| QA Engineer | Reproduction, acceptance scenarios and evidence |
| Code Reviewer | Independent findings against a fixed candidate |
| Integrator | Combined revision, conflicts and integration report |
| Release Manager | Packaging and delivery proposal |

A role is a reusable configuration. It does not imply a running model. One worker can implement a small change. The Rust engine retains final control of limits, dependencies and external actions.

## Profile editor

Display name, icon, purpose, instructions, preferred and fallback models, reasoning setting, skill and MCP bindings, file scope, tools, billing class, deadlines, budget, target preference and delegation depth. Support duplicate, reset, override and custom profiles. Preserve the built-in baseline. Show the effective settings before launch and pin the selected revision in the run.

Project conventions may suggest tools and profiles. They cannot expand user permissions. A delegated child inherits the intersection of parent and project permissions, the same hard ceilings and its remaining budget. Session scopes should include only the relevant artifacts.

### Using project profiles

Before assigning roles, check **Settings → Setup and diagnostics**. Local AI reachability and project worker eligibility are separate checks. Planning, implementation workers and independent reviews require the [dedicated Linux service](PROVIDERS.md#dedicated-linux-service). The displayed slots describe a local policy limit. They cannot establish account access, available quota or approval for any task. Windows and macOS retain offline project tools and inspection but cannot start these profiled agents. Linked environments remain a handoff to T3 Code.

Open **Agents** in a selected, active project. Choose one of the twelve templates and **Duplicate**, or choose **New** for a custom developer profile. Edit its purpose, instructions and model pairs. Each model choice includes a reasoning level. Use one relative file prefix, skill ID or MCP server ID per line. Keep secrets out of these fields. **Save revision** updates the copy for future runs. **Reset to built-in** restores the original role definition as a new revision. Both preserve the original template and every recorded run.

Assign the saved profile to planning, implementation and fixes, or independent review. The three cards show current assignments. **New request → Agents** previews the selected revisions and restrictions. The planner's explicit model must match a configured preference. **Runs** and **Pipeline** read the original [frozen profiles](adr/020-agent-profiles.md) even after a project edit. The separate local tools retain their original routes. An older run without a snapshot says so.

The timeout bounds receipt of a launch acknowledgement (1–30 seconds). The launch budget covers a role's reservations across a run. Zero forbids a start. Depth is limited by the project and run policy. Scheduled corrections consume the same worker allowance. All planning profiles require the dedicated local T3 worker policy to enforce delegation limits. This currently limits new project launches to a qualified Linux server. Existing threads remain inspectable. Local T3 can store but cannot enforce narrower file and tool permissions, arbitrary skill or MCP bindings, paid routes or linked dispatch. Affected launches are blocked. The provider has no per-file sandbox. The engine still checks the approved task scope before accepting work.

## Routing

1. Filter by target, available adapters, tool support, context, access, billing consent, capacity and observable quota. A remote assignment must retain the selected linked T3 target.
2. Prefer the least complex eligible team. For shared files or uncertain contracts, serialize work. For independent tasks estimate the saved time after integration.
3. Rank remaining choices by task type, cost, latency, success on similar tasks and profile preference. Until enough data exists, use explicit project rules and stable tie-breaking.
4. Save the selected route, reason, rejected alternatives and missing measurements. Recheck eligibility on fallback. No silent move to paid APIs or a different machine.

| Execution profile | Preference among eligible options |
| --- | --- |
| Automatic (default) | Adjust to task, uncertainty and prior results |
| Economy | Favor low measured consumption |
| Balanced | Trade elapsed time against cost and quality |
| Performance | Minimize expected time to a verified result |
| Maximum Quality | Favor demonstrated success and independent checks |
| Custom | Use explicit rules inside the same ceilings |

A subscription without reported cost is recorded as unknown or included usage, never as measured zero. Cost and quota estimates must display their source and age.

### Choosing a project policy

Open **Agents → Model routing**. Choose an execution profile and inspect the configuration for each role. **Custom** uses only the listed choices. Add a model and effort pair, move it with the arrow buttons or remove it. Select **Save routing**. A separate opt-in permits the named alternative in a profile if its preferred choice is excluded. It grants no additional target or billing permission. The explicit planning model still applies. Open **New request → Model routing** for the preview with the actual planning selection and project history. A changed policy applies to future runs.

All six modes use the same [eligibility checks and recording rules](adr/021-routing.md). The current adapter offers local T3 subscription routes only. Configuration, adapter readiness and model access are separate observations. Access, context window, quota and cost can be unknown. If a minimum context is required, unknown capacity cannot satisfy it. Exhausted observed quota excludes the choice. A model rejection after dispatch requires an explicit new decision. An uncertain launch may only be inspected.

**Runs** and **Pipeline** show routing decisions. Expand a revision or operation, then a model for recorded availability, tools, capacity, billing and measurements. Smaller scores rank first. Only compare dimensions reported for every eligible model. The relative rank counts how many eligible choices are better on that dimension. Cost and elapsed time favor lower values. Quality favors higher successful completion rates. Use at least three observed outcomes per project, role, repair class and model. The duration includes the interval through terminal observation and can include local checks. It is not a provider latency measurement.

| Mode | Cost rank weight | Time rank weight | Quality rank weight |
| --- | ---: | ---: | ---: |
| Automatic, single-scope implementation | 1 | 1 | 1 |
| Automatic, integration, correction or review | 0 | 1 | 4 |
| Economy | 16 | 1 | 4 |
| Balanced | 1 | 1 | 1 |
| Performance | 1 | 16 | 4 |
| Maximum Quality | 1 | 4 | 16 |

Automatic treats integration roles, multiple repositories and joins of more than one predecessor as higher uncertainty. Its quality weight increases on these tasks. The execution consent lists the choices by task. Custom uses the position in the ordered list. A configured preference takes precedence over weighted ranking. Ties follow Sol Medium, Terra High, Sol High and Astra High. Worker and review transports support the first two pairs. Stable ordering preserves Sol Medium in an empty project. A cost input uses millionths of a US dollar per task. Quota uses remaining turns. Each measure retains source and age at selection. An unavailable amount stays unknown.

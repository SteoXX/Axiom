//! Read-only overview. No schedule grant, evidence revalidation or provider
//! launch is reconstructed by this projection.
use super::*;
use crate::pipeline::{self, Eligibility};
use axiom_engine::{
    history::Workflow,
    profiles::Slot,
    scheduler::{Provider, TaskState},
    settings::Limit,
};

#[derive(PartialEq, Clone)]
struct Activity {
    project: ProjectId,
    name: String,
    pending: usize,
    project_limit: u16,
    global_limit: u16,
    runs: Vec<Work>,
}

#[derive(PartialEq, Clone)]
struct Work {
    run: RunId,
    title: Option<String>,
    workflow: Workflow,
    state: Status,
    recovery: bool,
    role: Option<Slot>,
    planning_model: Option<axiom_engine::planning::Model>,
    tasks: Vec<MonitoredTask>,
}

#[derive(PartialEq, Clone)]
struct MonitoredTask {
    id: TaskId,
    name: String,
    state: TaskState,
    supplemental: bool,
}

// Keep every open run, plus the most recent result for each project.
// A finished planning turn can still contain only proposals.
fn include(status: Status, seen_result: &mut bool) -> bool {
    matches!(status, Status::Active | Status::Waiting) || !std::mem::replace(seen_result, true)
}

async fn read(provider: Provider) -> Result<Vec<Activity>, Error> {
    let db = journal().await?;
    let catalog = db.catalog().await.map_err(|_| Error::Storage)?;
    let decisions = db.inbox(None).await.map_err(|_| Error::Storage)?;
    let stops = db.budget_inbox(None).await?;
    let disputes = db
        .disputed_reviews(None)
        .await
        .map_err(|_| Error::Storage)?;
    let recovery = db.recovery_inbox(None).await.map_err(|_| Error::Storage)?;
    let verification = db
        .verification_inbox(None)
        .await
        .map_err(|_| Error::Storage)?;
    let mut rows = Vec::new();
    for project in catalog.projects.into_iter().filter(|p| !p.archived) {
        let id = project.id;
        let product = db.product(id).await.map_err(|_| Error::Storage)?;
        let product_pending = crate::product::needs_decision(&product);
        let pending = usize::from(product_pending)
            + decisions.iter().filter(|d| d.context.project == id).count()
            + stops.iter().filter(|d| d.project == id).count()
            + disputes
                .iter()
                .filter(|d| d.candidate().input.project == id)
                .map(|d| d.dispute_count())
                .sum::<usize>()
            + recovery.iter().filter(|d| d.project == Some(id)).count()
            + pipeline::verification::pending_count(&verification, Some(id));
        let settings = db.settings(id).await?.effective().map_err(Error::Invalid)?;
        let mut runs = Vec::new();
        let mut seen = false;
        let plans = db.execution_plans(id).await?;
        for entry in db.history(id).await?.entries {
            let run = entry.run;
            let recovering = recovery
                .iter()
                .any(|r| r.project == Some(id) && r.target.run() == run && !r.terminal);
            if !recovering && !include(entry.status, &mut seen) {
                continue;
            }
            let mut work = Work {
                run,
                title: entry.request.brief,
                workflow: entry.request.workflow,
                state: entry.status,
                recovery: recovering,
                role: None,
                planning_model: None,
                tasks: vec![],
            };
            if work.workflow == Workflow::Planning
                && let Some(g) = plans.iter().find(|g| g.input.run == run)
            {
                if g.input.project != id {
                    return Err(Error::Stale);
                }
                if g.state.pending() {
                    work.role = Some(Slot::Planner);
                    work.planning_model = Some(g.model);
                }
                if let Some(schedule) = db
                    .schedule(run, &provider)
                    .await
                    .map_err(|_| Error::Storage)?
                {
                    if schedule.project != id {
                        return Err(Error::Stale);
                    }
                    if db
                        .review(run)
                        .await
                        .map_err(|_| Error::Storage)?
                        .is_some_and(|r| r.pending())
                    {
                        work.role = Some(Slot::Reviewer);
                    }
                    for task in schedule.tasks {
                        let definition = tasks(g).iter().find(|t| t.id == task.id);
                        if matches!(task.state, TaskState::Active(_))
                            && definition
                                .is_some_and(|t| axiom_engine::execution::writer(t).is_some())
                        {
                            work.role.get_or_insert(Slot::Worker);
                        }
                        let name = definition
                            .map(|t| t.title.clone())
                            .unwrap_or_else(|| task.id.to_string());
                        work.tasks.push(MonitoredTask {
                            supplemental: g.plan().is_some_and(|p| p.supplemental(&task.id)),
                            id: task.id,
                            name,
                            state: task.state,
                        });
                    }
                }
            }
            runs.push(work);
        }
        if pending > 0 || !runs.is_empty() {
            rows.push(Activity {
                project: id,
                name: project.name,
                pending,
                runs,
                project_limit: settings.limits[&Limit::ProjectAgents].value,
                global_limit: settings.limits[&Limit::GlobalAgents].value,
            });
        }
    }
    Ok(rows)
}

#[component]
pub(super) fn Monitor(
    language: Language,
    discovery: Report,
    navigate: EventHandler<WorkspaceView>,
    refreshed: Signal<u64>,
) -> Element {
    let mut catalog = use_context::<Signal<catalog::State>>();
    let sessions = use_context::<Sessions>();
    let pool = pipeline::use_pool(discovery);
    let activity = use_resource(move || {
        crate::lifecycle::epoch();
        refreshed.read();
        let (eligibility, provider) = Eligibility::project(
            *discovery.state().read(),
            *pool.state().read(),
            pool.read().clone(),
        );
        async move { read(provider).await.map(|rows| (rows, eligibility)) }
    });
    let jump = EventHandler::new(
        move |(project, run, task): (ProjectId, Option<RunId>, Option<TaskId>)| {
            let Some(session) = sessions.existing(project) else {
                return;
            };
            if catalog.peek().busy || catalog.peek().needs_refresh() {
                return;
            }
            catalog.write().choose(project);
            if catalog.peek().current().map(|p| p.id) != Some(project) {
                return;
            }
            let mut focus = session.focus;
            if let Some(run) = run {
                focus.write().run = Some(run);
                focus.write().task = task.map(|id| (run, id));
                navigate.call(WorkspaceView::Pipeline);
            } else {
                focus.write().decision = None;
                navigate.call(WorkspaceView::Inbox);
            }
        },
    );
    let l = language;
    let snapshot = activity.read();
    let (rows, eligibility) = match snapshot.as_ref() {
        Some(Ok(data)) => data,
        Some(Err(error)) => {
            return rsx! {p {class:"notice",role:"alert","{l.history_error(*error)}"}};
        }
        None => return rsx! {small {role:"status","{l.catalog().loading}"}},
    };
    if rows.is_empty() {
        return rsx! {};
    }
    rsx! {
        section {class:"monitor",aria_label:l.workspace().all_projects,
            h2 {"{l.workspace().all_projects}" small {{l.translated("Open runs and latest result","Esecuzioni aperte e ultimo risultato")}}}
            div {class:"monitor-grid",
                for row in rows {
                    {{
                        let id=row.project;
                        rsx!{
                            article {class:"workspace-block monitor-project",key:"{id}","data-monitor":"{id}",
                                div {class:"monitor-top",
                                    strong {"{row.name}"}
                                    button {class:"text-link",onclick:move |_|jump.call((id,None,None)),
                                        "{l.view(WorkspaceView::Inbox)} · {row.pending} →"
                                    }
                                }
                                small {{l.translated("Next run · agent limits","Prossima esecuzione · limiti agenti")}" · {row.project_limit} "
                                    {l.translated("project","progetto")}" / {row.global_limit} "{l.translated("global","globali")}}
                                for work in &row.runs {
                                    {{
                                        let run=work.run;
                                        rsx!{
                                            div {class:"monitor-work",key:"{run}",
                                                button {"data-monitor-run":"{run}",onclick:move |_|jump.call((id,Some(run),None)),
                                                    strong {"{work.title.as_deref().unwrap_or(l.workflow(work.workflow))}"}
                                                    if work.recovery {
                                                        span {class:"run-status status-Waiting","{l.recovery().check} →"}
                                                    } else {
                                                        span {class:"run-status status-{work.state:?}","{l.run_status(work.state)} →"}
                                                    }
                                                }
                                                if let Some(role)=work.role && !work.recovery { small {"T3 Code · {l.slot(role)}"
                                                    if let Some(model)=work.planning_model {" · {l.model(model)}"}
                                                }}
                                                for task in &work.tasks {
                                                    {{
                                                        let target=task.id.clone();
                                                        let name=if task.supplemental { l.profile_control_title(&task.id) } else { &task.name };
                                                        rsx!{button {key:"{task.id}",class:"monitor-task",onclick:move |_|jump.call((id,Some(run),Some(target.clone()))),
                                                            span {"{name}"}
                                                            small {{eligibility.label(l,task.state)}}
                                                        }}
                                                    }}
                                                }
                                            }
                                        }
                                    }}
                                }
                            }
                        }
                    }}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_closed_history_is_truncated() {
        let mut seen = false;
        let shown = [
            Status::Active,
            Status::Failed,
            Status::Finished,
            Status::Waiting,
            Status::Active,
        ]
        .into_iter()
        .filter(|s| include(*s, &mut seen))
        .collect::<Vec<_>>();
        assert_eq!(
            shown,
            [
                Status::Active,
                Status::Failed,
                Status::Waiting,
                Status::Active
            ]
        );
    }
}

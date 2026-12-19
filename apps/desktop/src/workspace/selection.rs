//! A window preference only. Restoring IDs never starts work, opens a local
//! tool or restores a grant. Each destination checks its current journal.
use super::*;
use axiom_engine::ids::PlanId;
use std::{fs, io::Write};
use tokio::sync::watch;

const FILE: &str = "desktop-selection-v1";

#[derive(Clone, PartialEq)]
struct Selection {
    project: ProjectId,
    view: WorkspaceView,
    focus: Focus,
}

impl Selection {
    fn encode(&self) -> String {
        let run = self.focus.run;
        let task = self
            .focus
            .task
            .as_ref()
            .filter(|(r, _)| Some(*r) == run)
            .map(|(_, task)| task);
        let id = self.focus.decision;
        let view = match self.view {
            WorkspaceView::Pipeline => "pipeline",
            WorkspaceView::Changes => "changes",
            WorkspaceView::Runs => "runs",
            WorkspaceView::Product => "product",
            WorkspaceView::Defects => "defects",
            WorkspaceView::Analytics => "analytics",
            WorkspaceView::Inbox => "inbox",
            _ => "overview",
        };
        format!(
            "{} {view} {} {} {} {}",
            self.project,
            run.map_or("-".into(), |r| r.to_string()),
            task.map_or(".".into(), |t| t.to_string()),
            id.map_or("-".into(), |i| i.plan.to_string()),
            id.map_or("-".into(), |i| i.sequence.to_string())
        )
    }

    fn decode(value: &str) -> Option<Self> {
        let mut parts = value.split_ascii_whitespace();
        let project = ProjectId::parse(parts.next()?).ok()?;
        let view = match parts.next()? {
            "pipeline" => WorkspaceView::Pipeline,
            "changes" => WorkspaceView::Changes,
            "runs" => WorkspaceView::Runs,
            "product" => WorkspaceView::Product,
            "defects" => WorkspaceView::Defects,
            "analytics" => WorkspaceView::Analytics,
            "inbox" => WorkspaceView::Inbox,
            "overview" => WorkspaceView::Overview,
            _ => return None,
        };
        let run = match parts.next()? {
            "-" => None,
            id => Some(RunId::parse(id).ok()?),
        };
        let task = match parts.next()? {
            "." => None,
            id => Some((run?, TaskId::try_from(id.to_owned()).ok()?)),
        };
        let decision = match (parts.next()?, parts.next()?) {
            ("-", "-") => None,
            (plan, sequence) => Some(DecisionId {
                plan: PlanId::parse(plan).ok()?,
                sequence: sequence.parse().ok()?,
            }),
        };
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            project,
            view,
            focus: Focus {
                run,
                task,
                decision,
            },
        })
    }
}

fn save(value: String) -> std::io::Result<()> {
    let Some(dir) = profile_path() else {
        return Ok(());
    };
    let temp = dir.join(format!(".{FILE}-{}", RunId::new()));
    let mut file = fs::File::create_new(&temp)?;
    let result = file.write_all(value.as_bytes());
    drop(file);
    if let Err(e) = result.and_then(|_| fs::rename(&temp, dir.join(FILE))) {
        let _ = fs::remove_file(temp);
        return Err(e);
    }
    Ok(())
}

pub(crate) fn use_selection(
    mut catalog: Signal<catalog::State>,
    mut selected: Signal<WorkspaceView>,
    sessions: &Sessions,
) {
    let restored = use_resource(|| async {
        tokio::task::spawn_blocking(|| {
            let path = profile_path()?.join(FILE);
            if fs::metadata(&path).ok()?.len() > 512 {
                return None;
            }
            Selection::decode(&fs::read_to_string(path).ok()?)
        })
        .await
        .ok()
        .flatten()
    });
    let (writer, changes) = use_hook(|| watch::channel(None::<String>));
    use_future(move || {
        let mut changes = changes.clone();
        async move {
            while changes.changed().await.is_ok() {
                let Some(value) = changes.borrow_and_update().clone() else {
                    continue;
                };
                let _ = tokio::task::spawn_blocking(move || save(value)).await;
            }
        }
    });
    let mut initialized = use_signal(|| false);
    let known = sessions.clone();
    // Allocate restored signals in Canvas, where they survive navigation.
    if !initialized()
        && let Some(Some(saved)) = restored.read().as_ref()
        && let Some(project) = catalog.read().data.project(saved.project)
    {
        sessions.for_project(project);
    }
    use_effect(move || {
        let Some(saved) = restored.read().as_ref().cloned() else {
            return;
        };
        if catalog.read().busy || catalog.read().error.is_some() {
            return;
        }
        if !initialized() {
            if catalog.peek().data.projects.is_empty() {
                return;
            }
            initialized.set(true);
            if *selected.peek() == WorkspaceView::Overview
                && let Some(saved) = saved
                && let Some(session) = known.0.borrow().iter().find(|s| s.project == saved.project)
            {
                let mut focus = session.state.focus;
                catalog.write().choose(saved.project);
                focus.set(saved.focus);
                selected.set(saved.view);
                return;
            }
        }
        let Some(project) = catalog.read().current().map(|p| p.id) else {
            return;
        };
        let sessions = known.0.borrow();
        let Some(session) = sessions.iter().find(|s| s.project == project) else {
            return;
        };
        let value = Selection {
            project,
            view: selected(),
            focus: (session.state.focus)(),
        }
        .encode();
        if writer.borrow().as_ref() != Some(&value) {
            writer.send_replace(Some(value));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_is_typed_scoped_and_never_opens_tools() {
        let run = RunId::new();
        let mut saved = Selection {
            project: ProjectId::parse("43000000-0000-4000-8000-000000000001").unwrap(),
            view: WorkspaceView::Pipeline,
            focus: Focus {
                run: Some(run),
                task: Some((run, TaskId::try_from("join".to_string()).unwrap())),
                decision: Some(DecisionId {
                    plan: PlanId::new(),
                    sequence: 3.try_into().unwrap(),
                }),
            },
        };
        assert!(Selection::decode(&saved.encode()).as_ref() == Some(&saved));
        assert!(Selection::decode(&saved.encode().replace("join", "<bad>")).is_none());
        assert!(Selection::decode(&saved.encode().replace("pipeline", "implementation")).is_none());
        saved.focus.task = Some((run, TaskId::try_from("-".to_owned()).unwrap()));
        assert!(Selection::decode(&saved.encode()).as_ref() == Some(&saved));
        saved.view = WorkspaceView::Implementation;
        saved.focus.run = Some(RunId::new());
        let next = Selection::decode(&saved.encode()).unwrap();
        assert_eq!(next.view, WorkspaceView::Overview);
        assert!(next.focus.task.is_none());
    }
}

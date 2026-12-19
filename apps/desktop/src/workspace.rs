//! Project-local navigation state lives for the lifetime of this desktop.
//! The database remains authoritative for work, history and permissions.
mod navigation;
mod request;
mod runs;
mod selection;
pub(crate) use navigation::Frame;
pub(crate) use request::RequestDraft;
pub(crate) use selection::use_selection;

use crate::{
    canvas::WorkspaceView,
    catalog,
    discovery::{DiscoveryPanel, Report},
    history::{Page, ProjectPage},
    messages::Language,
    profile_path,
};
use axiom_engine::{
    catalog::{Catalog, Project, Repository},
    clarification::{self, ProjectId},
    decisions::DecisionId,
    history::Error,
    ids::RunId,
    planning::TaskId,
    provider::Readiness,
};
use axiom_infrastructure::SqliteJournal;
use dioxus::prelude::*;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Focus {
    pub run: Option<RunId>,
    pub task: Option<(RunId, TaskId)>,
    pub decision: Option<DecisionId>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Session {
    pub draft: Signal<RequestDraft>,
    pub product: crate::product::Editor,
    pub viewport: Signal<crate::plan_graph::Viewport>,
    pub planning: Signal<bool>,
    pub analysis: Signal<crate::defects::Analysis>,
    pub focus: Signal<Focus>,
}

struct SavedSession {
    project: ProjectId,
    repositories: Vec<Repository>,
    state: Session,
}

#[derive(Clone, Default)]
pub(crate) struct Sessions(Rc<RefCell<Vec<SavedSession>>>);

impl Sessions {
    pub(crate) fn existing(&self, id: ProjectId) -> Option<Session> {
        self.0
            .borrow()
            .iter()
            .find(|saved| saved.project == id)
            .map(|saved| saved.state)
    }

    // Called only during the Canvas render, so both signals belong to that
    // persistent scope. A late event always edits the original project's draft.
    pub(crate) fn for_project(&self, project: &Project) -> Session {
        let mut sessions = self.0.borrow_mut();
        if let Some(saved) = sessions.iter().find(|saved| saved.project == project.id) {
            return saved.state;
        }
        let session = Session {
            draft: Signal::new(RequestDraft::default()),
            product: crate::product::Editor::new(),
            viewport: Signal::new(crate::plan_graph::Viewport::default()),
            planning: Signal::new(false),
            analysis: Signal::new(crate::defects::Analysis::Idle),
            focus: Signal::new(Focus::default()),
        };
        sessions.push(SavedSession {
            project: project.id,
            repositories: project.repositories.clone(),
            state: session,
        });
        session
    }

    // A repair can keep a repository ID while changing its target, base or
    // checks. Require a fresh selection for that registration.
    pub(crate) fn reconcile(&self, catalog: &Catalog) {
        self.0.borrow_mut().retain_mut(|saved| {
            let Some(project) = catalog.project(saved.project) else {
                return false;
            };
            if saved.repositories != project.repositories {
                saved
                    .state
                    .draft
                    .write()
                    .retain_unchanged(&saved.repositories, &project.repositories);
                saved.repositories.clone_from(&project.repositories);
            }
            true
        });
    }
}

pub(crate) async fn journal() -> Result<SqliteJournal, Error> {
    crate::open_journal(&profile_path().ok_or(Error::Storage)?)
        .await
        .map_err(|e| match e {
            clarification::Error::NewerSchema => Error::NewerSchema,
            _ => Error::Storage,
        })
}

// T3 reports server reachability separately. Its CLI cannot verify the
// provider account or billing, which still require an explicit check.
pub(crate) fn ready(discovery: Report) -> bool {
    matches!(discovery.read().as_ref(), Some(Ok((d, true))) if d.server == Readiness::Ready)
}

#[component]
pub(crate) fn Empty(
    language: Language,
    discovery: Report,
    catalog: Signal<catalog::State>,
    navigate: EventHandler<WorkspaceView>,
) -> Element {
    let copy = language.workspace();
    rsx! {
        section { class: "workspace empty",
            h1 { "{language.view(WorkspaceView::Overview)}" }
            div { class: "empty-prompt",
                if catalog.read().busy {
                    p { role: "status", "{language.catalog().loading}" }
                } else if let Some(error) = catalog.read().error {
                    p { role: "alert", class: "notice", "{language.catalog_error(error)}" }
                } else {
                    h2 { "{copy.first}" }
                    p { "{copy.first_hint}" }
                    if !catalog.read().data.unassigned.is_empty() {
                        p { class: "notice", "{language.catalog().unassigned}" }
                    }
                }
                button { class: "primary", disabled: catalog.read().busy, onclick: move |_| navigate.call(WorkspaceView::Projects),
                    "{language.catalog().new_project}"
                }
            }
        }
        DiscoveryPanel { language, discovery, busy: false }
    }
}

#[component]
pub(crate) fn ProjectInbox(
    language: Language,
    discovery: Report,
    project: Option<ProjectId>,
    initial: Option<DecisionId>,
    focus: Option<Signal<Focus>>,
    open_run: EventHandler<crate::inbox::RunTarget>,
) -> Element {
    let mut all = use_signal(|| false);
    let scope = if all() { None } else { project };
    rsx! {
        if project.is_some() {
            label { class: "inbox-switch",
                input { r#type: "checkbox", checked: all(), onchange: move |e| all.set(e.checked()) }
                "{language.workspace().all_projects}"
            }
        }
        for key in [scope] {
            crate::inbox::Inbox { key: "{key:?}", language, discovery, project: scope, open_run, focus:if all(){None}else{focus}, initial: if all() { None } else { initial } }
        }
    }
}

#[component]
pub(crate) fn ProjectScreen(
    language: Language,
    discovery: Report,
    current: WorkspaceView,
    project: Project,
    session: Session,
    navigate: EventHandler<WorkspaceView>,
) -> Element {
    use_context_provider(|| crate::planning::Busy(session.planning));
    let mut focus = session.focus;
    use WorkspaceView::*;
    match current {
        Product => rsx! {
            crate::product::Studio { project, language, discovery, editor: session.product,
                track:move |run|{let mut f=focus.write();f.run=Some(run);f.task=None;drop(f);navigate.call(Pipeline);}
            }
        },
        Defects => rsx! {
            crate::defects::Defects { key:"{project.id}",project, language, analysis: session.analysis,
                track:move |run|{focus.write().run=Some(run); navigate.call(Runs);},
                open: move |run| { focus.write().run = Some(run); navigate.call(Review); }
            }
        },
        Analytics => {
            rsx! { crate::analytics::Analytics { project:project.id, name:project.name, archived:project.archived, language, focus, navigate } }
        }
        Agents => rsx! { crate::agents::Agents {project:project.id, language, discovery} },
        History | Settings => rsx! {
            ProjectPage { language, project: project.id, archived: project.archived, name: project.name,
                page: if current == History { Page::History } else { Page::Settings },
                back: move |_| navigate.call(Projects)
            }
        },
        Request => rsx! {
            request::NewRequest { project, language, discovery, navigate, draft: session.draft, review:move |run| {
                focus.write().run=Some(run); navigate.call(Review);
            } }
        },
        Review if focus.read().run.is_some() => rsx! {
            if let Some(run)=focus.read().run {
                crate::planning::Review { project, run, language, discovery, focus,
                    back:move |_|navigate.call(Runs),
                    inbox:move |id|{focus.write().decision=Some(id); navigate.call(Inbox);}
                }
            }
        },
        _ => rsx! {
            runs::Dashboard { project, language, discovery, viewport:session.viewport, focus: session.focus, navigate, current }
        },
    }
}

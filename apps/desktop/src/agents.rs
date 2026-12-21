//! Project agent editor. Only the engine can accept a new project revision.
mod editor;
mod labels;
mod restrictions;

use crate::{
    canvas::WorkspaceView,
    discovery::Report,
    messages::Language,
    workspace::{journal, ready},
};
use axiom_background::workflows::{Command, Reply};
use axiom_engine::{clarification::ProjectId, ids::RunId, planning::Model, profiles::*};
use dioxus::prelude::*;
use editor::{Editor, tool_names};
pub(crate) use restrictions::{Recorded, Restrictions};

#[component]
pub(crate) fn Agents(project: ProjectId, language: Language, discovery: Report) -> Element {
    let mut source = use_resource(move || async move {
        journal()
            .await
            .map_err(|_| Error::Storage)?
            .profiles(project)
            .await
    });
    let lang = language;
    rsx! {
        section {class:"workspace agents",
            style {{include_str!("agents/style.css")}}
            div {class:"workspace-title",
                div {h1 {"{lang.view(WorkspaceView::Agents)}"}
                    p {{lang.translated("Choose profiles for this project’s next runs.", "Scegli i profili per le prossime esecuzioni del progetto.")}}
                }
                if !ready(discovery) {span {class:"agents-offline", "{lang.workspace().offline}"}}
            }
            match source.read().as_ref() {
                None => rsx!{p {role:"status", "{lang.catalog().loading}"}},
                Some(Err(error)) => rsx!{
                    p {class:"notice",role:"alert","{lang.agent_error(*error)}"}
                    button {onclick:move |_|source.restart(),"{lang.workspace().refresh}"}
                },
                Some(Ok(catalog)) => rsx!{Library{project,language,initial:catalog.clone()}}
            }
        }
    }
}

#[component]
fn Library(project: ProjectId, language: Language, initial: Catalog) -> Element {
    let mut catalog = use_signal(move || initial);
    let mut active = use_signal(|| catalog.peek().selected(Slot::Planner).id);
    let mut busy = use_signal(|| false);
    let mut issue = use_signal(|| None);
    let mut saved = use_signal(|| false);
    let mut generation = use_signal(|| 0u64);
    let current = catalog.read();
    let revision = current.revision;
    let profile = current
        .profiles
        .iter()
        .find(|p| p.id == active())
        .unwrap_or_else(|| current.selected(Slot::Planner));
    let id = profile.id;
    let locked = busy();
    let submit = EventHandler::new(move |change: Change| {
        if *busy.peek() || catalog.peek().revision != revision {
            return;
        }
        busy.set(true);
        issue.set(None);
        saved.set(false);
        let appended = matches!(change, Change::Duplicate(_) | Change::Create(..));
        spawn(async move {
            let result = match crate::lifecycle::submit(Command::Profiles(
                project,
                revision,
                Box::new(change),
            ))
            .await
            {
                Ok(Reply::Profiles(r)) => *r,
                _ => Err(Error::Storage),
            };
            match result {
                Ok(next) => {
                    if appended && let Some(p) = next.profiles.last() {
                        active.set(p.id);
                    }
                    catalog.set(next);
                    saved.set(true);
                }
                Err(error) => issue.set(Some(error)),
            }
            busy.set(false);
        });
    });
    let mut choose = move |selected| {
        if !*busy.peek() && *active.peek() != selected {
            active.set(selected);
            saved.set(false);
            issue.set(None);
        }
    };
    let reload = move |_| {
        if *busy.peek() {
            return;
        }
        busy.set(true);
        spawn(async move {
            let result = async {
                journal()
                    .await
                    .map_err(|_| Error::Storage)?
                    .profiles(project)
                    .await
            }
            .await;
            match result {
                Ok(next) => {
                    catalog.set(next);
                    saved.set(false);
                    issue.set(None);
                    generation += 1;
                }
                Err(error) => issue.set(Some(error)),
            }
            busy.set(false);
        });
    };
    let lang = language;
    let custom = current.profiles.len() - Role::ALL.len();
    let selected = Slot::ALL
        .into_iter()
        .filter(|s| current.selected(*s).id == id)
        .collect::<Vec<_>>();
    rsx! {
        div { class:"agent-assignments", "data-agents-revision":"{revision}",
            for slot in Slot::ALL {
                {{
                    let agent=current.selected(slot);
                    let key=agent.id;
                    rsx!{
                        button { key:"{slot:?}", disabled:locked, "data-slot":"{slot:?}", "data-model":editor::model_key(agent.definition.preferred), aria_pressed:key==id,
                            onclick:move |_| choose(key),
                            span {class:"agent-symbol","{agent.definition.icon}"}
                            div {
                                small {"{lang.slot(slot)}"}
                                strong {"{lang.agent_name(agent)}"}
                                if !agent.definition.supported(slot) {
                                    small {class:"notice",{lang.translated("Launch blocked","Avvio bloccato")}}
                                } else {
                                    small {{agent.definition.preferred.map(|m|lang.model(m)).unwrap_or_else(||lang.translated("Run selection","Scelta della richiesta"))}}
                                }
                            }
                            code {"v{agent.revision}"}
                        }
                    }
                }}
            }
        }
        crate::routing::Routing {project,language,pins:current.pins()}
        div {class:"agent-layout",
            div {class:"agent-library",
                div {class:"agent-toolbar",
                    h2 {{lang.translated("Profiles","Profili")}}
                    button {id:"agent-new",disabled:locked, onclick: move |_|{
                        let role=Role::Developer;
                        let mut definition=role.definition();
                        definition.name=lang.translated("Custom agent","Agente personalizzato").into();
                        definition.purpose=lang.agent_role(role).1.into();
                        submit.call(Change::Create(role,definition));
                    },{lang.translated("+ New","+ Nuovo")}}
                }
                for builtin in [false,true] {
                    if builtin || custom>0 {
                        small {class:"eyebrow", if builtin {{lang.translated("Built-in","Predefiniti")}} else {{lang.translated("Project profiles","Profili del progetto")}}}
                        for entry in current.profiles.iter().filter(|p| p.builtin==builtin) {
                            {{
                                let key=entry.id;
                                rsx!{
                                    button {key:"{key}",class:"agent-row",disabled:locked,aria_pressed:key==id,
                                        "data-template":"{entry.builtin}", "data-role":"{entry.role:?}",
                                        onclick: move |_|choose(key),
                                        span {class:"agent-symbol","{entry.definition.icon}"}
                                        strong {"{lang.agent_name(entry)}"}
                                        if !entry.builtin {code {"v{entry.revision} · " {key.to_string()[..6].to_owned()}}}
                                    }
                                }
                            }}
                        }
                    }
                }
            }
            div {class:"agent-detail",
                div {class:"agent-toolbar",
                    small {role:"status",
                        if locked {"{lang.catalog().loading}"}
                        else if saved() {{lang.translated("Saved","Salvato")}" · "}
                        if !locked {{lang.translated("Catalog","Catalogo")}" r{revision}"}
                    }
                    button {id:"agent-refresh",class:"text-link",disabled:locked,onclick:reload,"{lang.workspace().refresh}"}
                }
                if let Some(error)=issue() { p {role:"alert",class:"notice","{lang.agent_error(error)}"} }
                for current in [profile] {
                    Editor {key:"{id}-{revision}-{generation}",language, profile:current.clone(),selected:selected.clone(),locked,submit}
                }
            }
        }
    }
}

/// Only a legacy generation or an inherited preference uses the original
/// worker default. An unsupported profile must never preview a local fallback.
pub(crate) fn selection(
    language: Language,
    g: &axiom_engine::planning::Generation,
    slot: Slot,
    fix: bool,
) -> &'static str {
    match g.routing(slot, fix) {
        Ok(Some(decision)) => {
            return decision.chosen.map_or_else(
                || language.agent_error(Error::Unsupported),
                |m| language.model(m),
            );
        }
        Err(_) => return language.agent_error(Error::Unsupported),
        Ok(None) => {}
    }
    match g.agent(slot) {
        Ok(pin) => language.model(
            pin.and_then(|p| p.profile.definition.preferred)
                .unwrap_or(Model::SolMedium),
        ),
        Err(_) => language.agent_error(Error::Unsupported),
    }
}

pub(crate) fn task_choice(
    l: Language,
    g: &axiom_engine::planning::Generation,
    task: &axiom_engine::planning::Task,
) -> &'static str {
    match g.routing(Slot::Worker, false) {
        Ok(Some(preview)) => preview
            .for_task(task)
            .chosen
            .map_or_else(|| l.agent_error(Error::Unsupported), |m| l.model(m)),
        _ => selection(l, g, Slot::Worker, false),
    }
}

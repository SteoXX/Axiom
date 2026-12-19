//! A project can inspect evidence offline. Only the background engine can
//! admit the selected, registered local checks.
mod records;
mod repairs;

use crate::{
    canvas::{WorkspaceView, spawn_for_tool},
    catalog::location,
    messages::Language,
    workspace::journal,
};
use axiom_background::workflows::{Command, Reply};
use axiom_engine::{
    catalog::{Project, Repository, Target},
    clarification::ProjectId,
    defects::{Error, Observation, Outcome, Source},
    ids::{RepositoryId, RunId},
};
use dioxus::prelude::*;
use std::collections::BTreeSet;

fn repository_name(target: &Target) -> String {
    if let Target::Local(path) = target
        && let Some(name) = path.file_name()
    {
        return name.to_string_lossy().into_owned();
    }
    location(target)
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Analysis {
    Idle,
    Running,
    Finished(Result<(), Error>),
}

fn launch(
    mut state: Signal<Analysis>,
    project: ProjectId,
    repo: Repository,
    commands: Vec<String>,
) {
    if commands.is_empty() || *state.peek() == Analysis::Running {
        return;
    }
    state.set(Analysis::Running);
    spawn_for_tool(state, async move {
        let reply =
            crate::lifecycle::submit(Command::Analyze(project, Box::new(repo), commands)).await;
        let result = match reply {
            Ok(Reply::Analysis(result)) => result,
            Err(axiom_background::Error::Paused | axiom_background::Error::Reconciling) => {
                Err(Error::Denied)
            }
            _ => Err(Error::Uncertain),
        };
        state.set(Analysis::Finished(result));
    });
}

fn message(l: Language, state: Analysis) -> &'static str {
    match state {
        Analysis::Idle => "",
        Analysis::Running => l.translated("Analyzing the selection in the background…", "Analisi della selezione in background…"),
        Analysis::Finished(Ok(())) => l.translated("Analysis complete. Review the results below.", "Analisi completata. Controlla i risultati qui sotto."),
        Analysis::Finished(Err(Error::Invalid | Error::Denied)) => l.translated("Analysis stopped. Check the registered commands and engine status.", "Analisi interrotta. Controlla i comandi registrati e lo stato del motore."),
        Analysis::Finished(Err(Error::Stale | Error::Unavailable)) => l.translated("Check the local repository, base revision and test executable. Refresh the project.", "Controlla il repository locale, la revisione di base e il comando di test. Aggiorna il progetto."),
        Analysis::Finished(Err(Error::Storage | Error::Uncertain)) => l.translated("Completion is uncertain. Check the saved results and any running processes before starting again.", "Completamento incerto. Controlla i risultati salvati e i processi attivi prima di riavviare l’analisi."),
    }
}

#[component]
fn Checks(
    project: ProjectId,
    repository: Repository,
    language: Language,
    analysis: Signal<Analysis>,
) -> Element {
    let l = language;
    let mut selected = use_signal(BTreeSet::<String>::new);
    let count = selected.read().len();
    let running = analysis() == Analysis::Running;
    let mut seen = BTreeSet::new();
    let checks: Vec<_> = repository
        .registration
        .checks
        .iter()
        .filter(|cmd| seen.insert(cmd.as_str()))
        .cloned()
        .collect();
    let run = {
        let commands = checks.clone();
        move |_| {
            let chosen = commands
                .iter()
                .filter(|cmd| selected.peek().contains(*cmd))
                .cloned()
                .collect();
            launch(analysis, project, repository.clone(), chosen);
        }
    };
    rsx! {
        fieldset {class:"journey-checks", disabled:running,
            legend {{l.translated("Registered checks", "Verifiche registrate")}}
            for command in checks {
                label {key:"{command}",
                    input {r#type:"checkbox", checked:selected.read().contains(&command),
                        onchange:{
                            let name = command.clone();
                            move |event: FormEvent| {
                                if event.checked() { selected.write().insert(name.clone()); }
                                else { selected.write().remove(&name); }
                            }
                        }
                    }
                    code {"{command}"}
                }
            }
        }
        button {id:"journey-run", class:"primary", onclick:run, disabled:running||count==0,
            {l.translated("Analyze selected", "Analizza selezione")} " · {count}"
        }
    }
}

#[component]
fn Journeys(project: Project, language: Language, analysis: Signal<Analysis>) -> Element {
    let l = language;
    let mut selected = use_signal(|| None::<RepositoryId>);
    let local: Vec<_> = project
        .repositories
        .iter()
        .filter(|r| matches!(r.registration.target, Target::Local(_)))
        .collect();
    let current = local
        .iter()
        .find(|r| Some(r.id) == selected())
        .or_else(|| local.first());
    let state = analysis();
    rsx! {
        section {class:"journeys", aria_labelledby:"journey-heading",
            h2 {id:"journey-heading", {l.translated("Analyze user journeys", "Analizza i percorsi utente")}}
            if let Some(repo) = current {
                p {{l.translated(
                    "Choose trusted offline checks that use synthetic data. They run with your permissions in disposable copies of the committed base. Suspected defects are checked twice.",
                    "Scegli verifiche offline affidabili con dati sintetici. Vengono eseguite con i tuoi permessi su copie temporanee della revisione di base. I possibili difetti vengono verificati due volte."
                )}}
                label {class:"journey-repo",
                    {l.translated("Local repository and branch", "Repository locale e ramo")}
                    select {value:"{repo.id}", title:"{location(&repo.registration.target)}", disabled:state==Analysis::Running,
                        onchange:move |event| selected.set(RepositoryId::parse(&event.value()).ok()),
                        for entry in &local {
                            option {key:"{entry.id}", value:"{entry.id}", title:"{location(&entry.registration.target)}",
                                "{repository_name(&entry.registration.target)} · {entry.registration.base}"
                            }
                        }
                    }
                }
                for registration in [*repo] {
                    Checks {key:"{registration:?}", project:project.id, repository:registration.clone(), language, analysis}
                }
            } else {
                p {id:"journey-unavailable", {l.translated(
                    "Register a local repository and its journey checks in Projects. Linked repositories cannot run local checks.",
                    "Registra un repository locale e le verifiche dei percorsi in Progetti. I repository collegati non possono eseguire verifiche locali."
                )}}
            }
            if state != Analysis::Idle {
                if matches!(state, Analysis::Finished(Err(_))) {
                    p {role:"alert", class:"notice", "{message(l, state)}"}
                } else {
                    p {role:"status", "{message(l, state)}"}
                }
            }
        }
    }
}

#[component]
pub(crate) fn Defects(
    project: Project,
    language: Language,
    analysis: Signal<Analysis>,
    open: EventHandler<RunId>,
    track: EventHandler<RunId>,
) -> Element {
    let l = language;
    let id = project.id;
    let mut page = use_signal(|| 0usize);
    let mut source = use_resource(move || {
        crate::lifecycle::epoch();
        analysis.read();
        let number = page();
        async move {
            journal()
                .await
                .map_err(|_| Error::Storage)?
                .observation_page(id, number, None)
                .await
        }
    });
    let results = source.read();
    rsx! {
        section {class:"workspace defects",
            style {{include_str!("defects/style.css")}}
            div {class:"workspace-title",
                div {h1 {"{l.view(WorkspaceView::Defects)}"}
                    p {"{project.name} · " {l.translated("Analysis never starts repairs or files public issues.", "L’analisi non avvia correzioni e non apre segnalazioni pubbliche.")}}
                }
                button {class:"text-link", id:"defect-refresh", onclick:move |_| source.restart(), "{l.workspace().refresh}"}
            }
            if !project.archived {
                crate::reported::ReportForm {key:"{id}",project:project.clone(),language,changed:move |_|{ page.set(0); source.restart(); }}
                Journeys {project:project.clone(), language, analysis}
            }
            match results.as_ref() {
                None => rsx! {p {role:"status","{l.catalog().loading}"}},
                Some(Err(_)) => rsx! {p {class:"notice", role:"alert", {l.translated("Could not load saved observations. Refresh to check again.", "Impossibile caricare le osservazioni salvate. Aggiorna per riprovare.")}}},
                Some(Ok(results)) => rsx! {
                    div {class:"defect-log",
                        h2 {{l.translated("Results", "Risultati")}}
                        if results.entries.is_empty() {
                            p {{l.translated("No observations on this page.", "Nessuna osservazione in questa pagina.")}}
                        } else {
                            p {role:"status", {l.translated("Confirmed defects", "Difetti confermati")} " · {results.confirmed}   /   "
                                {l.translated("All observations", "Osservazioni totali")} " · {results.total}"
                            }
                            if !project.archived {
                                repairs::Choose {key:"{id}-{page}",project:id,language,choices:results.entries.iter().map(|(r,_)|r.clone()).collect::<Vec<_>>(),open,changed:move |_|source.restart()}
                            }
                            for (row, count) in &results.entries {
                                records::Record {key:"{row.operation}",row:row.clone(), count:*count, language, open,
                                    changed:move |_|source.restart()}
                                if let Some(run)=row.repair {
                                    repairs::Progress {key:"{run}-{row.operation}",run,operation:row.operation,language,open,track}
                                }
                            }
                        }
                        {records::pager(l,page,results.pages)}
                    }
                }
            }
        }
    }
}

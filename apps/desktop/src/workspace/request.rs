use super::*;
use crate::catalog::{Status, location};
use axiom_engine::{catalog::Target, ids::RepositoryId};
use axiom_engine::{
    decisions::Autonomy,
    settings::{Overrides, Scope, Settings},
};

fn next_mode(settings: &Settings, mode: Autonomy) -> Overrides {
    Overrides {
        autonomy: Some(mode),
        ..settings.next_run.clone()
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RequestDraft {
    pub brief: String,
    pub criteria: String,
    pub references: String,
    pub conventions: String,
    pub repositories: Vec<RepositoryId>,
    pub planning: crate::planning::Options,
}

impl RequestDraft {
    pub(super) fn retain_unchanged(&mut self, previous: &[Repository], current: &[Repository]) {
        self.planning.retain_unchanged(current);
        self.repositories.retain(|id| {
            previous
                .iter()
                .any(|repo| repo.id == *id && current.contains(repo))
        });
    }

    fn include(&mut self, id: RepositoryId, included: bool) {
        self.repositories.retain(|entry| *entry != id);
        if included {
            self.repositories.push(id);
        }
    }
}

fn repository_label(target: &Target, repositories: &[Repository]) -> String {
    if let Target::Local(path) = target
        && let Some(name) = path.file_name()
        && !repositories.iter().any(|other| {
            matches!(&other.registration.target, Target::Local(p) if p != path && p.file_name() == Some(name))
        })
    {
        return name.to_string_lossy().into_owned();
    }
    location(target)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Suggestion {
    Feature,
    Report,
    Journeys,
    Product,
}

// A local hint only. The draft stays with its project, and this result is never
// used to select repositories, authorize a check or change the execution mode.
fn suggest(brief: &str) -> Suggestion {
    let words = brief
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>()
        .join(" ");
    let words = format!(" {words} ");
    let has = |phrases: &[&str]| {
        phrases
            .iter()
            .any(|phrase| words.contains(&format!(" {phrase} ")))
    };
    if has(&[
        "find bugs",
        "look for bugs",
        "check for bugs",
        "test journeys",
        "test user journeys",
        "trova bug",
        "cerca bug",
        "cerca errori",
        "analizza i percorsi",
        "verifica i percorsi",
    ]) {
        Suggestion::Journeys
    } else if has(&[
        "bug",
        "broken",
        "crash",
        "crashes",
        "regression",
        "fails",
        "doesn t work",
        "errore",
        "regressione",
        "non funziona",
        "si blocca",
        "non si apre",
    ]) {
        Suggestion::Report
    } else if has(&[
        "new app",
        "new application",
        "new product",
        "new software",
        "from scratch",
        "build an app",
        "create an app",
        "nuova app",
        "nuova applicazione",
        "nuovo software",
        "da zero",
        "crea un app",
        "crea una app",
    ]) {
        Suggestion::Product
    } else {
        Suggestion::Feature
    }
}

#[component]
fn Workflow(language: Language, brief: String, navigate: EventHandler<WorkspaceView>) -> Element {
    let l = language;
    let hint = suggest(&brief);
    let (label, destination) = match hint {
        Suggestion::Feature => (
            l.translated("Existing feature", "Funzionalità esistente"),
            None,
        ),
        Suggestion::Report => (
            l.translated("Report a bug", "Segnala un bug"),
            Some(WorkspaceView::Defects),
        ),
        Suggestion::Journeys => (
            l.translated("Analyze user journeys", "Analizza i percorsi utente"),
            Some(WorkspaceView::Defects),
        ),
        Suggestion::Product => (l.view(WorkspaceView::Product), Some(WorkspaceView::Product)),
    };
    rsx! {
        div {class:"request-workflow", "data-suggestion":"{hint:?}",
            span { role:"status", {l.translated("Suggested workflow","Flusso suggerito")} " · " strong {"{label}"} }
            if let Some(view)=destination {
                button {id:"open-suggestion",class:"text-link",onclick:move |_|navigate.call(view),"{l.view(view)} →"}
            }
        }
    }
}

#[component]
fn RunOptions(
    project: Project,
    language: Language,
    initial: Settings,
    draft: Signal<RequestDraft>,
    discovery: Report,
    review: EventHandler<RunId>,
    navigate: EventHandler<WorkspaceView>,
    locked: bool,
) -> Element {
    use crate::history::{MODES, save_preferences};
    let mut saved = use_signal(|| initial);
    let mut pending = use_signal(|| None);
    let mut saving = use_signal(|| false);
    let mut issue = use_signal(|| None);
    let l = language;
    let settings = match saved.read().effective() {
        Ok(value) => value,
        Err(problem) => {
            return rsx! { p {class:"notice",role:"alert","{l.history_error(Error::Invalid(problem))}"} };
        }
    };
    let id = project.id;
    let revision = settings.revision;
    let selected = pending().unwrap_or(settings.autonomy.value);
    let dirty = selected != settings.autonomy.value;
    let model = draft.read().planning.model(&settings);
    rsx! {
        div {class:"request-mode",
            label {r#for:"request-mode","{l.history().autonomy} · {l.scope(Scope::NextRun)}"}
            select {id:"request-mode",disabled:locked||saving(), "data-saved":"{settings.autonomy.value:?}",
                onchange:move|event|{
                    let value=event.value();
                    pending.set(MODES.into_iter().find(|mode|format!("{mode:?}")==value));
                    issue.set(None);
                },
                for mode in MODES {
                    option {value:"{mode:?}",selected:mode==selected,"{l.autonomy(mode)}"}
                }
            }
            if dirty {
                small {"{l.scope_hint(Scope::NextRun)}"}
                button {id:"request-save-mode",class:"primary",disabled:locked||saving(),onclick:move |_|{
                    if *saving.peek() || *pending.peek()!=Some(selected) || revision!=saved.peek().revision { return; }
                    let patch = next_mode(&saved.peek(),selected);
                    saving.set(true);
                    spawn(async move{
                        match save_preferences(id,revision,Scope::NextRun,patch,saved).await {
                            Ok(value)=>{saved.set(value);pending.set(None);issue.set(None);}
                            Err(error)=>issue.set(Some(error)),
                        }
                        saving.set(false);
                    });
                }, "{l.catalog().save} · {l.scope(Scope::NextRun)}"}
            }
            if let Some(error)=issue() { p {role:"alert",class:"notice","{l.history_error(error)}"} }
        }
        div {class:"request-links",
            button {class:"text-link",onclick:move |_|navigate.call(WorkspaceView::Settings),"{language.view(WorkspaceView::Settings)} →"}
            button {class:"text-link",onclick:move |_|navigate.call(WorkspaceView::Agents),"{language.view(WorkspaceView::Agents)} →"}
        }
        if !dirty && !saving() {
            for rev in [revision] {
                crate::planning::Generate {key:"{rev}", project:project.clone(),draft,language,discovery,settings:settings.clone(),review}
            }
        }
        if settings.profiles.is_some() {
            details {class:"request-advanced",
                summary {{l.translated("Models and limits","Modelli e limiti")}" · r{revision}"}
                if let Some(policy)=settings.routing.as_deref() {
                    style {{crate::routing::STYLES}}
                    details {class:"route-history",id:"request-routing",
                        summary {{language.translated("Model routing","Instradamento dei modelli")}" · {language.routing_mode(policy.mode)}"}
                        for slot in axiom_engine::profiles::Slot::ALL {
                            if let Some(decision)=settings.routing_preview(slot,(slot==axiom_engine::profiles::Slot::Planner).then_some(model),false){
                                details {class:"route-log",key:"{slot:?}",
                                    summary {strong {"{language.slot(slot)}"} if let Some(m)=decision.chosen {small {"{language.model(m)}"}}else{small {class:"notice",{language.translated("Blocked","Bloccato")}}}}
                                    crate::routing::Explanation { language, decision:decision.dated(&settings.routing_history,std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|time|time.as_secs())) }
                                }
                            }
                        }
                    }
                }
                crate::agents::Restrictions { language, settings:settings.clone(), planning:Some(model) }

            }
        }
    }
}

#[component]
pub(super) fn NewRequest(
    project: Project,
    mut draft: Signal<RequestDraft>,
    language: Language,
    discovery: Report,
    navigate: EventHandler<WorkspaceView>,
    review: EventHandler<RunId>,
) -> Element {
    let copy = language.workspace();
    let id = project.id;
    let settings = use_resource(move || async move { journal().await?.settings(id).await });
    let text = draft.read();
    let locked = use_context::<crate::planning::Busy>().0();
    let archived = project.archived || locked;
    let l = language;
    rsx! {
        style {{include_str!("../planning.css")}}
        section {class:"workspace request", "data-draft":"{id}",
            div {class:"workspace-title", h1 {"{l.view(WorkspaceView::Request)}"} small {"{copy.draft}"} }
            div {class:"request-grid",
                div {class:"request-editor",
                    label {r#for:"request-brief",{l.translated("What should change?", "Cosa vuoi modificare?")}}
                    textarea { rows:5,id:"request-brief",disabled:archived,initial_value:"{text.brief}",
                        placeholder:l.translated("Add a date filter to the report and include it in CSV exports.", "Aggiungi un filtro per data al report e applicalo anche alle esportazioni CSV."),
                        oninput:move |e|draft.write().brief=e.value()
                    }
                    Workflow {language,brief:text.brief.clone(),navigate}
                    label {r#for:"request-references",{l.translated("References (optional)","Riferimenti (facoltativi)")}}
                    textarea {rows:2,id:"request-references",disabled:archived,initial_value:"{text.references}",
                        placeholder:l.translated("Paths, links or notes. Sent as text only.", "Percorsi, link o note. Inviati solo come testo."),
                        oninput:move |e|draft.write().references=e.value()
                    }
                    details {class:"request-advanced",
                        summary {"{copy.criteria} · {copy.conventions}" if !text.criteria.trim().is_empty() || !text.conventions.trim().is_empty() {" ✓"}}
                        label {r#for:"request-criteria","{copy.criteria}"}
                        textarea { rows:3,id:"request-criteria",disabled:archived,placeholder:"{copy.criteria_hint}",
                            initial_value:"{text.criteria}",oninput:move |e|draft.write().criteria=e.value()
                        }
                        label {r#for:"request-conventions","{copy.conventions}"}
                        textarea {rows:2,id:"request-conventions",disabled:archived,initial_value:"{text.conventions}",
                            oninput:move |e|draft.write().conventions=e.value()}
                    }
                    if text.criteria.trim().is_empty() {
                        small {{l.translated("The request itself is the acceptance criterion unless you add criteria.", "Se non aggiungi criteri di accettazione, vale la richiesta stessa.")}}
                    }
                    strong {"{copy.destinations} · {text.repositories.len()}"}
                    if project.repositories.is_empty() { p { "{copy.no_repos}" } }
                    for repo in &project.repositories {
                        {{
                            let id = repo.id;
                            let reg = &repo.registration;
                            rsx! {
                                label { key: "{id}", class: "request-repo",
                                    input { r#type: "checkbox", checked: text.repositories.contains(&id), disabled: archived,
                                        onchange: move |e| draft.write().include(id, e.checked()) }
                                    span {
                                        strong { title: "{location(&reg.target)}", "{repository_label(&reg.target, &project.repositories)}" }
                                        if matches!(reg.target, Target::T3(_)) {
                                            small { "{copy.linked} · {language.catalog().reference_only}" }
                                        } else {
                                            Status { language, target: reg.target.clone() }
                                        }
                                        small { "{language.catalog().base} · {reg.base}" }
                                    }
                                }
                            }
                        }}
                    }

                    if !text.repositories.is_empty() {
                        div {class:"request-scope grant-list",
                            strong {"{l.plan().grants}"}
                            small {"{l.plan().scope_hint}"}
                            for repo in &project.repositories {
                                if text.repositories.contains(&repo.id){
                                    crate::planning::Permissions {key:"{repo.id}",repo:repo.clone(),draft,language,disabled:archived}
                                }
                            }
                        }
                    }
                    if project.repositories.is_empty() || project.local_t3.is_none() {
                        button {class:"text-link",onclick:move |_|navigate.call(WorkspaceView::Projects),"{l.view(WorkspaceView::Projects)} →"}
                    }
                }
                div {class:"workspace-block request-scope",
                    h2 {"{copy.settings}"}
                    if project.archived { p { class:"notice", "{l.catalog().archived}" } }
                    if !ready(discovery) { p {class:"notice","{copy.offline}"} }
                    match settings.read().as_ref() {
                        Some(Ok(initial)) => rsx! { RunOptions { project:project.clone(),language, initial:initial.clone(),draft,discovery,review,navigate,locked:archived } },
                        Some(Err(error)) => rsx! { p {class:"notice",role:"alert","{l.history_error(*error)}"} },
                        None => rsx! { small {"{l.catalog().loading}"} },
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::catalog::Registration;

    #[test]
    fn localized_hints_are_whole_word_and_distinguish_discovery() {
        for (text, expected) in [
            ("Find bugs in checkout", Suggestion::Journeys),
            ("Analizza i percorsi utente", Suggestion::Journeys),
            ("L’app si blocca!", Suggestion::Report),
            ("Checkout crashes.", Suggestion::Report),
            ("Crea un’app da zero", Suggestion::Product),
            ("Build an app", Suggestion::Product),
            ("Add a debugger", Suggestion::Feature),
        ] {
            assert_eq!(suggest(text), expected);
        }
    }

    #[test]
    fn changing_mode_preserves_every_other_next_run_override() {
        use axiom_engine::settings::{Flag, Limit};
        let mut settings = Settings::default();
        settings.next_run.limits.insert(Limit::Attempts, 0);
        settings.next_run.flags.insert(Flag::ConfirmEveryPlan, true);
        for mode in crate::history::MODES {
            let patch = next_mode(&settings, mode);
            assert_eq!(patch.autonomy, Some(mode));
            assert_eq!(patch.limits, settings.next_run.limits);
            assert_eq!(patch.flags, settings.next_run.flags);
        }
    }

    #[test]
    fn short_local_labels_keep_duplicate_names_and_linked_references_unambiguous() {
        let local = |path: &str| Repository {
            id: RepositoryId::new(),
            registration: Registration {
                profile: None,
                target: Target::Local(path.into()),
                base: "main".into(),
                checks: vec!["cargo test".into()],
            },
        };
        let repos = [local("a/api"), local("b/api"), local("c/web")];
        for repo in &repos[..2] {
            assert_eq!(
                repository_label(&repo.registration.target, &repos),
                location(&repo.registration.target)
            );
        }
        assert_eq!(
            repository_label(&repos[2].registration.target, &repos),
            "web"
        );
        assert_eq!(
            repository_label(&Target::T3("link/web".into()), &repos),
            "link/web"
        );
    }

    #[test]
    fn changed_and_detached_registrations_need_fresh_selection() {
        let repo = |name: &str| Repository {
            id: RepositoryId::new(),
            registration: Registration {
                profile: None,
                target: Target::T3(name.into()),
                base: "main".into(),
                checks: vec!["cargo test".into()],
            },
        };
        let previous = [repo("Docs"), repo("Web"), repo("API"), repo("Mobile")];
        let mut current = previous[..3].to_vec();
        current[1].registration.target = Target::T3("Replacement".into());
        current[2].registration.base = "release".into();
        current.push(repo("Mobile"));
        let mut draft = RequestDraft {
            brief: "Review".into(),
            repositories: previous.iter().map(|repo| repo.id).collect(),
            ..Default::default()
        };
        draft.retain_unchanged(&previous, &current);
        assert_eq!(draft.brief, "Review");
        assert_eq!(draft.repositories, [previous[0].id]);
    }
}

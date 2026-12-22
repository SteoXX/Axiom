use crate::{messages::Language, profile_path};
use axiom_background::workflows::{Command, Reply};
use axiom_engine::{
    clarification::{self, ProjectId},
    decisions::Autonomy,
    history::{Error, History, Status, Workflow},
    ids::RunId,
    settings::{EffectiveSettings, Flag, Limit, Overrides, Scope, Settings},
};
use axiom_infrastructure::SqliteJournal;
use dioxus::prelude::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    History,
    Settings,
}

async fn journal() -> Result<SqliteJournal, Error> {
    crate::open_journal(&profile_path().ok_or(Error::Storage)?)
        .await
        .map_err(|error| match error {
            clarification::Error::NewerSchema => Error::NewerSchema,
            _ => Error::Storage,
        })
}

#[component]
pub(crate) fn ProjectPage(
    language: Language,
    page: Page,
    project: ProjectId,
    name: String,
    archived: bool,
    back: EventHandler<()>,
) -> Element {
    let loaded = use_resource(move || async move {
        if page == Page::History {
            crate::lifecycle::epoch();
        }
        let db = journal().await?;
        Ok::<_, Error>((db.history(project).await?, db.settings(project).await?))
    });
    let copy = language.history();
    let catalog = language.catalog();
    let title = match page {
        Page::History => copy.history,
        Page::Settings => copy.settings,
    };
    rsx! {
        div { class: "project-page",
            section { class: "project-heading",
                h1 { "{name} · {title}" }
                button { id: "project-back", onclick: move |_| back.call(()), "{catalog.back}" }
            }
            if page == Page::Settings { crate::lifecycle::Settings {language} }
            match loaded.read().as_ref() {
                None => rsx! { p { role: "status", "{catalog.loading}" } },
                Some(Err(error)) => rsx! { p { role: "alert", class: "notice", "{language.history_error(*error)}" } },
                Some(Ok((history, settings))) => match page {
                    Page::History => rsx! { HistoryPanel { language, project, initial: history.clone() } },
                    Page::Settings => rsx! { SettingsPanel { language, project, archived, initial: settings.clone() } },
                },
            }
        }
    }
}

#[derive(Default)]
struct Save {
    busy: bool,
    error: Option<Error>,
    saved: bool,
}

#[component]
fn SaveNotice(language: Language, state: Signal<Save>) -> Element {
    let save = state.read();
    rsx! {
        div { role: "status",
            if let Some(error) = save.error {
                small { class: "notice", "{language.history_error(error)}" }
            } else if save.busy {
                small { "{language.catalog().updating}" }
            } else if save.saved {
                small { "{language.history().saved}" }
            }
        }
    }
}

const WORKFLOWS: [Workflow; 3] = [
    Workflow::Clarification,
    Workflow::Implementation,
    Workflow::Planning,
];
const STATUSES: [Status; 4] = [
    Status::Active,
    Status::Waiting,
    Status::Finished,
    Status::Failed,
];

#[component]
fn HistoryPanel(language: Language, project: ProjectId, initial: History) -> Element {
    let copy = language.history();
    let mut original = use_signal(|| initial.filter);
    let mut draft = use_signal(|| initial.filter);
    let mut selected = use_signal(|| None::<RunId>);
    let mut save = use_signal(Save::default);
    let data = History {
        filter: draft(),
        ..initial
    };
    let current = data
        .visible()
        .find(|e| Some(e.run) == selected())
        .or_else(|| data.visible().next());
    let busy = save.read().busy;
    rsx! {
        section { class: "catalog-center history-list",
            div { class: "history-filters",
                label { "{copy.workflow}"
                    select { id: "history-workflow", disabled: busy,
                        onchange: move |e| {
                            draft.write().workflow = option(&WORKFLOWS, &e.value());
                            save.set(Save::default());
                        },
                        option { value: "", selected: data.filter.workflow.is_none(), "{copy.all}" }
                        for (i,w) in WORKFLOWS.into_iter().enumerate() {
                            option { value: "{i}", selected: data.filter.workflow == Some(w), "{language.workflow(w)}" }
                        }
                    }
                }
                label { "{copy.status}"
                    select { id: "history-status", disabled: busy,
                        onchange: move |e| {
                            draft.write().status = option(&STATUSES, &e.value());
                            save.set(Save::default());
                        },
                        option { value: "", selected: data.filter.status.is_none(), "{copy.all}" }
                        for (i,s) in STATUSES.into_iter().enumerate() {
                            option { value: "{i}", selected: data.filter.status == Some(s), "{language.run_status(s)}" }
                        }
                    }
                }
            }
            button { id: "history-save", disabled: busy, onclick: move |_| {
                if save.peek().busy { return; }
                let filter = *draft.peek();
                save.write().busy = true;
                spawn(async move {
                    let result = match crate::lifecycle::submit(Command::Filter(project,original(),filter)).await {
                        Ok(Reply::Filter(result))=>result,
                        _=>match journal().await {
                            Ok(db) if db.history(project).await.is_ok_and(|saved|saved.filter==filter)=>Ok(()),
                            _=>Err(Error::Unconfirmed),
                        },
                    };
                    if result.is_ok() { original.set(filter); }
                    save.set(Save { error: result.err(), busy: false, saved: result.is_ok() });
                });
            }, "{copy.filter}" }
            SaveNotice { language, state: save }
            if data.entries.is_empty() { p { "{copy.empty}" } }
            else if current.is_none() { p { "{copy.no_match}" } }
            for entry in data.visible() {
                {{
                    let run = entry.run;
                    rsx! {
                        button { key: "{run}", class: "catalog-repo", aria_pressed: current.is_some_and(|e| e.run == run),
                            onclick: move |_| selected.set(Some(run)),
                            small { "{language.workflow(entry.request.workflow)} · {language.run_status(entry.status)}" }
                            if let Some(brief) = &entry.request.brief { strong { "{brief}" } }
                            code { "{entry.created} UTC" }
                        }
                    }
                }}
            }
        }
        section { class: "inspector",
            h2 { "{copy.details}" }
            if let Some(entry) = current {
                small { "{copy.request} · {entry.request.id}" }
                small { "{copy.run} · {entry.run}" }
                strong { "{language.run_status(entry.status)}" }
                if let Some(brief) = &entry.request.brief { p { "{brief}" } }
                for criterion in &entry.request.criteria { p { "{criterion}" } }
                if let Some(check) = &entry.evidence {
                    h2 { "{copy.evidence}" }
                    code { "{check.head}" }
                    code { "{check.command}" }
                    if let Some(exit) = check.exit_code {
                        small { "{language.implementation_messages().exit_code} · {exit}" }
                    }
                    if check.passed { small { "{copy.passed}" } } else { small { class: "notice", "{copy.unverified}" } }
                    if let Some(url) = &check.draft { code { "{url}" } }
                }
                if let Some(settings) = &entry.settings {
                    details { summary { "{copy.policy} · {settings.revision}" }
                        Effective { language, settings: settings.clone() }
                    }
                } else { small { "{copy.legacy}" } }
            }
        }
    }
}

fn option<T: Copy>(values: &[T], value: &str) -> Option<T> {
    values.get(value.parse::<usize>().ok()?).copied()
}

#[component]
pub(crate) fn RecordedSettings(language: Language, run: RunId) -> Element {
    let saved = use_resource(move || async move { journal().await?.run_settings(run).await });
    let text = language.history();
    rsx! {
        details {
            summary { "{text.settings}" }
            match saved.read().as_ref() {
                None => rsx! { small { "{language.catalog().loading}" } },
                Some(Ok(None)) => rsx! { small { "{text.legacy}" } },
                Some(Ok(Some(values))) => rsx! {
                    small { "{text.policy} {values.revision}" }
                    Effective { language, settings: values.clone() }
                },
                Some(Err(error)) => rsx! { small { role: "alert", "{language.history_error(*error)}" } },
            }
        }
    }
}

#[component]
fn Effective(language: Language, settings: EffectiveSettings) -> Element {
    rsx! {
        dl { class: "effective",
            dt { "{language.history().autonomy}" }
            dd { "{language.autonomy(settings.autonomy.value)}" small { "{language.source(settings.autonomy.source)}" } }
            for (limit, setting) in settings.limits {
                dt { "{language.limit(limit)}" }
                dd { "data-limit": "{limit:?}", "data-effective": "{setting.value}", "{language.limit_value(limit,setting.value)}" small { "{language.source(setting.source)}" } }
            }
            for (flag, setting) in settings.flags {
                dt { "{language.flag(flag)}" }
                dd { "data-flag": "{flag:?}", "data-effective": "{setting.value}", "{language.enabled(setting.value)}" small { "{language.source(setting.source)}" } }
            }
        }
    }
}

pub(crate) const MODES: [Autonomy; 4] = [
    Autonomy::Assisted,
    Autonomy::Supervised,
    Autonomy::Autonomous,
    Autonomy::FullAutonomous,
];

#[derive(Clone, PartialEq, Eq, Default)]
struct Draft {
    limits: BTreeMap<Limit, String>,
    flags: BTreeMap<Flag, bool>,
    autonomy: Option<Autonomy>,
}

impl From<&Overrides> for Draft {
    fn from(values: &Overrides) -> Self {
        Self {
            limits: values
                .limits
                .iter()
                .map(|(k, v)| (*k, v.to_string()))
                .collect(),
            flags: values.flags.clone(),
            autonomy: values.autonomy,
        }
    }
}

impl Draft {
    fn invalid_limit(&self, key: Limit) -> bool {
        self.limits.get(&key).is_some_and(|s| {
            !s.is_empty()
                && match s.parse::<u16>() {
                    Ok(0) => matches!(key, Limit::GlobalAgents | Limit::ProjectAgents),
                    Ok(u16::MAX) => Limit::AI.contains(&key),
                    Ok(_) => false,
                    Err(_) => true,
                }
        })
    }

    fn parse(&self) -> Option<Overrides> {
        if self.limits.keys().any(|&key| self.invalid_limit(key)) {
            return None;
        }
        Some(Overrides {
            limits: self
                .limits
                .iter()
                .filter(|(_, s)| !s.is_empty())
                .map(|(k, s)| Some((*k, s.parse().ok()?)))
                .collect::<Option<_>>()?,
            flags: self.flags.clone(),
            autonomy: self.autonomy,
        })
    }
}

pub(crate) async fn save_preferences(
    project: ProjectId,
    revision: i64,
    scope: Scope,
    patch: Overrides,
    mut saved: Signal<Settings>,
) -> Result<Settings, Error> {
    match crate::lifecycle::submit(Command::Preferences(
        project,
        revision,
        scope,
        patch.clone(),
    ))
    .await
    {
        Ok(Reply::Preferences(result)) => *result,
        _ => match journal().await {
            Ok(db) => match db.settings(project).await {
                Ok(settings) if settings.revision > revision && settings.layer(scope) == &patch => {
                    Ok(settings)
                }
                Ok(settings) => {
                    saved.set(settings);
                    Err(Error::Unconfirmed)
                }
                Err(_) => Err(Error::Unconfirmed),
            },
            Err(_) => Err(Error::Unconfirmed),
        },
    }
}

#[component]
fn SettingsPanel(
    language: Language,
    project: ProjectId,
    archived: bool,
    initial: Settings,
) -> Element {
    let mut saved = use_signal(|| initial);
    let mut scope = use_signal(|| Scope::Project);
    let mut draft = use_signal(|| Draft::from(&saved.peek().project));
    let mut status = use_signal(Save::default);
    let copy = language.history();
    let catalog = language.catalog();
    let current = scope();
    let mut preview = saved();
    let mut inherited = preview.clone();
    if current == Scope::User {
        inherited.project = Overrides::default();
    }
    if current != Scope::NextRun {
        inherited.next_run = Overrides::default();
    }
    inherited.replace(current, Overrides::default());
    let patch = draft.read().parse();
    let dirty = patch.as_ref() != Some(preview.layer(current));
    if let Some(patch) = patch.as_ref() {
        preview.replace(current, patch.clone());
    }
    let effective = preview.effective();
    // A narrower next run must not hide a conflict in this layer.
    let mut scoped = inherited.clone();
    scoped.replace(current, preview.layer(current).clone());
    let scoped_values = scoped.effective();
    let inherited_values = inherited.effective().ok();
    let invalid = effective.is_err() || patch.is_none();
    let disabled = archived || status.read().busy;
    let layer = draft.read();
    rsx! {
        section { class: "catalog-center settings-editor",
            h2 { "{copy.automation}" }
            div { class: "implementation-actions",
                for tab in [Scope::User, Scope::Project, Scope::NextRun, Scope::Ceilings] {
                    button { id: "scope-{tab:?}", aria_pressed: current == tab,
                        disabled: status.read().busy || dirty,
                        onclick: move |_| {
                            scope.set(tab);
                            draft.set(Draft::from(saved.peek().layer(tab)));
                            status.set(Save::default());
                        }, "{language.scope(tab)}"
                    }
                }
            }
            small { "{language.scope_hint(current)}" }
            if current != Scope::Ceilings {
                label { "{copy.autonomy}"
                    select { id: "settings-autonomy", disabled,
                        onchange: move |e| draft.write().autonomy = option(&MODES, &e.value()),
                        option { value: "", selected: layer.autonomy.is_none(), "{copy.inherit}"
                            if let Some(values) = &inherited_values { " · {language.autonomy(values.autonomy.value)}" }
                        }
                        for (index,mode) in MODES.into_iter().enumerate() {
                            option { value: "{index}", selected: layer.autonomy == Some(mode), "{language.autonomy(mode)}" }
                        }
                    }
                }
            }
            for limit in Limit::ALL {
                if limit == Limit::AiStarts {
                    h3 { {language.translated("AI usage per run", "Consumi IA per esecuzione")} }
                    small { {language.translated(
                        "Empty fields inherit. Zero blocks starts for count, time and size limits. Keep one slot for required review. Time and size limits apply before dispatch. They cannot stop a running turn.",
                        "I campi vuoti ereditano il valore. Lo zero blocca gli avvii per numero, durata e dimensione. Riserva un avvio per la revisione obbligatoria. Tempo e dimensione si controllano prima dell’invio. I turni in corso proseguono."
                    )} }
                }
                if limit == Limit::TokenWarningK {
                    small { {language.translated(
                        "Alerts never block starts. They require measured usage after a response. T3 CLI 0.1.16 supplies no token counts. Requiring them blocks all AI starts.",
                        "Gli avvisi non bloccano gli avvii. Richiedono consumi misurati dopo la risposta. La CLI T3 0.1.16 non fornisce i conteggi. Renderli obbligatori blocca tutti gli avvii IA."
                    )} }
                }
                label {
                    span {
                        "{language.limit(limit)}"
                        if current != Scope::Ceilings && layer.limits.get(&limit).is_some_and(|text| !text.is_empty()) {
                            small { "data-inherited-limit": "{limit:?}",
                                "{copy.inherited} · {language.limit_value(limit,inherited.requested_limit(limit).value)} ({language.source(inherited.requested_limit(limit).source)})"
                            }
                        }
                    }
                    input { id: "settings-{limit:?}", disabled, inputmode: "numeric",
                        value: layer.limits.get(&limit).cloned().unwrap_or_default(),
                        placeholder: if current != Scope::Ceilings {
                            format!("{} · {}", copy.inherit, language.limit_value(limit,inherited.requested_limit(limit).value))
                        } else if limit == Limit::GlobalAgents { inherited.hard_ceiling(limit).to_string() } else { copy.unset.to_owned() },
                        aria_invalid: layer.invalid_limit(limit),
                        oninput: move |e| { draft.write().limits.insert(limit, e.value()); }
                    }
                }
            }
            if current != Scope::Ceilings {
                for flag in Flag::ALL {
                    label { "{language.flag(flag)}"
                        select { id: "settings-{flag:?}", disabled, onchange: move |e| {
                            let mut draft = draft.write();
                            if let Some(value) = option(&[false, true], &e.value()) {
                                draft.flags.insert(flag, value);
                            } else {
                                draft.flags.remove(&flag);
                            }
                        },
                            option { value: "", selected: !layer.flags.contains_key(&flag),
                                "data-inherited":"{inherited.requested_flag(flag).value}",
                                "{copy.inherit} · {language.enabled(inherited.requested_flag(flag).value)}"
                            }
                            for (i,value) in [false, true].into_iter().enumerate() {
                                option { value: "{i}", selected: layer.flags.get(&flag) == Some(&value), "{language.enabled(value)}" }
                            }
                        }
                    }
                }
            }
            div { class: "implementation-actions",
                button { class: "primary", id: "settings-save",
                    disabled: disabled || !dirty || invalid,
                    onclick: move |_| {
                        if status.peek().busy { return; }
                        let Some(patch) = draft.peek().parse() else { return };
                        let revision = saved.peek().revision;
                        status.set(Save { busy:true, ..Save::default() });
                        spawn(async move {
                            let result = save_preferences(project,revision,current,patch,saved).await;
                            match result {
                                Ok(settings) => {
                                    draft.set(Draft::from(settings.layer(current)));
                                    saved.set(settings);
                                    status.set(Save { saved: true, ..Save::default() });
                                }
                                Err(error) => status.set(Save { error: Some(error), ..Save::default() }),
                            }
                        });
                    }, "{catalog.save}"
                }
                if dirty {
                    button { disabled, onclick: move |_| {
                        draft.set(Draft::from(saved.peek().layer(current)));
                        status.set(Save::default());
                    }, "{catalog.cancel}" }
                }
                button { id: "settings-reset", disabled, onclick: move |_| draft.set(Draft::default()), "{copy.reset}" }
            }
            if dirty && status.read().error.is_none() && !status.read().busy {
                small { "{copy.unsaved}" }
            } else {
                SaveNotice { language, state: status }
            }
        }
        section { class: "inspector settings-preview",
            h2 { "{copy.preview}" }
            small { id: "settings-revision", "{copy.policy} · {saved.read().revision}" }
            if patch.is_none() { p { role: "alert", class: "notice", "{copy.invalid}" } }
            else {
                match effective {
                    Ok(settings) => rsx! {
                        div { class:"policy-notices", role:"status",
                            if let Ok(values) = &scoped_values {
                                for (limit, message) in [(Limit::Attempts, copy.zero_attempts), (Limit::RepairCycles, copy.zero_repairs)] {
                                    if values.limits[&limit].value == 0 && settings.limits[&limit].value != 0 {
                                        small { class: "notice", "data-scope-zero": "{limit:?}",
                                            "{language.scope(current)} · {message}"
                                        }
                                    }
                                }
                                for (&limit, value) in &values.limits {
                                    if scoped.requested_limit(limit).value > value.value &&
                                        (preview.requested_limit(limit) != scoped.requested_limit(limit) || settings.limits[&limit] != *value) {
                                        small { class: "notice", "data-scope-cap": "{limit:?}",
                                            "{language.scope(current)} · {language.limit(limit)} · {language.limit_value(limit,scoped.requested_limit(limit).value)} → {copy.capped} {value.value} ({language.source(value.source)})"
                                        }
                                    }
                                }
                            }
                            for (&limit, value) in &settings.limits {
                                if preview.requested_limit(limit).value > value.value {
                                    small { class: "notice", "data-cap": "{limit:?}",
                                        "{language.limit(limit)} · {language.limit_value(limit,preview.requested_limit(limit).value)} → {copy.capped} {value.value} ({language.source(value.source)})"
                                    }
                                }
                            }
                            if settings.flags[&Flag::RequireTokenAccounting].value {
                                small { id:"ai-accounting-stop",class:"notice",
                                    {language.translated("AI starts blocked. T3 CLI cannot report token usage.", "Avvii IA bloccati. La CLI T3 non comunica il consumo di token.")} }
                            }
                            if settings.limits[&Limit::RepairCycles].value == 0 {
                                small { id: "zero-repairs", "{copy.zero_repairs}" }
                            }
                            if settings.limits[&Limit::Attempts].value == 0 {
                                small { id: "zero-attempts", "{copy.zero_attempts}" }
                            }
                        }
                        Effective { language, settings }
                    },
                    Err(error) => rsx! { p { role: "alert", class: "notice", "{language.history_error(Error::Invalid(error))}" } },
                }
            }
            small { "{copy.guardrails}" }
            small { "{language.verification().limits_help}" }
        }
    }
}

use crate::{
    discovery::{DiscoveryPanel, Report},
    linked::LinkedPanel,
    messages::Language,
    smoke_test_heading,
};
use axiom_engine::clarification::{
    Clarification, Error, Journal, Phase, Profile, ProjectId, Run, valid_input,
};
use axiom_engine::linked::Target;
use axiom_infrastructure::SqliteJournal;
use axiom_providers::{LocalCli, T3};
use dioxus::prelude::*;
use std::time::Duration;

#[derive(Default)]
struct View {
    busy: bool,
    run: Option<Run>,
    text: Option<String>,
    error: Option<Error>,
}

#[derive(Default)]
struct AnswerDraft {
    generation: u64,
    text: String,
}

impl AnswerDraft {
    // Drop both the text and the DOM control before every inspection.
    // Ignore late input from an editor for a previous decision.
    fn reset(&mut self) {
        self.generation += 1;
        self.text.clear();
    }

    fn edit(&mut self, generation: u64, text: String) {
        if self.generation == generation {
            self.text = text;
        }
    }
}

enum Action {
    Inspect,
    Start(String, String),
    Answer(String),
}

async fn journal() -> Result<SqliteJournal, Error> {
    let dir = std::env::var_os("AXIOM_DATA_DIR")
        .map(Into::into)
        .or_else(|| dirs::data_local_dir().map(|dir| dir.join("Axiom")))
        .ok_or(Error::Storage)?;
    SqliteJournal::open(&dir).await
}

fn launcher(discovery: Report) -> Option<LocalCli> {
    discovery.read().as_ref()?.as_ref().ok()?.1.clone()
}

fn begin(mut view: Signal<View>, target: Signal<Target>, discovery: Report, action: Action) {
    // Recheck the live target even for queued events from the local editor.
    let Some(cli) = target.peek().local_adapter(|| launcher(discovery)) else {
        return;
    };
    if view.peek().busy {
        return;
    }
    view.write().busy = true;
    view.write().error = None;
    spawn(async move {
        match journal().await {
            Err(error) => view.set(View {
                error: Some(error),
                ..View::default()
            }),
            Ok(journal) => {
                if let Err(error) = drive(view, &journal, cli, action).await {
                    let current = journal.current().await;
                    view.set(View {
                        error: Some(current.as_ref().err().copied().unwrap_or(error)),
                        run: current.ok().flatten(),
                        ..View::default()
                    });
                }
            }
        }
        view.write().busy = false;
    });
}

async fn drive(
    mut view: Signal<View>,
    journal: &SqliteJournal,
    cli: Option<LocalCli>,
    action: Action,
) -> Result<(), Error> {
    let Some(threads) = cli else {
        return Err(Error::Unavailable);
    };
    let engine = Clarification {
        journal: journal.clone(),
        threads,
    };
    let revision = view.peek().run.as_ref().map_or(0, |run| run.revision);
    let next = match action {
        Action::Inspect => None,
        Action::Start(project, brief) => Some(
            engine
                .start(revision, ProjectId::parse(&project)?, &brief)
                .await?,
        ),
        Action::Answer(answer) => {
            let question = view.peek().text.clone().ok_or(Error::Stale)?;
            Some(engine.answer(revision, &question, &answer).await?)
        }
    };
    if let Some(run) = next {
        view.set(View {
            run: Some(run),
            busy: true,
            ..View::default()
        });
    }
    for _ in 0..30 {
        let Some((run, text)) = engine.inspect().await? else {
            return Ok(());
        };
        let polling = matches!(run.phase, Phase::Asking | Phase::Finishing);
        view.set(View {
            run: Some(run),
            text,
            busy: true,
            error: None,
        });
        if !polling {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    Err(Error::Timeout)
}

#[component]
pub fn Canvas(language: Language) -> Element {
    let discovery = use_resource(|| async { T3.local().await });
    let view = use_signal(View::default);
    let mut target = use_signal(Target::default);
    let mut project = use_signal(String::new);
    let mut brief = use_signal(String::new);
    let mut answer = use_signal(AnswerDraft::default);
    let mut inspect = move || {
        answer.write().reset();
        begin(view, target, discovery, Action::Inspect);
    };
    use_effect(move || {
        if discovery.read().is_some() {
            inspect();
        }
    });
    let data = view.read();
    let labels = language.messages();
    let local = target() == Target::Local;
    let tabs = rsx! {
        nav {
            button { id: "local", aria_pressed: local, onclick: move |_| target.set(Target::Local),
                "{labels.local_project}"
            }
            button { id: "linked", aria_pressed: !local,
                disabled: data.busy || discovery.read().is_none(),
                onclick: move |_| {
                    if *target.peek() == Target::Local && !view.peek().busy {
                        answer.write().reset();
                        target.set(Target::Linked(None));
                    }
                },
                "{labels.linked}"
            }
        }
    };
    if !local {
        return rsx! { {tabs} LinkedPanel { language, target } };
    }
    let run = data.run.as_ref();
    let phase = run.map(|run| run.phase);
    let offline = launcher(discovery).is_none();
    let disabled =
        data.busy || offline || matches!(data.error, Some(Error::NewerSchema | Error::Storage));
    let generation = answer.read().generation;
    let model = Profile::MODEL;
    let step = match phase {
        None | Some(Phase::Launching | Phase::Asking | Phase::Rejected) => 0,
        Some(Phase::Waiting | Phase::Sending) => 1,
        _ => 2,
    };
    rsx! {
        {tabs}
        div { class: "canvas",
            div { class: "rail",
                strong { "T3 Code" }
                span { "{labels.local_project}" }
                if let Some(run) = run {
                    code { "{run.project}" }
                    if run.phase != Phase::Rejected { span { "Thread" } }
                    if let Some(thread) = run.thread {
                        code { id: "thread", "{thread}" }
                    } else if run.phase != Phase::Rejected {
                        code { "Axiom {run.id}" }
                    }
                }
            }
            div { class: "pipeline",
                ol {
                    for (index, label) in [labels.request, labels.decision, labels.result].into_iter().enumerate() {
                        li { aria_current: if step == index { "step" } else { "false" },
                            span { "0{index + 1}" }
                            strong { "{label}" }
                        }
                    }
                }
            }
            div { class: "inspector",
                h1 { onmounted: smoke_test_heading, "{labels.decision}" }
                span { "Codex · {model} · {labels.effort}" }
                div { role: "status", id: "status",
                    if let Some(phase) = phase { strong { "{language.phase(phase)}" } }
                    if data.busy || discovery.read().is_none() {
                        p { "{labels.contacting}" }
                    }
                    if let Some(error) = data.error {
                        p { class: "notice", "{language.problem(error)}" }
                    }
                }
                if let Some(text) = data.text.as_ref().filter(|_| !data.busy) {
                    if phase == Some(Phase::Waiting) {
                        label { key: "{generation}", r#for: "answer", id: "question", "{text}" }
                        textarea { id: "answer", rows: 3, disabled,
                            oninput: move |event| answer.write().edit(generation, event.value()) }
                        button { class: "primary", id: "send", disabled: disabled || !valid_input(&answer.read().text),
                            onclick: move |_| {
                                if generation == answer.peek().generation {
                                    let text = answer.peek().text.clone();
                                    answer.write().reset();
                                    begin(view, target, discovery, Action::Answer(text));
                                }
                            },
                            "{labels.send}"
                        }
                    } else {
                        p { id: "result", "{text}" }
                    }
                }
                if run.is_none() || phase.is_some_and(Phase::terminal) {
                    label { r#for: "project", "{labels.project_id}" }
                    input { id: "project", initial_value: "{project}", oninput: move |event| project.set(event.value()) }
                    label { r#for: "brief", "{labels.request}" }
                    textarea { id: "brief", rows: 3, initial_value: "{brief}", oninput: move |event| brief.set(event.value()) }
                    small { "{labels.access_warning}" }
                    button { class: "primary", id: "start",
                        disabled: disabled || ProjectId::parse(&project()).is_err() || !valid_input(&brief()),
                        onclick: move |_| {
                            begin(view, target, discovery, Action::Start(project(), brief()));
                        },
                        "{labels.start}"
                    }
                }
                if run.is_some() && phase != Some(Phase::Rejected) {
                    button { id: "inspect", disabled,
                        onclick: move |_| inspect(),
                        "{labels.inspect}"
                    }
                }
            }
        }
        DiscoveryPanel { language, discovery, busy: data.busy }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reinspection_discards_drafts_and_late_edits_from_the_old_question() {
        let mut answer = AnswerDraft::default();
        let initial = answer.generation;
        answer.edit(initial, "draft".into());
        assert!(valid_input(&answer.text));
        answer.reset();
        assert_ne!(initial, answer.generation);
        answer.edit(initial, "late input".into());
        assert!(!valid_input(&answer.text));
        answer.edit(answer.generation, "new".into());
        assert_eq!(answer.text, "new");
    }
}

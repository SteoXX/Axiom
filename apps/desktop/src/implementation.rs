use crate::{
    canvas::launcher,
    discovery::{DiscoveryPanel, Report},
    messages::Language,
    profile_path,
};
use axiom_engine::{
    clarification::{Profile, valid_input},
    feature::{AgentStatus, Error, Feature, Phase, Run},
    implementation::{Implementation, Request, Stage, TestCommand, inspect_local},
};
use axiom_infrastructure::{Git, SqliteJournal};
use axiom_providers::LocalCli;
use dioxus::prelude::*;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Default)]
pub(crate) struct Draft {
    repository: String,
    brief: String,
    criteria: String,
    command: String,
}

impl Draft {
    fn valid(&self) -> bool {
        Path::new(&self.repository).is_absolute()
            && valid_input(&self.brief)
            && valid_input(&self.criteria)
            && TestCommand::parse(&self.command).is_ok()
    }

    fn request(&self) -> Request {
        Request {
            brief: self.brief.clone(),
            criteria: self.criteria.clone(),
            command: self.command.clone(),
        }
    }
}

enum Action {
    Inspect,
    Start(PathBuf, Request),
    Verify,
    Cancel,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Activity {
    Inspecting,
    Starting,
    Verifying,
    Cancelling,
}

impl Action {
    fn activity(&self) -> Activity {
        match self {
            Self::Inspect => Activity::Inspecting,
            Self::Start(..) => Activity::Starting,
            Self::Verify => Activity::Verifying,
            Self::Cancel => Activity::Cancelling,
        }
    }
}

#[derive(Default)]
pub(crate) struct View {
    run: Option<Run>,
    activity: Option<Activity>,
    error: Option<Error>,
    loaded: bool,
    auto_verify: Option<PathBuf>,
}

impl View {
    pub(crate) fn busy(&self) -> bool {
        self.activity.is_some()
    }

    pub(crate) fn require_observation(&mut self) {
        self.loaded = false;
        self.error = None;
    }

    fn can_start(&self) -> bool {
        self.loaded && self.run.as_ref().is_none_or(Run::permits_replacement)
    }

    fn can_verify(&self) -> bool {
        self.loaded && self.run.as_ref().is_some_and(can_verify)
    }

    fn can_cancel(&self) -> bool {
        self.loaded
            && self.run.as_ref().is_some_and(|run| {
                !run.cancelled && matches!(run.phase, Phase::Prepared | Phase::Registered)
            })
    }

    fn observe(&mut self, run: Option<Run>) {
        self.run = run;
        self.loaded = true;
    }

    fn should_poll(&self, online: bool) -> bool {
        self.run.as_ref().is_some_and(|run| {
            (online && (needs_t3_observation(run) || self.auto_verification_due(run)))
                || run
                    .implementation
                    .as_ref()
                    .is_some_and(|task| matches!(task.stage, Stage::Passed | Stage::Committed))
        })
    }

    fn take_auto_verification(&mut self, run: &Run) -> bool {
        if self.auto_verification_due(run) {
            self.auto_verify = None;
            true
        } else {
            false
        }
    }

    fn auto_verification_due(&self, run: &Run) -> bool {
        self.auto_verify.as_ref() == Some(&run.path) && can_verify(run)
    }
}

fn can_verify(run: &Run) -> bool {
    run.phase == Phase::Bound
        && !run.cancelled
        && run
            .binding
            .as_ref()
            .is_some_and(|binding| binding.status == AgentStatus::Completed)
        && run
            .implementation
            .as_ref()
            .is_some_and(|task| matches!(task.stage, Stage::Worker | Stage::Committed))
}

fn needs_t3_observation(run: &Run) -> bool {
    matches!(run.phase, Phase::Preparing | Phase::Launching)
        || (run.phase == Phase::Bound
            && run
                .binding
                .as_ref()
                .is_some_and(|binding| binding.status == AgentStatus::Running))
}

fn begin(mut state: Signal<View>, discovery: Report, action: Action) {
    let cli = launcher(discovery);
    {
        let current = state.peek();
        if current.busy()
            || match &action {
                Action::Inspect => false,
                Action::Start(..) => cli.is_none() || !current.can_start(),
                Action::Verify => cli.is_none() || !current.can_verify(),
                Action::Cancel => cli.is_none() || !current.can_cancel(),
            }
        {
            return;
        }
    }
    state.write().activity = Some(action.activity());
    spawn(async move {
        if let Err(error) = drive(state, cli, action).await {
            let mut current = state.write();
            current.loaded = false;
            current.error = Some(error);
        }
        state.write().activity = None;
    });
}

async fn drive(
    mut state: Signal<View>,
    cli: Option<LocalCli>,
    action: Action,
) -> Result<(), Error> {
    let profile = profile_path().ok_or(Error::Storage)?;
    let journal = SqliteJournal::open(&profile).await?;
    let engine = cli.map(|threads| Feature {
        journal: journal.clone(),
        git: Git,
        threads,
    });
    let result = execute(state, &journal, engine.as_ref(), &profile, action).await;
    match result {
        Ok(run) => {
            let mut current = state.write();
            current.observe(run);
            current.error = None;
        }
        Err(error) => {
            let recovered = inspect_local(&journal, &Git).await;
            let mut current = state.write();
            current.error = Some(error);
            if let Ok(run) = recovered {
                current.observe(run);
            } else {
                current.loaded = false;
            }
        }
    }
    Ok(())
}

async fn execute(
    mut state: Signal<View>,
    journal: &SqliteJournal,
    engine: Option<&Feature<SqliteJournal, Git, LocalCli>>,
    profile: &Path,
    action: Action,
) -> Result<Option<Run>, Error> {
    if matches!(action, Action::Inspect) {
        let Some(mut run) = inspect_local(journal, &Git).await? else {
            return Ok(None);
        };
        if let Some(engine) = engine {
            if needs_t3_observation(&run) {
                state.write().observe(Some(run));
                run = engine.reconcile().await?;
            }
            if state.write().take_auto_verification(&run) {
                let revision = run.revision;
                let mut current = state.write();
                current.observe(Some(run));
                current.activity = Some(Activity::Verifying);
                drop(current);
                run = engine.verify_candidate(revision).await?;
            }
        }
        return Ok(Some(run));
    }

    let engine = engine.ok_or(Error::Provider(
        axiom_engine::clarification::Error::Unavailable,
    ))?;
    let revision = state.peek().run.as_ref().map_or(0, |run| run.revision);
    let run = match action {
        Action::Start(repository, request) => {
            let root = profile.join("worktrees");
            tokio::fs::create_dir_all(&root)
                .await
                .map_err(|_| Error::Storage)?;
            let run = engine
                .implement(revision, &repository, &root, request)
                .await?;
            state.write().auto_verify = Some(run.path.clone());
            run
        }
        Action::Verify => engine.verify_candidate(revision).await?,
        Action::Cancel => engine.cancel(revision).await?,
        Action::Inspect => unreachable!("inspections return before dispatch"),
    };
    Ok(Some(run))
}

#[component]
pub(crate) fn ImplementationPanel(
    language: Language,
    discovery: Report,
    state: Signal<View>,
    draft: Signal<Draft>,
) -> Element {
    use_future(move || async move {
        begin(state, discovery, Action::Inspect);
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            if state.peek().should_poll(launcher(discovery).is_some()) {
                begin(state, discovery, Action::Inspect);
            }
        }
    });
    let current = state.read();
    let online = launcher(discovery).is_some();
    let run = current.run.as_ref();
    let task = run.and_then(|run| run.implementation.as_ref());
    let (active, status, tone) = status(language, &current);
    let labels = language.messages();
    let t = |english, italian| language.translated(english, italian);
    let steps = [
        labels.request,
        t("Implementation", "Implementazione"),
        t("Verification", "Verifica"),
    ];
    let dispatch = !current.busy() && online;
    let model = Profile::MODEL;
    rsx! {
        div { class: "canvas implementation-canvas",
            div { class: "rail",
                strong { "T3 Code" }
                span { "{labels.local_project}" }
                if let Some(run) = run {
                    span { "Branch" }
                    code { "{run.branch}" }
                    span { {t("Base revision", "Revisione di partenza")} }
                    code { "{run.base}" }
                    span { {t("Isolated checkout", "Checkout isolato")} }
                    code { "{run.path.display()}" }
                    if let Some(binding) = &run.binding {
                        span { "Thread" }
                        code { id: "implementation-thread", "{binding.thread}" }
                    }
                }
            }
            div { class: "pipeline",
                ol {
                    for (index, label) in steps.into_iter().enumerate() {
                        li { aria_current: if active == index { "step" } else { "false" },
                            strong { "{label}" }
                        }
                    }
                }
            }
            section { class: "inspector implementation-inspector",
                h1 { id: "implementation-heading", "{steps[1]}" }
                span { "Codex · {model} · {labels.effort}" }
                div { role: "status", class: "implementation-status {tone}", id: "implementation-status",
                    strong { "{status}" }
                    if let Some(error) = current.error {
                        p { {problem(language, error)} }
                    }
                    if !online && discovery.read().is_some() {
                        p { {t("Local T3 is unavailable. Saved evidence can still be checked.", "T3 locale non disponibile. Puoi comunque controllare le verifiche salvate.")} }
                    }
                }
                div { class: "implementation-actions",
                    button { id: "implementation-refresh", disabled: current.busy(),
                        onclick: move |_| begin(state, discovery, Action::Inspect),
                        {t("Refresh status", "Aggiorna stato")}
                    }
                    if current.can_verify() {
                        button { class: "primary", id: "implementation-verify", disabled: !dispatch,
                            onclick: move |_| begin(state, discovery, Action::Verify),
                            {t("Run required test", "Esegui il test richiesto")}
                        }
                    }
                    if current.can_cancel() {
                        button { id: "implementation-cancel", disabled: !dispatch,
                            onclick: move |_| begin(state, discovery, Action::Cancel),
                            {t("Abandon request", "Abbandona richiesta")}
                        }
                    }
                }
                if let Some(task) = task {
                    {details(language, task)}
                }
                if run.is_none() {
                    RequestForm { language, discovery, state, draft }
                } else if current.can_start() {
                    details { class: "implementation-new",
                        summary { {t("New request", "Nuova richiesta")} }
                        RequestForm { language, discovery, state, draft }
                    }
                }
            }
        }
        DiscoveryPanel { language, discovery, busy: current.busy() }
    }
}

#[component]
fn RequestForm(
    language: Language,
    discovery: Report,
    state: Signal<View>,
    mut draft: Signal<Draft>,
) -> Element {
    let t = |english, italian| language.translated(english, italian);
    let inputs = draft.read();
    let current = state.read();
    let busy = current.busy();
    let disabled = busy || !current.can_start() || launcher(discovery).is_none() || !inputs.valid();
    let repository = t(
        "Repository (absolute path)",
        "Repository (percorso assoluto)",
    );
    let criteria = t("Acceptance criteria", "Criteri di accettazione");
    let command = t("Required test command", "Comando di test richiesto");
    let command_help = t(
        "Runs in the candidate checkout. Quote paths and arguments with spaces. Shell operators are passed as arguments.",
        "Viene eseguito nel checkout del candidato. Racchiudi tra virgolette percorsi e argomenti con spazi. Gli operatori della shell vengono passati come argomenti.",
    );
    let warning = t(
        "Start authorizes Codex and your test command to run local code. T3 may have full access. Use an authorized disposable repository and a fresh, unmodified T3CODE_HOME. Check Codex billing in T3.",
        "Avvia autorizza Codex e il comando di test a eseguire codice locale. T3 può avere accesso completo. Usa un repository di prova autorizzato e un profilo T3CODE_HOME nuovo e non modificato. Verifica i costi di Codex in T3.",
    );
    let local_note = t(
        "Axiom keeps the request, criteria, command, diff and output on this computer. Keep secrets out of them.",
        "Axiom conserva richiesta, criteri, comando, diff e output su questo computer. Non includere dati riservati.",
    );
    rsx! {
        form { class: "implementation-form",
            onsubmit: move |event| {
                event.prevent_default();
                let inputs = draft.peek();
                if inputs.valid() {
                    begin(state, discovery, Action::Start(PathBuf::from(&inputs.repository), inputs.request()));
                }
            },
            label { r#for: "implementation-repository", "{repository}" }
            input { id: "implementation-repository", value: "{inputs.repository}", disabled: busy, required: true,
                oninput: move |event| draft.write().repository = event.value() }
            label { r#for: "implementation-brief", "{language.messages().request}" }
            textarea { id: "implementation-brief", value: "{inputs.brief}", rows: 4, disabled: busy, required: true,
                oninput: move |event| draft.write().brief = event.value() }
            label { r#for: "implementation-criteria", "{criteria}" }
            textarea { id: "implementation-criteria", value: "{inputs.criteria}", rows: 3, disabled: busy, required: true,
                oninput: move |event| draft.write().criteria = event.value() }
            label { r#for: "implementation-command", "{command}" }
            input { id: "implementation-command", value: "{inputs.command}", disabled: busy, required: true,
                aria_describedby: "implementation-command-help",
                oninput: move |event| draft.write().command = event.value() }
            small { id: "implementation-command-help", "{command_help}" }
            small { class: "implementation-warning", id: "implementation-warning", "{warning}" }
            small { "{local_note}" }
            button { class: "primary", id: "implementation-start", r#type: "submit",
                aria_describedby: "implementation-warning", disabled,
                {t("Start implementation", "Avvia implementazione")}
            }
        }
    }
}

fn details(language: Language, task: &Implementation) -> Element {
    let t = |english, italian| language.translated(english, italian);
    let empty_output = t(
        "No output was produced.",
        "Il comando non ha prodotto output.",
    );
    let no_exit = t("No exit code", "Nessun codice di uscita");
    let request = &task.request;
    rsx! {
        details { class: "implementation-evidence", open: true,
            summary { "{language.messages().request}" }
            p { "{request.brief}" }
            strong { {t("Acceptance criteria", "Criteri di accettazione")} }
            p { "{request.criteria}" }
        }
        section { class: "implementation-evidence",
            h2 { {t("Required test", "Test richiesto")} }
            code { id: "implementation-test-command", "{request.command}" }
            if let Some(evidence) = &task.evidence {
                p { id: "implementation-test-metadata",
                    if let Some(exit) = evidence.exit {
                        {t("Exit code", "Codice di uscita")} " {exit} · {evidence.duration_ms} ms"
                    } else {
                        "{no_exit} · {evidence.duration_ms} ms"
                    }
                }
                details { open: true,
                    summary { {t("Test output", "Output del test")} }
                    if evidence.output.is_empty() {
                        p { "{empty_output}" }
                    } else {
                        pre { id: "implementation-test-output", tabindex: "0", "{evidence.output}" }
                    }
                }
            } else {
                p { {t("No test result recorded.", "Nessun esito del test registrato.")} }
            }
        }
        if let Some(candidate) = &task.candidate {
            section { class: "implementation-evidence",
                h2 { {t("Candidate revision", "Revisione candidata")} }
                code { id: "implementation-sha", "{candidate.sha}" }
                details {
                    summary { {t("Changed files", "File modificati")} " ({candidate.files.len()})" }
                    ul { id: "implementation-files",
                        for file in &candidate.files {
                            li { code { "{file}" } }
                        }
                    }
                }
                details {
                    summary { {t("Diff", "Differenze")} }
                    pre { id: "implementation-diff", tabindex: "0", "{candidate.diff}" }
                }
            }
        }
    }
}

fn status(language: Language, view: &View) -> (usize, &'static str, &'static str) {
    let t = |english, italian| language.translated(english, italian);
    if view.activity == Some(Activity::Starting) {
        return (
            0,
            t("Starting local task", "Avvio attività locale"),
            "working",
        );
    }
    if view.activity == Some(Activity::Verifying) {
        return (2, t("Running verification", "Verifica in corso"), "working");
    }
    let Some(run) = &view.run else {
        return if view.loaded {
            (0, t("New local request", "Nuova richiesta locale"), "")
        } else if view.error.is_some() {
            (
                0,
                t("Status unavailable", "Stato non disponibile"),
                "warning",
            )
        } else {
            (
                0,
                t("Checking saved work", "Controllo del lavoro salvato"),
                "working",
            )
        };
    };
    if !view.loaded
        || (view.error.is_some()
            && run
                .implementation
                .as_ref()
                .is_some_and(|task| task.stage == Stage::Passed))
    {
        return (2, t("Status unconfirmed", "Stato da confermare"), "warning");
    }
    if run.cancelled {
        return (
            0,
            t("Request abandoned", "Richiesta abbandonata"),
            "warning",
        );
    }
    let (active, label, tone) = match run.phase {
        Phase::Preparing => (
            0,
            t("Checkout unconfirmed", "Checkout da confermare"),
            "warning",
        ),
        Phase::Collision => (
            0,
            t("Checkout path in use", "Percorso del checkout occupato"),
            "failed",
        ),
        Phase::Prepared => (0, t("Checkout prepared", "Checkout preparato"), ""),
        Phase::Registering => (
            1,
            t(
                "T3 registration unconfirmed",
                "Registrazione in T3 da confermare",
            ),
            "warning",
        ),
        Phase::Registered => (
            1,
            t("Project registered in T3", "Progetto registrato in T3"),
            "",
        ),
        Phase::Launching => (
            1,
            t(
                "Thread launch unconfirmed",
                "Avvio del thread da confermare",
            ),
            "warning",
        ),
        Phase::Rejected => (
            1,
            t("Thread launch rejected", "Avvio del thread rifiutato"),
            "failed",
        ),
        Phase::Removing => (
            0,
            t(
                "Checkout removal unconfirmed",
                "Rimozione del checkout da confermare",
            ),
            "warning",
        ),
        Phase::Removed => (0, t("Checkout removed", "Checkout rimosso"), ""),
        Phase::Bound => match run.binding.as_ref().map(|binding| binding.status) {
            Some(AgentStatus::Running) => (1, t("Agent working", "Agente al lavoro"), "working"),
            Some(AgentStatus::Failed) => (
                1,
                t("Agent failed", "Attività dell’agente non riuscita"),
                "failed",
            ),
            Some(AgentStatus::Interrupted) => {
                (1, t("Agent interrupted", "Agente interrotto"), "failed")
            }
            None => (
                1,
                t("Thread unconfirmed", "Thread da confermare"),
                "warning",
            ),
            Some(AgentStatus::Completed) => {
                let (label, tone) = verification_status(language, run.implementation.as_ref());
                (2, label, tone)
            }
        },
    };
    (active, label, tone)
}

fn verification_status(
    language: Language,
    task: Option<&Implementation>,
) -> (&'static str, &'static str) {
    let t = |english, italian| language.translated(english, italian);
    match task.map(|task| task.stage) {
        Some(Stage::Passed)
            if task.is_some_and(|task| {
                task.candidate.is_some() && task.evidence.as_ref().and_then(|e| e.exit) == Some(0)
            }) =>
        {
            (
                t("Ready · test passed", "Pronto · test superato"),
                "verified",
            )
        }
        Some(Stage::Committing) => (
            t(
                "Candidate commit unconfirmed",
                "Commit del candidato da confermare",
            ),
            "warning",
        ),
        Some(Stage::Testing) => (
            t("Test outcome unconfirmed", "Esito del test da confermare"),
            "warning",
        ),
        Some(Stage::Stale) => (
            t(
                "Stale evidence · checkout no longer matches this revision",
                "Verifica obsoleta · il checkout non corrisponde più a questa revisione",
            ),
            "warning",
        ),
        Some(Stage::Failed) => (
            t(
                "Required check failed or unavailable",
                "Verifica richiesta non riuscita o non disponibile",
            ),
            "failed",
        ),
        _ => (
            t("Required test pending", "Test richiesto in attesa"),
            "warning",
        ),
    }
}

fn problem(language: Language, error: Error) -> &'static str {
    let t = |english, italian| language.translated(english, italian);
    match error {
        Error::InvalidInput => t(
            "Check the repository, request, criteria and test command.",
            "Controlla repository, richiesta, criteri e comando di test.",
        ),
        Error::Git => t(
            "Git could not check the repository or candidate.",
            "Git non ha potuto controllare il repository o il candidato.",
        ),
        Error::NoChanges => t(
            "The agent left no changes to verify.",
            "L’agente non ha lasciato modifiche da verificare.",
        ),
        Error::InvalidCandidate => t(
            "The checkout does not match the candidate revision.",
            "Il checkout non corrisponde alla revisione candidata.",
        ),
        Error::TestUnavailable => t(
            "The required test could not run. Check the command and its executable.",
            "Il test richiesto non è stato eseguito. Controlla il comando e il suo eseguibile.",
        ),
        Error::Collision => t(
            "The isolated checkout path is already in use.",
            "Il percorso del checkout isolato è già occupato.",
        ),
        Error::Unowned => t(
            "Axiom could not confirm ownership of the checkout.",
            "Axiom non ha potuto confermare la proprietà del checkout.",
        ),
        Error::Dirty => t(
            "The checkout has uncommitted changes.",
            "Il checkout contiene modifiche senza commit.",
        ),
        Error::Storage => t(
            "Axiom could not access its local profile.",
            "Axiom non ha potuto accedere al profilo locale.",
        ),
        Error::Stale => t(
            "The run changed. Refresh its status before continuing.",
            "L’esecuzione è cambiata. Aggiorna lo stato prima di continuare.",
        ),
        Error::Busy => t(
            "The current request is still in progress.",
            "La richiesta corrente è ancora in corso.",
        ),
        Error::Uncertain => t(
            "The operation could not be confirmed. Refresh its status or check the original thread in T3.",
            "Non è stato possibile confermare l’operazione. Aggiorna lo stato o controlla il thread originale in T3.",
        ),
        Error::Provider(error) => language.problem(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::{
        clarification::{ProjectId, TurnId},
        feature::Binding,
        implementation::{Candidate, Evidence},
    };

    fn task(stage: Stage, exit: Option<i32>) -> Implementation {
        Implementation {
            request: Request {
                brief: "Add the feature".to_owned(),
                criteria: "Handle a valid case".to_owned(),
                command: "test".to_owned(),
            },
            stage,
            candidate: Some(Candidate {
                sha: "candidate".to_owned(),
                files: vec!["file".to_owned()],
                diff: "diff".to_owned(),
            }),
            evidence: exit.map(|exit| Evidence {
                exit: Some(exit),
                duration_ms: 12,
                output: "test output".to_owned(),
            }),
        }
    }

    fn finished_run(task: Implementation) -> Run {
        let id = "11111111-2222-4333-8444-555555555555";
        let project = ProjectId::parse(id).unwrap();
        Run {
            id: id.parse().unwrap(),
            profile: Profile::LocalCodex,
            revision: 6,
            repository: PathBuf::from("fixture"),
            base: "base".into(),
            branch: "axiom/test".into(),
            path: PathBuf::from("worktrees").join(id),
            phase: Phase::Bound,
            cancelled: false,
            project: Some(project),
            binding: Some(Binding {
                project,
                thread: id.to_owned().try_into().unwrap(),
                turn: TurnId("turn".into()),
                status: AgentStatus::Completed,
            }),
            implementation: Some(task),
        }
    }

    #[test]
    fn only_a_current_candidate_with_a_passing_test_is_ready() {
        for language in [Language::English, Language::Italian] {
            let mut verified = task(Stage::Passed, Some(0));
            assert_eq!(verification_status(language, Some(&verified)).1, "verified");
            verified.stage = Stage::Stale;
            assert_eq!(verification_status(language, Some(&verified)).1, "warning");
            verified.stage = Stage::Passed;
            verified.candidate = None;
            assert_eq!(verification_status(language, Some(&verified)).1, "warning");
            assert_eq!(
                verification_status(language, Some(&task(Stage::Passed, None))).1,
                "warning"
            );
            assert_eq!(
                verification_status(language, Some(&task(Stage::Failed, Some(1)))).1,
                "failed"
            );
        }
    }

    #[test]
    fn missing_profile_observation_blocks_a_new_start() {
        let mut view = View::default();
        assert!(!view.can_start());
        view.observe(None);
        assert!(view.can_start());
        view.loaded = false;
        assert!(!view.can_start());
    }

    #[test]
    fn verification_after_recovery_requires_an_explicit_action() {
        let run = finished_run(task(Stage::Worker, None));
        let mut view = View::default();
        view.observe(Some(run.clone()));
        assert!(view.can_verify());
        assert!(!view.should_poll(true));
        assert!(!view.take_auto_verification(&run));

        view.auto_verify = Some(run.path.clone());
        assert!(view.should_poll(true));
        assert!(!view.should_poll(false));
        assert!(view.take_auto_verification(&run));
        assert!(!view.take_auto_verification(&run));
    }

    #[test]
    fn saved_passing_evidence_waits_for_current_checkout_observation() {
        let mut view = View::default();
        view.observe(Some(finished_run(task(Stage::Passed, Some(0)))));
        assert_eq!(status(Language::English, &view).2, "verified");
        assert!(view.should_poll(false));
        view.error = Some(Error::Storage);
        assert_eq!(status(Language::English, &view).2, "warning");
        view.require_observation();
        assert_eq!(status(Language::English, &view).2, "warning");
    }
}

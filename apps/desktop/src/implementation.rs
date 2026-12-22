mod delivery;

use crate::{
    canvas::{WorkspaceView, eligible, spawn_for_tool},
    discovery::{DiscoveryPanel, Report},
    messages::Language,
    profile_path,
};
use axiom_engine::feature::Journal;
use axiom_engine::{
    clarification::{Profile, valid_input},
    feature::{AgentStatus, Error, Phase, Run},
    implementation::{Implementation, Request, Stage, TestCommand},
};

use delivery::{Authorization, DeliveryPanel};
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
            repair_defects: vec![],
        }
    }
}

enum Action {
    Inspect,
    Start(PathBuf, Request),
    Verify,
    Cancel(Cancellation),
    Publish(Authorization),
    ReconcileDelivery(i64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cancellation {
    Abandon,
    ActiveThread,
    ConfirmStopped,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Activity {
    Inspecting,
    Starting,
    Verifying,
    Cancelling,
    Publishing,
    ReconcilingDelivery,
}

impl Action {
    fn is_delivery(&self) -> bool {
        matches!(self, Self::Publish(_) | Self::ReconcileDelivery(_))
    }

    fn activity(&self) -> Activity {
        match self {
            Self::Inspect => Activity::Inspecting,
            Self::Start(..) => Activity::Starting,
            Self::Verify => Activity::Verifying,
            Self::Cancel(_) => Activity::Cancelling,
            Self::Publish(_) => Activity::Publishing,
            Self::ReconcileDelivery(_) => Activity::ReconcilingDelivery,
        }
    }
}

#[derive(Default)]
pub(crate) struct View {
    run: Option<Run>,
    activity: Option<Activity>,
    queued_delivery: Option<Action>,
    error: Option<Error>,
    delivery_error: Option<Error>,
    loaded: bool,
}

impl View {
    pub(crate) fn busy(&self) -> bool {
        self.activity.is_some()
    }

    pub(crate) fn require_observation(&mut self) {
        // Returning to a running operation must not invalidate its observation
        // or consume an approval queued during inspection.
        if !self.busy() {
            self.loaded = false;
            self.error = None;
        }
    }

    fn can_start(&self) -> bool {
        self.loaded && self.run.as_ref().is_none_or(Run::permits_replacement)
    }

    fn can_verify(&self) -> bool {
        self.loaded && self.run.as_ref().is_some_and(can_verify)
    }

    fn publishable_run(&self) -> Option<&Run> {
        self.run.as_ref().filter(|run| {
            self.loaded
                && self.error.is_none()
                && run.delivery.is_none()
                && run.verified_head().is_some()
        })
    }

    // A background inspection must not disable the focused delivery button.
    // Accept one explicit click and recheck its approval after the read.
    fn accepts_delivery(&self) -> bool {
        matches!(self.activity, None | Some(Activity::Inspecting)) && self.queued_delivery.is_none()
    }

    fn can_reconcile(&self, revision: i64) -> bool {
        self.loaded
            && self.run.as_ref().is_some_and(|run| {
                run.revision == revision
                    && run
                        .delivery
                        .as_ref()
                        .is_some_and(|delivery| delivery.pending())
            })
    }

    fn cancellation(&self) -> Option<Cancellation> {
        let run = self.run.as_ref()?;
        if !self.loaded || run.cancelled {
            return None;
        }
        if verification_unconfirmed(run) {
            return Some(Cancellation::ConfirmStopped);
        }
        if thread_unconfirmed(run) {
            return Some(Cancellation::ActiveThread);
        }
        matches!(run.phase, Phase::Prepared | Phase::Registered).then_some(Cancellation::Abandon)
    }

    fn observe(&mut self, run: Option<Run>) {
        if self.run.as_ref().map(|run| run.id) != run.as_ref().map(|run| run.id) {
            self.delivery_error = None;
        }
        self.run = run;
        self.loaded = true;
    }

    fn should_poll(&self, online: bool, visible: bool) -> bool {
        !self.busy()
            && self.run.as_ref().is_some_and(|run| {
                (online && needs_t3_observation(run))
                    || (visible
                        && run.implementation.as_ref().is_some_and(|task| {
                            matches!(
                                task.stage,
                                Stage::Passed
                                    | Stage::Committed
                                    | Stage::Testing
                                    | Stage::Committing
                                    | Stage::Worker
                            ) && !run.cancelled
                        }))
            })
    }
}

fn can_verify(run: &Run) -> bool {
    run.completed()
        && run
            .implementation
            .as_ref()
            .is_some_and(|task| matches!(task.stage, Stage::Worker | Stage::Committed))
}

fn needs_t3_observation(run: &Run) -> bool {
    run.phase == Phase::Preparing || thread_unconfirmed(run)
}

fn thread_unconfirmed(run: &Run) -> bool {
    run.phase == Phase::Launching
        || (run.phase == Phase::Bound
            && run
                .binding
                .as_ref()
                .is_some_and(|binding| binding.status == AgentStatus::Running))
}

fn verification_unconfirmed(run: &Run) -> bool {
    run.implementation
        .as_ref()
        .is_some_and(|task| matches!(task.stage, Stage::Committing | Stage::Testing))
}

fn begin(selected: Signal<WorkspaceView>, state: Signal<View>, discovery: Report, action: Action) {
    if *selected.peek() == WorkspaceView::Implementation {
        dispatch(state, discovery, action);
    }
}

// User events must come from the visible tool. Already accepted work and
// observations of its original turn are independent of the displayed view.
fn dispatch(mut state: Signal<View>, discovery: Report, action: Action) {
    let available = eligible(discovery);
    {
        let current = state.peek();
        if (current.busy() && !(action.is_delivery() && current.accepts_delivery()))
            || match &action {
                Action::Inspect => false,
                Action::Start(..) => !available || !current.can_start(),
                Action::Verify => !available || !current.can_verify(),
                Action::Cancel(kind) => !available || current.cancellation() != Some(*kind),
                Action::Publish(approval) => !current
                    .publishable_run()
                    .is_some_and(|run| approval.matches(run)),
                Action::ReconcileDelivery(revision) => !current.can_reconcile(*revision),
            }
        {
            return;
        }
    }
    {
        let mut current = state.write();
        if current.activity == Some(Activity::Inspecting) {
            current.queued_delivery = Some(action);
            return;
        }
        current.activity = Some(action.activity());
        if action.is_delivery() {
            current.delivery_error = None;
        }
    }
    spawn_for_tool(state, async move {
        if let Err(error) = drive(state, action).await {
            let mut current = state.write();
            current.loaded = false;
            current.error = Some(error);
        }
        let next = {
            let mut current = state.write();
            current.activity = None;
            current
                .queued_delivery
                .take()
                .filter(|_| current.error.is_none())
        };
        if let Some(next) = next {
            dispatch(state, discovery, next);
        }
    });
}

async fn drive(mut state: Signal<View>, action: Action) -> Result<(), Error> {
    use axiom_background::workflows::{Command, Implementation as Intent, Reply};
    let delivery = action.is_delivery();
    let mut revision = state.peek().run.as_ref().map_or(0, |run| run.revision);
    let intent = match action {
        Action::Start(path, request) => Intent::Start(path, request),
        Action::Inspect => Intent::Inspect,
        Action::Verify => Intent::Verify,
        Action::Cancel(_) => Intent::Cancel,
        Action::Publish(grant) => {
            revision = grant.revision;
            Intent::Publish(grant.target, grant.head)
        }
        Action::ReconcileDelivery(expected) => {
            revision = expected;
            Intent::Reconcile
        }
    };
    let result = match crate::lifecycle::submit(Command::Implement(revision, intent)).await {
        Ok(Reply::Implementation(result)) => *result,
        Err(axiom_background::Error::Paused) => Err(Error::Busy),
        _ => Err(Error::Uncertain),
    };
    match result {
        Ok(run) => {
            let mut current = state.write();
            current.observe(run);
            current.error = None;
        }
        Err(error) => {
            let journal = crate::open_journal(&profile_path().ok_or(Error::Storage)?).await?;
            let saved = journal.current().await?;
            let mut current = state.write();
            current.observe(saved);
            if delivery {
                current.delivery_error = Some(error);
            } else {
                current.error = Some(error);
            }
        }
    }
    Ok(())
}

// Keep observing an active or cancelled local turn after leaving the tool.
// Idle verification evidence needs periodic checkout checks only while visible.
pub(crate) fn use_observation(
    selected: Signal<WorkspaceView>,
    state: Signal<View>,
    discovery: Report,
) {
    use_future(move || async move {
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let poll = state.peek().should_poll(
                eligible(discovery),
                *selected.peek() == WorkspaceView::Implementation,
            );
            if poll {
                dispatch(state, discovery, Action::Inspect);
            }
        }
    });
}

#[component]
pub(crate) fn ImplementationPanel(
    language: Language,
    selected: Signal<WorkspaceView>,
    discovery: Report,
    state: Signal<View>,
    draft: Signal<Draft>,
) -> Element {
    use_effect(move || begin(selected, state, discovery, Action::Inspect));
    let current = state.read();
    let online = eligible(discovery);
    let run = current.run.as_ref();
    let task = run.and_then(|run| run.implementation.as_ref());
    let (active, status, tone) = status(language, &current);
    let labels = language.messages();
    let text = language.implementation_messages();
    let pending_delivery = run
        .and_then(|run| run.delivery.as_ref())
        .is_some_and(|delivery| delivery.pending());
    let steps = [labels.request, text.implementation, text.verification];
    let dispatch = !current.busy() && online;
    let cancellation = current.cancellation();
    let model = Profile::MODEL;
    rsx! {
        div { class: "canvas implementation-canvas",
            div { class: "rail",
                strong { "T3 Code" }
                span { "{labels.local_project}" }
                if let Some(run) = run {
                    span { "{text.branch}" }
                    if let Ok(id) = axiom_engine::ids::RunId::try_from(run.id) {
                        crate::history::RecordedSettings { key: "{id}", language, run: id }
                    }
                    code { "{run.branch}" }
                    span { "{text.base_revision}" }
                    code { "{run.base}" }
                    span { "{text.isolated_checkout}" }
                    code { "{run.path.display()}" }
                    if let Some(binding) = &run.binding {
                        span { "{text.thread}" }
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
                        p { {problem(language, error, pending_delivery)} }
                    }
                    if !online && discovery.read().is_some() {
                        p { "{text.offline}" }
                    }
                }
                div { class: "implementation-actions",
                    button { id: "implementation-refresh", disabled: current.busy(),
                        onclick: move |_| begin(selected, state, discovery, Action::Inspect),
                        "{text.refresh}"
                    }
                    if current.can_verify() {
                        button { class: "primary", id: "implementation-verify", disabled: !dispatch,
                            onclick: move |_| begin(selected, state, discovery, Action::Verify),
                            "{text.verify}"
                        }
                    }
                    if let Some(kind) = cancellation {
                        button { id: "implementation-cancel", disabled: !dispatch,
                            aria_describedby: (kind != Cancellation::Abandon).then_some("implementation-cancel-warning"),
                            onclick: move |_| begin(selected, state, discovery, Action::Cancel(kind)),
                            {cancellation_action(language, kind)}
                        }
                    }
                }
                if let Some(warning) = cancellation.and_then(|kind| cancellation_warning(language, kind)) {
                    small { class: "implementation-warning", id: "implementation-cancel-warning", "{warning}" }
                }
                if let Some(task) = task {
                    {details(language, task)}
                    DeliveryPanel { language, selected, discovery, state }
                }
                if run.is_none() {
                    RequestForm { language, selected, discovery, state, draft }
                } else if current.can_start() {
                    details { class: "implementation-new",
                        summary { "{text.new_request}" }
                        RequestForm { language, selected, discovery, state, draft }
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
    selected: Signal<WorkspaceView>,
    discovery: Report,
    state: Signal<View>,
    mut draft: Signal<Draft>,
) -> Element {
    let text = language.implementation_messages();
    let inputs = draft.read();
    let current = state.read();
    let busy = current.busy();
    let disabled = busy || !current.can_start() || !eligible(discovery) || !inputs.valid();
    let repository = text.repository;
    let criteria = text.criteria;
    let command = text.command;
    let command_help = text.command_help;
    let warning = text.execution_warning;
    let local_note = text.local_note;
    rsx! {
        form { class: "implementation-form",
            onsubmit: move |event| {
                event.prevent_default();
                let inputs = draft.peek();
                if inputs.valid() {
                    begin(selected, state, discovery, Action::Start(PathBuf::from(&inputs.repository), inputs.request()));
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
            small { class: "implementation-warning", id: "implementation-billing",
                "{text.billing_warning}"
            }
            small { "{local_note}" }
            button { class: "primary", id: "implementation-start", r#type: "submit",
                aria_describedby: "implementation-warning implementation-billing", disabled,
                "{text.start}"
            }
        }
    }
}

// The activity feed never receives raw streams. In the private evidence
// viewer, withhold an entire transcript on assignments, credentials or opaque
// tokens, including continuation lines and provider-specific formats.
fn private_output(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    output.contains('=')
        || output.chars().any(|c| c.is_control() && !c.is_whitespace())
        || [
            "authorization",
            "password",
            "passwd",
            "_pass",
            "pass:",
            "secret",
            "private key",
            "api_key",
            "api-key",
            "apikey",
            "access_key",
            "token",
            "bearer ",
            "cookie:",
            "ghp_",
            "github_pat_",
            "gho_",
            "ghu_",
            "ghs_",
            "ghr_",
            "xoxb-",
            "akia",
        ]
        .iter()
        .any(|pattern| lower.contains(pattern))
        || output.split_whitespace().any(|word| {
            word.trim_start_matches(|c: char| !c.is_ascii_alphanumeric())
                .starts_with("sk-")
                || word.split_once('@').is_some_and(|(user, host)| {
                    !user.is_empty() && (host.contains('.') || user.contains(':'))
                })
                || word
                    .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-'))
                    .any(|value| value.len() >= 32)
        })
}

fn details(language: Language, task: &Implementation) -> Element {
    let text = language.implementation_messages();
    let empty_output = text.empty_output;
    let no_exit = text.no_exit;
    let request = &task.request;
    rsx! {
        details { class: "implementation-evidence", open: true,
            summary { "{language.messages().request}" }
            p { "{request.brief}" }
            strong { "{text.criteria}" }
            p { "{request.criteria}" }
        }
        section { class: "implementation-evidence",
            h2 { "{text.required_test}" }
            code { id: "implementation-test-command", "{request.command}" }
            if let Some(evidence) = &task.evidence {
                p { "{text.verification_directory}" }
                code { id: "implementation-verification-directory", "{evidence.directory.display()}" }
                if evidence.checkout_changed {
                    p { class: "implementation-warning",
                        "{text.checkout_changed}"
                    }
                }
                p { id: "implementation-test-metadata",
                    if let Some(exit) = evidence.exit {
                        "{text.exit_code}" " {exit} · {evidence.duration_ms} ms"
                    } else {
                        "{no_exit} · {evidence.duration_ms} ms"
                    }
                }
                details {
                    summary { "{text.test_output}" }
                    if evidence.output.is_empty() {
                        p { "{empty_output}" }
                    } else if private_output(&evidence.output) {
                        p { "{text.protected_output}" }
                    } else {
                        pre { id: "implementation-test-output", tabindex: "0", "{evidence.output}" }
                    }
                }
            } else {
                p { "{text.no_result}" }
            }
        }
        if let Some(candidate) = &task.candidate {
            section { class: "implementation-evidence",
                h2 { "{text.candidate}" }
                code { id: "implementation-sha", "{candidate.sha}" }
                details {
                    summary { "{text.changed_files}" " ({candidate.files.len()})" }
                    ul { id: "implementation-files",
                        for file in &candidate.files {
                            li { code { "{file}" } }
                        }
                    }
                }
                details {
                    summary { "{text.diff}" }
                    pre { id: "implementation-diff", tabindex: "0", "{candidate.diff}" }
                }
            }
        }
    }
}

fn status(language: Language, view: &View) -> (usize, &'static str, &'static str) {
    let text = language.implementation_messages();
    if view.activity == Some(Activity::Starting) {
        return (0, text.starting, "working");
    }
    if view.activity == Some(Activity::Verifying) {
        return (2, text.verifying, "working");
    }
    if view.activity == Some(Activity::Cancelling) {
        return (1, text.cancelling, "working");
    }
    if view.activity == Some(Activity::Publishing) {
        return (2, language.delivery_messages().publishing, "working");
    }
    if view.activity == Some(Activity::ReconcilingDelivery) {
        return (2, language.delivery_messages().reconciling, "working");
    }
    let Some(run) = &view.run else {
        return if view.loaded {
            (0, text.new_local, "")
        } else if view.error.is_some() {
            (0, text.status_unavailable, "warning")
        } else {
            (0, text.checking_saved, "working")
        };
    };
    if !view.loaded
        || (view.error.is_some()
            && run
                .implementation
                .as_ref()
                .is_some_and(|task| task.stage == Stage::Passed))
    {
        return (2, text.status_unconfirmed, "warning");
    }
    if run.cancelled {
        return if thread_unconfirmed(run) {
            (1, text.thread_may_continue, "warning")
        } else if verification_unconfirmed(run) {
            (2, text.verification_abandoned, "warning")
        } else if run.phase == Phase::Bound && run.binding.is_some() {
            (1, text.thread_ended, "warning")
        } else {
            (0, text.request_abandoned, "warning")
        };
    }
    let (active, label, tone) = match run.phase {
        Phase::Preparing => (0, text.checkout_unconfirmed, "warning"),
        Phase::Collision => (0, text.checkout_in_use, "failed"),
        Phase::Prepared => (0, text.checkout_prepared, ""),
        Phase::Registering => (1, text.registration_unconfirmed, "warning"),
        Phase::Registered => (1, text.project_registered, ""),
        Phase::Launching => (1, text.launch_unconfirmed, "warning"),
        Phase::Rejected => (1, text.launch_rejected, "failed"),
        Phase::Removing => (0, text.removal_unconfirmed, "warning"),
        Phase::Removed => (0, text.checkout_removed, ""),
        Phase::Bound => match run.binding.as_ref().map(|binding| binding.status) {
            Some(AgentStatus::Running) => (1, text.agent_working, "working"),
            Some(AgentStatus::Failed) => (1, text.agent_failed, "failed"),
            Some(AgentStatus::Interrupted) => (1, text.agent_interrupted, "failed"),
            None => (1, text.thread_unconfirmed, "warning"),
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
    let text = language.implementation_messages();
    match task.map(|task| task.stage) {
        Some(Stage::Passed)
            if task.is_some_and(|task| {
                task.candidate.is_some()
                    && task.evidence.as_ref().is_some_and(|evidence| {
                        evidence.exit == Some(0) && !evidence.checkout_changed
                    })
            }) =>
        {
            (text.ready, "verified")
        }
        Some(Stage::Committing) => (text.commit_unconfirmed, "warning"),
        Some(Stage::Testing) => (text.test_unconfirmed, "warning"),
        Some(Stage::Stale) => (text.stale, "warning"),
        Some(Stage::Failed) => (text.failed, "failed"),
        _ => (text.test_pending, "warning"),
    }
}

fn problem(language: Language, error: Error, pending_delivery: bool) -> &'static str {
    let text = language.implementation_messages();
    match error {
        Error::InvalidInput => text.invalid_input,
        Error::Git => text.git_error,
        Error::Destination => language.delivery_messages().destination_error,
        Error::Forge => language.delivery_messages().forge_error,
        Error::NoChanges => text.no_changes,
        Error::InvalidCandidate => text.invalid_candidate,
        Error::ReviewTooLarge
        | Error::UnsupportedPatch
        | Error::PatchTooLarge
        | Error::RepairTooLarge
        | Error::ArchiveTooLarge => language.review_error(error),
        Error::TestUnavailable => text.test_unavailable,
        Error::Collision => text.collision,
        Error::Unowned => text.unowned,
        Error::Dirty => text.dirty,
        Error::Storage => text.storage,
        Error::Stale => text.stale_run,
        Error::Busy => text.busy,
        Error::Uncertain if pending_delivery => language.delivery_messages().unconfirmed_error,
        Error::Uncertain => text.uncertain,
        Error::Provider(error) => language.problem(error),
    }
}

fn cancellation_action(language: Language, kind: Cancellation) -> &'static str {
    let text = language.implementation_messages();
    match kind {
        Cancellation::Abandon => text.abandon,
        Cancellation::ActiveThread => text.cancel_active,
        Cancellation::ConfirmStopped => text.confirm_stopped,
    }
}

fn cancellation_warning(language: Language, kind: Cancellation) -> Option<&'static str> {
    let text = language.implementation_messages();
    match kind {
        Cancellation::Abandon => None,
        Cancellation::ActiveThread => Some(text.active_warning),
        Cancellation::ConfirmStopped => Some(text.stopped_warning),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn private_transcripts_are_hidden_as_a_unit() {
        for text in [
            "ok\nAuthorization: Basic dummy",
            "ghp_example",
            "API_KEY=dummy",
            "DB_PASS=example",
            "OTHER_VALUE=example",
            "0123456789abcdef0123456789abcdef",
            "db_pass: example",
            "user@example.invalid",
            "sk-example",
            "-----BEGIN PRIVATE KEY-----\nexample",
            "https://user:pass@example.invalid",
        ] {
            assert!(super::private_output(text));
        }
        assert!(!super::private_output(
            "test result: ok. 4 passed, 0 failed"
        ));
        assert!(!super::private_output("task-1 @ noon"));
    }

    use super::*;
    use axiom_engine::{
        clarification::{ProjectId, TurnId},
        feature::Binding,
        implementation::{Candidate, Evidence},
    };

    pub(super) fn task(stage: Stage, exit: Option<i32>) -> Implementation {
        Implementation {
            request: Request {
                brief: "Add the feature".to_owned(),
                criteria: "Handle a valid case".to_owned(),
                command: "test".to_owned(),
                repair_defects: vec![],
            },
            stage,
            candidate: Some(Candidate {
                sha: "a".repeat(40).try_into().unwrap(),
                files: vec!["file".to_owned()],
                diff: "diff".to_owned(),
            }),
            evidence: exit.map(|exit| Evidence {
                directory: PathBuf::from("worktrees/verification"),
                checkout_changed: false,
                exit: Some(exit),
                duration_ms: 12,
                output: "test output".to_owned(),
            }),
        }
    }

    pub(super) fn finished_run(mut task: Implementation) -> Run {
        let id = "11111111-2222-4333-8444-555555555555";
        let project = ProjectId::parse(id).unwrap();
        let path = PathBuf::from("worktrees").join(id);
        if let Some(evidence) = &mut task.evidence {
            evidence.directory = path.with_file_name(format!("{id}-check"));
        }
        Run {
            id: id.parse().unwrap(),
            profile: Profile::LocalCodex,
            revision: 6,
            repository: PathBuf::from("fixture"),
            base: "base".into(),
            branch: "axiom/test".into(),
            path,
            phase: Phase::Bound,
            cancelled: false,
            project: Some(project),
            binding: Some(Binding {
                measurement: None,
                project,
                thread: id.to_owned().try_into().unwrap(),
                turn: TurnId("turn".into()),
                status: AgentStatus::Completed,
                dispositions: Default::default(),
            }),
            prompt_bytes: None,
            implementation: Some(task),
            delivery: None,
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
        // A refresh can only observe. View has no verification grant.
        assert!(view.should_poll(true, true));
        assert!(!view.should_poll(true, false));
    }

    #[test]
    fn saved_passing_evidence_waits_for_current_checkout_observation() {
        let mut view = View::default();
        view.observe(Some(finished_run(task(Stage::Passed, Some(0)))));
        assert_eq!(status(Language::English, &view).2, "verified");
        assert!(view.should_poll(false, true));
        view.error = Some(Error::Storage);
        assert_eq!(status(Language::English, &view).2, "warning");
        view.require_observation();
        assert_eq!(status(Language::English, &view).2, "warning");
    }

    #[test]
    fn switching_away_preserves_an_active_turn_without_duplicate_inspection() {
        let mut run = finished_run(task(Stage::Worker, None));
        run.binding.as_mut().unwrap().status = AgentStatus::Running;
        let mut view = View::default();
        view.observe(Some(run));
        view.activity = Some(Activity::Inspecting);
        view.require_observation();
        assert!(!view.should_poll(true, true));
        assert!(!view.should_poll(true, false));
        assert!(!view.can_start());
        view.activity = None;
        assert!(view.should_poll(true, false));
        assert!(view.cancellation() == Some(Cancellation::ActiveThread));
        view.run.as_mut().unwrap().cancelled = true;
        assert!(view.should_poll(true, false));
        view.observe(Some(finished_run(task(Stage::Passed, Some(0)))));
        assert!(!view.should_poll(true, false));
        assert!(view.should_poll(true, true));
    }

    #[test]
    fn cancelled_threads_are_observed_until_their_original_turn_ends() {
        let mut run = finished_run(task(Stage::Worker, None));
        run.binding.as_mut().unwrap().status = AgentStatus::Running;
        let mut view = View::default();
        view.observe(Some(run.clone()));
        assert!(view.cancellation() == Some(Cancellation::ActiveThread));

        run.cancelled = true;
        view.observe(Some(run.clone()));
        assert!(view.cancellation().is_none());
        assert!(view.should_poll(true, true));
        assert!(!view.can_start());
        assert_eq!(
            status(Language::English, &view).1,
            Language::English
                .implementation_messages()
                .thread_may_continue
        );

        run.binding.as_mut().unwrap().status = AgentStatus::Completed;
        view.observe(Some(run.clone()));
        assert!(!view.should_poll(true, true));

        assert!(view.can_start());
    }

    #[test]
    fn unresolved_local_checks_require_the_process_exit_acknowledgement() {
        for stage in [Stage::Testing, Stage::Committing] {
            let mut view = View::default();
            let mut run = finished_run(task(stage, None));
            view.observe(Some(run.clone()));
            assert!(view.cancellation() == Some(Cancellation::ConfirmStopped));
            assert!(!view.can_verify());
            assert!(!view.can_start());

            run.cancelled = true;
            view.observe(Some(run));
            assert!(view.can_start());
            assert!(!view.can_verify());
            assert!(view.cancellation().is_none());
            assert_eq!(
                status(Language::English, &view).1,
                Language::English
                    .implementation_messages()
                    .verification_abandoned
            );
        }
    }
}

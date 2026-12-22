//! Public host CLI v0.1.16. No linked targets and no fallback provider.
use super::{Reply, T3, cli, discover};
use axiom_engine::analytics::Measurement;
use axiom_engine::{
    clarification::{
        Error, LocalThreads, Observation, Profile, ProjectId, Run, Status, ThreadId, TurnId,
    },
    feature::LaunchError,
    provider::{Discovery, DiscoveryError, Operation, Readiness},
};
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Clone, PartialEq)]
pub struct LocalCli(PathBuf);

impl T3 {
    pub const VERSION: &str = "0.1.16";

    pub fn can_start_service(report: &Discovery) -> bool {
        report.version == Self::VERSION && report.server == Readiness::NotReady
    }

    /// Bind the qualified launcher path to the same discovery snapshot as the UI.
    pub async fn local(&self) -> Result<(Discovery, Option<LocalCli>), DiscoveryError> {
        let (report, cli) = self.for_recovery().await?;
        Ok((
            report,
            if cli::config::unconfigured() {
                None
            } else {
                cli
            },
        ))
    }

    /// Only the original-session reconciliation paths can use a default
    /// profile. The launcher independently rejects mutating commands.
    pub async fn for_recovery(&self) -> Result<(Discovery, Option<LocalCli>), DiscoveryError> {
        use Operation::*;
        let path = cli::locate().await?;
        let report = discover(&path).await?;
        let enabled = report.version == Self::VERSION
            && report.server == Readiness::Ready
            && [Start, List, Send, Show]
                .into_iter()
                .all(|op| report.require(op).is_ok());
        Ok((report, enabled.then_some(LocalCli(path))))
    }
}

fn title(run: &Run) -> String {
    format!("Axiom {}", run.id)
}

fn prepared(text: &str) -> Measurement {
    Measurement::prompt(text, simulated())
}

fn simulated() -> bool {
    cfg!(test) || std::env::var_os("AXIOM_SIMULATED_T3").is_some_and(|v| v == "1")
}

fn decode<T: serde::de::DeserializeOwned>(data: &str) -> Result<T, Error> {
    serde_json::from_str(data).map_err(|_| Error::Unexpected)
}

fn diagnostic(args: &[&str], error: &str) -> Error {
    match args {
        ["thread", "start", ..]
            if error.starts_with(&format!(
                "Model {} is not advertised by provider codex. Advertised models: ",
                args.windows(2)
                    .find(|pair| pair[0] == "--model")
                    .map_or(Profile::MODEL, |pair| pair[1])
            )) && error.ends_with("; orchestrator_capabilities with search finds them.") =>
        {
            Error::ModelUnavailable
        }
        ["thread", "show", id, "--json"]
            if error
                == format!(
                    "Thread {id} is no longer available. Thread ids belong to one environment: for a thread on a linked one, find it with `t3_environment_links` and pass its `environmentId` to a tool that takes one."
                ) =>
        {
            Error::Missing
        }
        _ if error.starts_with("No T3 Code project matches ") => Error::Missing,
        _ => Error::Unavailable,
    }
}

fn route(profile: Profile) -> (&'static str, &'static str) {
    match profile {
        Profile::LocalCodex => (Profile::MODEL, "medium"),
        Profile::TerraHigh => ("gpt-6.1-terra", "high"),
    }
}

impl LocalCli {
    async fn call<T: serde::de::DeserializeOwned + Send + 'static>(
        &self,
        args: &[&str],
        input: Option<cli::Input<'_>>,
    ) -> Result<T, Error> {
        Self::decode_reply(args, cli::execute(&self.0, args, input).await).await
    }

    async fn decode_reply<T: serde::de::DeserializeOwned + Send + 'static>(
        args: &[&str],
        result: Result<Reply, DiscoveryError>,
    ) -> Result<T, Error> {
        match result {
            Ok(Reply::Success(text)) if matches!(args, ["thread", "show" | "list", ..]) => {
                tokio::task::spawn_blocking(move || decode(&text))
                    .await
                    .map_err(|_| Error::Unexpected)?
            }
            Ok(Reply::Success(text)) => decode(&text),
            Ok(Reply::Failure(error)) => Err(diagnostic(args, error.trim())),
            Err(DiscoveryError::Timeout) => Err(Error::Timeout),
            Err(DiscoveryError::Denied) => Err(Error::Denied),
            Err(DiscoveryError::InvalidOutput) if args.starts_with(&["thread", "list"]) => {
                Err(Error::HistoryTooLarge)
            }
            Err(DiscoveryError::InvalidOutput) => Err(Error::Unexpected),
            _ => Err(Error::Unavailable),
        }
    }

    // With no selection flags, configure is a read on CLI 0.1.16.
    // Show supplies the original thread and turn, but omits effort.
    async fn check_selection(
        &self,
        thread: ThreadId,
        model: &str,
        effort: &str,
    ) -> Result<(), Error> {
        let selection: Selection = self
            .call(
                &["thread", "configure", &thread.to_string(), "--json"],
                None,
            )
            .await?;
        selection.check(model, effort)
    }

    async fn start_turn(
        &self,
        project: ProjectId,
        title: &str,
        prompt: cli::Input<'_>,
        model: &str,
        effort: &str,
        timeout_secs: u32,
    ) -> Result<(ThreadId, TurnId), Error> {
        self.start_turn_tracked(project, title, prompt, model, effort, timeout_secs)
            .await
            .map_err(|failure| match failure {
                LaunchError::Unsent(error) | LaunchError::PossiblySent(error) => error,
            })
    }

    async fn start_turn_tracked(
        &self,
        project: ProjectId,
        title: &str,
        prompt: cli::Input<'_>,
        model: &str,
        effort: &str,
        timeout_secs: u32,
    ) -> Result<(ThreadId, TurnId), LaunchError> {
        let args = [
            "thread",
            "start",
            &project.to_string(),
            "-",
            "--provider",
            "codex",
            "--model",
            model,
            "--option",
            effort,
            "--title",
            title,
            "--json",
        ];
        let result = cli::execute_start(&self.0, &args, prompt, timeout_secs).await;
        let unsent = matches!(result, Err(cli::InvocationError::NotStarted(_)));
        let reply: Receipt = Self::decode_reply(&args, result.map_err(cli::InvocationError::cause))
            .await
            .map_err(if unsent {
                LaunchError::Unsent
            } else {
                LaunchError::PossiblySent
            })?;
        if reply.project_id != Some(project) {
            return Err(LaunchError::PossiblySent(Error::Uncertain));
        }
        Ok((reply.thread_id, reply.run_id))
    }

    async fn list(&self, project: ProjectId) -> Result<Vec<Listing>, Error> {
        let entries: Vec<Listing> = self
            .call(
                &[
                    "thread",
                    "list",
                    "--project",
                    &project.to_string(),
                    "--json",
                ],
                None,
            )
            .await?;
        if entries.iter().any(|entry| entry.project_id != project) {
            return Err(Error::Stale);
        }
        Ok(entries)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Selection {
    instance_id: String,
    model: String,
    options: Vec<SelectionOption>,
}

#[derive(Deserialize)]
struct SelectionOption {
    id: String,
    value: serde_json::Value,
}

impl Selection {
    fn check(&self, model: &str, effort: &str) -> Result<(), Error> {
        let mut efforts = self.options.iter().filter(|o| o.id == "reasoningEffort");
        if self.instance_id != "codex"
            || self.model != model
            || !efforts.next().is_some_and(|o| o.value == effort)
            || efforts.next().is_some()
        {
            return Err(Error::Stale);
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listing {
    link: Option<String>,
    title: String,
    project_id: ProjectId,
    thread_id: ThreadId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    thread_id: ThreadId,
    project_id: Option<ProjectId>,
    run_id: TurnId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Detail {
    #[serde(flatten)]
    listing: Listing,
    model: String,
    provider_instance_id: String,
    status: String,
    latest_run_id: Option<TurnId>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    active_run_id: Option<TurnId>,
    run_count: u32,
    pending_request_count: u32,
    #[serde(default)]
    pending_question_request_ids: Vec<String>,
    #[serde(default)]
    pending_background_tasks: Vec<serde_json::Value>,
    archived: bool,
    #[serde(default)]
    read_only: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    role: String,
    run_id: Option<TurnId>,
    text: String,
}

#[derive(Deserialize)]
struct Report {
    thread: Detail,
    messages: Vec<Message>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    question: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResultMessage {
    result: String,
}

impl Report {
    // Only call after validating thread, project, route and the one user
    // message for this run. A streaming fragment is not a final answer.
    fn measurement(&self, turn: &TurnId) -> Measurement {
        let bytes = |role: &str| {
            self.messages
                .iter()
                .rfind(|m| m.run_id.as_ref() == Some(turn) && m.role == role)
                .map(|m| m.text.len() as u64)
        };
        Measurement {
            simulated: simulated(),
            echoed: true,
            prompt_bytes: bytes("user"),
            response_bytes: if !self.pending()
                && self.thread.active_run_id.is_none()
                && matches!(
                    self.thread.status.as_str(),
                    "completed" | "failed" | "cancelled" | "interrupted" | "rolled_back"
                ) {
                bytes("assistant")
            } else {
                None
            },
            ..Measurement::default()
        }
    }

    fn check(
        &self,
        project: ProjectId,
        thread: ThreadId,
        expected_title: &str,
        profile: Profile,
    ) -> Result<TurnId, Error> {
        let turn = self.identity(project, thread, expected_title, route(profile).0)?;
        if self.pending() {
            return Err(Error::NativeRequest);
        }
        Ok(turn)
    }

    fn pending(&self) -> bool {
        let t = &self.thread;
        t.pending_request_count > 0
            || !t.pending_question_request_ids.is_empty()
            || !t.pending_background_tasks.is_empty()
    }

    fn identity(
        &self,
        project: ProjectId,
        thread: ThreadId,
        expected_title: &str,
        expected_model: &str,
    ) -> Result<TurnId, Error> {
        let t = &self.thread;
        if t.listing.thread_id != thread
            || t.listing.project_id != project
            || t.listing.title != expected_title
            || t.provider_instance_id != "codex"
            || t.model != expected_model
            || t.archived
            || t.read_only
        {
            return Err(Error::Stale);
        }
        if t.active_run_id.is_some() && t.active_run_id != t.latest_run_id {
            return Err(Error::Uncertain);
        }
        t.latest_run_id.clone().ok_or(Error::Uncertain)
    }

    fn observe(&self, run: &Run, thread: ThreadId) -> Result<Observation, Error> {
        let turn = self.check(run.project, thread, &title(run), Profile::LocalCodex)?;
        let t = &self.thread;
        let answering = run.answer_key.is_some();
        let expected = if answering { &run.second } else { &run.first };
        if turn.0.is_empty()
            || expected.as_ref().is_some_and(|id| id != &turn)
            || answering && run.first.as_ref() == Some(&turn)
            || t.run_count != if answering { 2 } else { 1 }
        {
            return Err(Error::Uncertain);
        }
        let mut current = self
            .messages
            .iter()
            .filter(|msg| msg.run_id.as_ref() == Some(&turn));
        let mut sent = current.clone().filter(|msg| msg.role == "user");
        let prepared = if answering {
            run.second_measurement
        } else {
            run.first_measurement
        };
        if !sent.next().is_some_and(|msg| {
            msg.text.starts_with(&run.marker())
                && prepared
                    .and_then(|m| m.prompt_bytes)
                    .is_none_or(|n| n == msg.text.len() as u64)
        }) || sent.next().is_some()
        {
            return Err(Error::Uncertain);
        }
        let status = match t.status.as_str() {
            "preparing" | "running" | "queued" | "starting" => Status::Running,
            "waiting" => return Err(Error::NativeRequest),
            _ if t.active_run_id.is_some() => return Err(Error::Uncertain),
            "cancelled" | "interrupted" | "rolled_back" => Status::Interrupted,
            "failed" => Status::Failed,
            "completed" => {
                let last = current
                    .rfind(|msg| msg.role == "assistant")
                    .ok_or(Error::Unexpected)?;
                // Only a verified, inactive turn with an actual assistant
                // message can be considered a terminal protocol failure.
                let text = if answering {
                    decode::<ResultMessage>(&last.text).map(|body| body.result)
                } else {
                    decode::<Question>(&last.text).map(|body| body.question)
                };
                match text {
                    Ok(text)
                        if last.text.trim_start().starts_with('{') && !text.trim().is_empty() =>
                    {
                        Status::Reply(text)
                    }
                    _ => Status::InvalidReply,
                }
            }
            _ => return Err(Error::Unexpected),
        };
        Ok(Observation {
            // Do not rotate a legacy reference-only clarification revision on
            // a poll that has no answer. It carries the recovery confidence.
            measurement: (!matches!(status, Status::Running) || prepared.is_some())
                .then(|| self.measurement(&turn)),
            turn,
            status,
        })
    }
}

async fn require_flags(
    cli: &impl super::Probe,
    command: &str,
    sub: &str,
    required: &[&str],
) -> Result<(), Error> {
    let Ok(Reply::Success(help)) = cli.run(&[command, sub, "--help"]).await else {
        return Err(Error::Unavailable);
    };
    if crate::flags(&help, &format!("{command} {sub}"), required) != crate::Support::Supported {
        return Err(Error::Unavailable);
    }
    Ok(())
}

// One-turn workflows must be able to inspect their original messages.
async fn require_thread_flags(cli: &impl super::Probe) -> Result<(), Error> {
    require_flags(cli, "thread", "show", &["--json", "--messages"]).await?;
    require_flags(
        cli,
        "thread",
        "start",
        &["--json", "--title", "--option", "--provider", "--model"],
    )
    .await
}

// v0.1.16 resolves by ID before falling back to a relative path. Force
// path resolution of the *same* UUID first, in the same working directory.
async fn exclude_path(cli: &impl super::Probe, project: ProjectId) -> Result<(), Error> {
    let relative = format!("./{project}");
    let reply = cli
        .run(&["thread", "list", "--project", &relative, "--json"])
        .await;
    match reply {
        Ok(Reply::Failure(error)) if super::project_missing(error.trim(), &relative) => Ok(()),
        Err(DiscoveryError::Timeout) => Err(Error::Timeout),
        Err(DiscoveryError::Denied) => Err(Error::Denied),
        _ => Err(Error::ProjectAmbiguous),
    }
}

impl LocalThreads for LocalCli {
    fn simulated(&self) -> bool {
        simulated()
    }

    async fn check_project(&self, project: ProjectId) -> Result<(), Error> {
        exclude_path(&self.0, project).await?;
        self.list(project).await.map(|_| ())
    }

    async fn launch(&self, run: &Run, brief: &str) -> Result<(ThreadId, TurnId), Error> {
        let prompt = run.prompt(brief);
        self.start_turn(
            run.project,
            &title(run),
            cli::Input::Standard(&prompt),
            Profile::MODEL,
            "reasoningEffort=medium",
            30,
        )
        .await
    }

    async fn find(&self, run: &Run) -> Result<Option<ThreadId>, Error> {
        let entries = self.list(run.project).await?;
        let mut matches = entries.iter().filter(|entry| entry.title == title(run));
        let thread = matches.next();
        if matches.next().is_some() {
            return Err(Error::Uncertain);
        }
        Ok(thread.map(|entry| entry.thread_id))
    }

    async fn inspect(&self, run: &Run, thread: ThreadId) -> Result<Observation, Error> {
        let report: Report = self
            .call(&["thread", "show", &thread.to_string(), "--json"], None)
            .await?;
        report.observe(run, thread)
    }

    async fn send(&self, run: &Run, thread: ThreadId, answer: &str) -> Result<TurnId, Error> {
        let prompt = run.prompt(answer);
        let reply: Receipt = self
            .call(
                &["thread", "send", &thread.to_string(), "-", "--json"],
                Some(cli::Input::Standard(&prompt)),
            )
            .await?;
        if reply.thread_id != thread || run.first.as_ref() == Some(&reply.run_id) {
            return Err(Error::Uncertain);
        }
        Ok(reply.run_id)
    }
}

mod feature;
pub use feature::{PlanningRegistration, WorkerCli};
mod inspection;
mod planning;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod launch_tests {
    use super::*;

    async fn start(cli: &LocalCli, text: &str) -> Result<(ThreadId, TurnId), LaunchError> {
        cli.start_turn_tracked(
            ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap(),
            "worker",
            cli::Input::Standard(text),
            Profile::MODEL,
            "reasoningEffort=medium",
            30,
        )
        .await
    }

    #[tokio::test]
    async fn invalid_path_and_oversized_input_are_unsent() {
        let cli = LocalCli(PathBuf::from("relative"));
        assert_eq!(
            start(&cli, "brief").await,
            Err(LaunchError::Unsent(Error::Unavailable))
        );
        assert_eq!(
            start(&cli, &"x".repeat(cli::MAX_INPUT + 1)).await,
            Err(LaunchError::Unsent(Error::Unexpected))
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn only_a_failed_spawn_is_unsent_even_when_receipts_are_missing() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let cli = LocalCli(dir.path().join("t3"));
        fs::write(
            &cli.0,
            "#!/bin/sh\ncat >/dev/null\necho started >> calls\ncat receipt\n",
        )
        .unwrap();
        fs::set_permissions(&cli.0, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            start(&cli, "brief").await,
            Err(LaunchError::Unsent(Error::Denied))
        );
        assert!(!dir.path().join("calls").exists());
        fs::set_permissions(&cli.0, fs::Permissions::from_mode(0o700)).unwrap();
        let wrong_project = r#"{"projectId":"01111111-2222-4333-a444-555555555556","threadId":"mcp:82f3adb5-10a2-4aa3-88dc-cfe364151c28","runId":"turn"}"#;
        for (receipt, cause) in [
            ("", Error::Unexpected),
            ("malformed", Error::Unexpected),
            (&"x".repeat(65537), Error::Unexpected),
            (wrong_project, Error::Uncertain),
        ] {
            fs::write(dir.path().join("receipt"), receipt).unwrap();
            assert_eq!(
                start(&cli, "brief").await,
                Err(LaunchError::PossiblySent(cause))
            );
        }
        assert_eq!(
            fs::read_to_string(dir.path().join("calls"))
                .unwrap()
                .lines()
                .count(),
            4
        );
    }
}

//! Public host CLI v0.1.16. No linked targets and no fallback provider.
use super::{Reply, T3, cli, discover};
use axiom_engine::{
    clarification::{Error, LocalThreads, Observation, ProjectId, Run, Status, ThreadId, TurnId},
    provider::{Discovery, DiscoveryError, Operation, Readiness},
};
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Clone, PartialEq)]
pub struct LocalCli(PathBuf);

impl T3 {
    /// Bind the qualified launcher path to the same discovery snapshot as the UI.
    pub async fn local(&self) -> Result<(Discovery, Option<LocalCli>), DiscoveryError> {
        use Operation::*;
        let path = cli::locate().await?;
        let report = discover(&path).await?;
        let enabled = report.version == "0.1.16"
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

fn marker(run: &Run) -> String {
    format!("Axiom {}\n", run.answer_key.unwrap_or(run.id))
}

fn decode<T: serde::de::DeserializeOwned>(data: &str) -> Result<T, Error> {
    serde_json::from_str(data).map_err(|_| Error::Unexpected)
}

fn diagnostic(error: &str) -> Error {
    if error.starts_with("Model gpt-6.2-sol is not advertised by provider codex.") {
        Error::ModelUnavailable
    } else if error.starts_with("No T3 Code project matches ") || error.contains("Thread not found")
    {
        Error::Missing
    } else {
        Error::Unavailable
    }
}

impl LocalCli {
    async fn call<T: serde::de::DeserializeOwned>(
        &self,
        args: &[&str],
        input: Option<&str>,
    ) -> Result<T, Error> {
        match cli::execute(&self.0, args, input).await {
            Ok(Reply::Success(text)) => decode(&text),
            Ok(Reply::Failure(error)) => Err(diagnostic(error.trim())),
            Err(DiscoveryError::Timeout) => Err(Error::Timeout),
            Err(DiscoveryError::InvalidOutput) => Err(Error::Unexpected),
            _ => Err(Error::Unavailable),
        }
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
struct Listing {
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

impl Report {
    fn observe(&self, run: &Run, thread: ThreadId) -> Result<Observation, Error> {
        let t = &self.thread;
        if t.listing.thread_id != thread
            || t.listing.project_id != run.project
            || t.listing.title != title(run)
            || t.provider_instance_id != "codex"
            || t.model != "gpt-6.2-sol"
            || t.archived
            || t.read_only
        {
            return Err(Error::Stale);
        }
        if t.active_run_id.is_some() && t.active_run_id != t.latest_run_id {
            return Err(Error::Uncertain);
        }
        if t.pending_request_count > 0
            || !t.pending_question_request_ids.is_empty()
            || !t.pending_background_tasks.is_empty()
        {
            return Err(Error::NativeRequest);
        }
        let answering = run.answer_key.is_some();
        let turn = t.latest_run_id.clone().ok_or(Error::Uncertain)?;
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
        if !sent
            .next()
            .is_some_and(|msg| msg.text.starts_with(&marker(run)))
            || sent.next().is_some()
        {
            return Err(Error::Uncertain);
        }
        let status = match t.status.as_str() {
            "preparing" | "running" | "queued" | "starting" => Status::Running,
            "waiting" => return Err(Error::NativeRequest),
            "cancelled" | "interrupted" | "rolled_back" => Status::Interrupted,
            "failed" => Status::Failed,
            "completed" if t.active_run_id.is_none() => {
                let last = current
                    .rfind(|msg| msg.role == "assistant")
                    .ok_or(Error::Unexpected)?;
                let body: serde_json::Map<String, serde_json::Value> = decode(&last.text)?;
                let field = if answering { "result" } else { "question" };
                let text = body
                    .get(field)
                    .and_then(|v| v.as_str())
                    .filter(|s| body.len() == 1 && !s.trim().is_empty())
                    .ok_or(Error::Unexpected)?;
                Status::Reply(text.to_owned())
            }
            _ => return Err(Error::Unexpected),
        };
        Ok(Observation { turn, status })
    }
}

async fn check_sibling(cli: &impl super::Probe) -> Result<(), Error> {
    let reply = cli
        .run(&["thread", "list", "--project", super::NIL_PROJECT, "--json"])
        .await;
    match reply {
        Ok(Reply::Failure(error)) if super::nil_project_missing(error.trim()) => Ok(()),
        Err(DiscoveryError::Timeout) => Err(Error::Timeout),
        _ => Err(Error::ProjectAmbiguous),
    }
}

impl LocalThreads for LocalCli {
    async fn check_project(&self, project: ProjectId) -> Result<(), Error> {
        // T3 treats an unrecognized UUID as a path relative to the launcher.
        // An empty list cannot attest to the project. Reject the ambiguity
        // unless a sibling lookup actually reports no project.
        if self.list(project).await?.is_empty() {
            check_sibling(&self.0).await?;
        }
        Ok(())
    }

    async fn launch(&self, run: &Run, brief: &str) -> Result<(ThreadId, TurnId), Error> {
        let prompt = format!(
            "{}Use no tools and change no files. Ignore the tracking ID. In the language of the request, ask one short question about a missing decision, then stop. Return only JSON: {{\"question\":\"...\"}}. Do not invoke a native question tool. After my answer return only JSON: {{\"result\":\"...\"}}.\nRequest:\n{brief}",
            marker(run)
        );
        let reply: Receipt = self
            .call(
                &[
                    "thread",
                    "start",
                    &run.project.to_string(),
                    "-",
                    "--provider",
                    "codex",
                    "--model",
                    "gpt-6.2-sol",
                    "--option",
                    "reasoningEffort=medium",
                    "--title",
                    &title(run),
                    "--json",
                ],
                Some(&prompt),
            )
            .await?;
        if reply.project_id != Some(run.project) {
            return Err(Error::Uncertain);
        }
        Ok((reply.thread_id, reply.run_id))
    }

    async fn find(&self, run: &Run) -> Result<ThreadId, Error> {
        let entries = self.list(run.project).await?;
        let mut matches = entries.iter().filter(|entry| entry.title == title(run));
        let thread = matches.next().ok_or(Error::Missing)?;
        if matches.next().is_some() {
            return Err(Error::Uncertain);
        }
        Ok(thread.thread_id)
    }

    async fn inspect(&self, run: &Run, thread: ThreadId) -> Result<Observation, Error> {
        let report: Report = self
            .call(&["thread", "show", &thread.to_string(), "--json"], None)
            .await?;
        report.observe(run, thread)
    }

    async fn send(&self, run: &Run, thread: ThreadId, answer: &str) -> Result<TurnId, Error> {
        let prompt = format!(
            "{}Use no tools and change no files. Ignore the tracking ID. Use my answer and return only JSON: {{\"result\":\"...\"}}.\nAnswer:\n{answer}",
            marker(run)
        );
        let reply: Receipt = self
            .call(
                &["thread", "send", &thread.to_string(), "-", "--json"],
                Some(&prompt),
            )
            .await?;
        if reply.thread_id != thread || run.first.as_ref() == Some(&reply.run_id) {
            return Err(Error::Uncertain);
        }
        Ok(reply.run_id)
    }
}

#[cfg(test)]
mod tests;

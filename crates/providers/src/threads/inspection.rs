//! One independent reviewer in the original local planning project.
//! An uncertain launch can only be inspected, never resent.
use super::{Error, LaunchError, Listing, LocalCli, Profile, Report, ThreadId, cli, decode};
use axiom_engine::{
    inspection::{Job, ReviewResult, ReviewThreads},
    planning::Binding,
    scheduler::{self, Provider},
};

fn selected(job: &Job) -> Result<Profile, Error> {
    let Some(pin) = &job.agent else {
        return Ok(Profile::LocalCodex);
    };
    if let Some(decision) = &job.routing {
        let preview = decision
            .policy
            .preview(axiom_engine::profiles::Slot::Reviewer, pin, None);
        if !decision.admitted_by(&preview) {
            return Err(Error::Denied);
        }
        return decision.profile();
    }
    pin.require(axiom_engine::profiles::Slot::Reviewer)
        .map_err(|_| Error::Denied)?;
    pin.route().map_err(|_| Error::ModelUnavailable)
}

fn prompt(job: &Job) -> Result<String, Error> {
    selected(job)?;
    job.prompt().map_err(|_| Error::InvalidInput)
}

impl LocalCli {
    // The launcher at the discovered path can change during a long review.
    async fn review_version(&self) -> Result<(), Error> {
        let version = crate::version(&self.0)
            .await
            .map_err(|_| Error::Unavailable)?;
        if version.to_string() != "0.1.16" {
            return Err(Error::Stale);
        }
        Ok(())
    }

    async fn review_pool(&self) -> Result<Provider, Error> {
        self.worker().pool().await.map_err(|e| match e {
            scheduler::Error::Offline => Error::Unavailable,
            _ => Error::ProjectAmbiguous,
        })
    }

    async fn review_history(&self, job: &Job) -> Result<Vec<Listing>, Error> {
        super::exclude_path(&self.0, job.project).await?;
        self.list(job.project).await
    }
}

fn observe(
    report: Report,
    job: &Job,
    thread: ThreadId,
    expected: Option<&Binding>,
) -> Result<(Binding, ReviewResult), Error> {
    let turn = report.check(job.project, thread, &job.title(), selected(job)?)?;
    let binding = Binding {
        measurement: Some(report.measurement(&turn)),
        thread,
        turn,
    };
    let mut users = report.messages.iter().filter(|m| m.role == "user");
    let user = users.next().ok_or(Error::Uncertain)?;
    if expected.is_some_and(|b| !b.same_turn(&binding))
        || report.thread.run_count != 1
        || user.run_id.as_ref() != Some(&binding.turn)
        || user.text != prompt(job)?
        || users.next().is_some()
    {
        return Err(Error::Uncertain);
    }
    let status = match report.thread.status.as_str() {
        "preparing" | "running" | "queued" | "starting" => ReviewResult::Running,
        "waiting" => return Err(Error::NativeRequest),
        _ if report.thread.active_run_id.is_some() => return Err(Error::Uncertain),
        "failed" | "interrupted" | "cancelled" | "rolled_back" => ReviewResult::Failed,
        "completed" => {
            let last = report
                .messages
                .iter()
                .rfind(|m| m.role == "assistant" && m.run_id.as_ref() == Some(&binding.turn))
                .ok_or(Error::Uncertain)?;
            // Serde also accepts positional arrays for structs. The protocol
            // requires one JSON object and no surrounding commentary.
            match decode(&last.text) {
                Ok(result) if last.text.trim_start().starts_with('{') => {
                    ReviewResult::Completed(result)
                }
                _ => ReviewResult::Failed,
            }
        }
        _ => return Err(Error::Unexpected),
    };
    Ok((binding, status))
}

impl ReviewThreads for LocalCli {
    fn review_route(&self, job: &Job) -> Option<Profile> {
        selected(job).ok()
    }

    async fn preflight(&self, job: &Job) -> Result<Provider, Error> {
        prompt(job)?;
        self.review_version().await?;
        super::require_thread_flags(&self.0).await?;
        super::require_flags(&self.0, "thread", "configure", &["--json"]).await?;
        super::require_flags(&self.0, "thread", "list", &["--project", "--json"]).await?;
        let title = job.title();
        if self
            .review_history(job)
            .await?
            .iter()
            .any(|entry| entry.title == title)
        {
            return Err(Error::Uncertain);
        }
        self.review_pool().await
    }

    async fn launch(&self, job: &Job, provider: &Provider) -> Result<Binding, LaunchError> {
        let text = prompt(job).map_err(LaunchError::Unsent)?;
        self.review_version().await.map_err(LaunchError::Unsent)?;
        let title = job.title();
        let history = self
            .review_history(job)
            .await
            .map_err(LaunchError::Unsent)?;
        if history.iter().any(|entry| entry.title == title) {
            return Err(LaunchError::PossiblySent(Error::Uncertain));
        }
        let current = self.review_pool().await.map_err(LaunchError::Unsent)?;
        if current.instance != provider.instance || current.capacity != provider.capacity {
            return Err(LaunchError::Unsent(Error::ProjectAmbiguous));
        }
        let (model, effort) = super::route(selected(job).map_err(LaunchError::Unsent)?);
        let (thread, turn) = self
            .start_turn_tracked(
                job.project,
                &title,
                cli::Input::Inspection(&text),
                model,
                &format!("reasoningEffort={effort}"),
                job.agent
                    .as_ref()
                    .map_or(30, |p| p.profile.definition.timeout_secs),
            )
            .await?;
        if history.iter().any(|entry| entry.thread_id == thread) {
            return Err(LaunchError::PossiblySent(Error::Uncertain));
        }
        Ok(Binding {
            measurement: Some(super::Measurement::prompt(&text)),
            thread,
            turn,
        })
    }

    async fn inspect(
        &self,
        job: &Job,
        binding: Option<&Binding>,
    ) -> Result<(Binding, ReviewResult), Error> {
        self.review_version().await?;
        let thread = if let Some(binding) = binding {
            binding.thread
        } else {
            let title = job.title();
            let history = self.review_history(job).await?;
            let mut matching = history.iter().filter(|entry| entry.title == title);
            let entry = matching.next().ok_or(Error::Missing)?;
            if matching.next().is_some() {
                return Err(Error::Uncertain);
            }
            entry.thread_id
        };
        let id = thread.to_string();
        let reply = cli::inspect_plan(&self.0, &id).await;
        let report = Self::decode_reply(&["thread", "show", &id, "--json"], reply).await?;
        let mut result = observe(report, job, thread, binding)?;
        let (model, effort) = super::route(selected(job)?);
        self.check_selection(thread, model, effort).await?;
        result.0.measurement.get_or_insert_default().observed = Some(match selected(job)? {
            Profile::TerraHigh => axiom_engine::planning::Model::TerraHigh,
            Profile::LocalCodex => axiom_engine::planning::Model::SolMedium,
        });
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::ids::{OperationId, RequestId, RunId};
    use serde_json::{Value, json};

    fn fixture() -> (Job, Value, Binding) {
        let mut report: Value = decode(include_str!(
            "../../tests/fixtures/clarification-0.1.16.json"
        ))
        .unwrap();
        let thread = &report["thread"];
        let binding = Binding {
            measurement: None,
            thread: serde_json::from_value(thread["threadId"].clone()).unwrap(),
            turn: serde_json::from_value(thread["latestRunId"].clone()).unwrap(),
        };
        let run = RunId::new();
        let job: Job = serde_json::from_value(json!({
            "project":thread["projectId"], "id":OperationId::new(),
            "packet":{"prior":[], "candidate":{
                "run":run, "sequence":1, "operations":{}, "changes":{}, "checks":[],
                "vector":{"01111111-2222-4333-a444-555555555555":"a".repeat(40)},
                "input":{"project":thread["projectId"], "request":RequestId::new(), "run":run,
                    "brief":"Trim whitespace", "criteria":["Preserve inner spaces"],
                    "repositories":[], "single_task":true},
                "plan":{"tasks":[],"impacts":[],"disposition":"Approved",
                    "rationale":"Single writer","endorsements":{}}
            }}
        }))
        .unwrap();
        report["thread"]["title"] = json!(job.title());
        report["messages"][0]["text"] = json!(job.prompt().unwrap());
        report["messages"][1]["text"] = json!(
            json!({
                "vector":job.packet.candidate.vector,"findings":[],"resolutions":[],
                "criteria":[{"criterion":1,"met":true,"evidence":"cargo test"}]
            })
            .to_string()
        );
        (job, report, binding)
    }

    #[test]
    fn reviewer_uses_the_pinned_route_and_instructions_without_sending_the_catalog() {
        use axiom_engine::{
            planning::Model,
            profiles::{Catalog, Slot},
        };
        let (mut job, mut report, binding) = fixture();
        let mut pin = Catalog::default().pins().agents[&Slot::Reviewer].clone();
        pin.profile.definition.preferred = Some(Model::TerraHigh);
        pin.profile.definition.instructions = "Check regression assertions".into();
        pin.profile.definition.name = "PRIVATE-NAME".into();
        job.agent = Some(Box::new(pin));
        let text = prompt(&job).unwrap();
        assert!(text.contains("Check regression assertions"));
        assert!(!text.contains("PRIVATE-NAME"));
        assert_eq!(selected(&job), Ok(Profile::TerraHigh));
        report["messages"][0]["text"] = json!(text);
        let check = |value: &Value| {
            observe(
                serde_json::from_value(value.clone()).unwrap(),
                &job,
                binding.thread,
                Some(&binding),
            )
        };
        assert_eq!(check(&report), Err(Error::Stale));
        report["thread"]["model"] = json!("gpt-6.1-terra");
        assert!(matches!(
            check(&report),
            Ok((_, ReviewResult::Completed(_)))
        ));
        job.agent.as_mut().unwrap().profile.definition.tools.clear();
        assert_eq!(prompt(&job), Err(Error::Denied));
    }

    #[test]
    fn only_a_matching_single_inactive_turn_can_finish_review() {
        let (job, mut report, binding) = fixture();
        let check = |value: &Value| {
            observe(
                serde_json::from_value(value.clone()).unwrap(),
                &job,
                binding.thread,
                Some(&binding),
            )
        };
        assert!(matches!(
            check(&report),
            Ok((_, ReviewResult::Completed(_)))
        ));
        for (field, invalid) in [
            ("projectId", json!("01111111-2222-4333-a444-555555555556")),
            ("title", json!("other")),
            ("model", json!("gpt-6.3-astra")),
            ("providerInstanceId", json!("other")),
            ("runCount", json!(2)),
            ("activeRunId", json!(binding.turn)),
            ("pendingBackgroundTasks", json!([{}])),
            ("pendingRequestCount", json!(1)),
        ] {
            let mut changed = report.clone();
            changed["thread"][field] = invalid;
            assert!(check(&changed).is_err(), "{field}");
        }
        let mut changed = report.clone();
        changed["thread"]["latestRunId"] = json!("replacement");
        for msg in changed["messages"].as_array_mut().unwrap() {
            msg["runId"] = json!("replacement");
        }
        assert_eq!(check(&changed), Err(Error::Uncertain));
        let mut changed = report.clone();
        changed["messages"][0]["text"] = json!(format!("{}\nother packet", job.title()));
        assert_eq!(check(&changed), Err(Error::Uncertain));
        report["messages"][1]["text"] = json!(r#"[{}, [], [], []]"#);
        assert!(matches!(check(&report), Ok((_, ReviewResult::Failed))));
        report["messages"][1]["runId"] = json!("other");
        assert_eq!(check(&report), Err(Error::Uncertain));
        report["thread"]["status"] = json!("running");
        assert!(matches!(check(&report), Ok((_, ReviewResult::Running))));
    }

    #[tokio::test]
    async fn oversized_review_rejected_before_provider_access() {
        let (mut job, _, _) = fixture();
        job.packet.candidate.input.brief = "é".repeat(cli::MAX_REVIEW_INPUT);
        let cli = LocalCli("missing".into());
        assert!(matches!(
            cli.preflight(&job).await,
            Err(Error::InvalidInput)
        ));
        assert_eq!(
            cli.launch(&job, &Provider::default()).await,
            Err(LaunchError::Unsent(Error::InvalidInput))
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn qualified_review_launch_and_lost_receipt() {
        use std::{fs, os::unix::fs::PermissionsExt};

        let policy = "No managed policy on this machine. Every setting belongs to the user. The running server (pid 123, started now) runs without a policy, as installed.";
        // Set the disposable worker home on an isolated test process. Never
        // change the environment shared by the test runner's other threads.
        if std::env::var_os("AXIOM_TEST_REVIEW_CHILD").is_none() {
            let home = tempfile::tempdir().unwrap();
            fs::create_dir(home.path().join("userdata")).unwrap();
            fs::write(
                home.path().join("axiom-worker-policy"),
                format!("axiom-single-worker-v2\n2\n{policy}"),
            )
            .unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "threads::inspection::tests::qualified_review_launch_and_lost_receipt",
                ])
                .env("AXIOM_TEST_REVIEW_CHILD", "1")
                .env("T3CODE_HOME", home.path())
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let cli = LocalCli(dir.path().join("t3"));
        let (job, report, binding) = fixture();
        let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
        write("version", "t3 v0.1.16");
        write("policy", policy);
        write("history", "[]");
        write("report", &report.to_string());
        write(
            "t3",
            r#"#!/bin/sh
set -eu
if [ "$1" = --version ]; then cat version; exit; fi
if [ "${3:-}" = --help ]; then
    printf 't3 thread %s [flags]\nFLAGS\n  --title\n  --messages\n  --option\n  --provider\n  --model\n  --project\n' "$2"
    if [ "$2" != configure ] || [ -f configured ]; then echo '  --json'; fi
    exit 0
fi
case "$2" in
    show) if [ "$1" = policy ]; then cat policy; else cat report; fi ;;
    list) case "$4" in
        ./*) echo "No T3 Code project matches '$4'. Pass a project id or a path inside a project." >&2; exit 1 ;;
        *) cat history ;;
    esac ;;
    start) echo "$*" >> starts; cat > prompt ;;
    configure) [ "$4" = --json ] && [ "$#" = 4 ]; cat configured ;;
    *) exit 1 ;;
esac
"#,
        );
        fs::set_permissions(&cli.0, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(cli.preflight(&job).await, Err(Error::Unavailable)));
        let selection = |effort: &str| {
            let config = json!({
                "instanceId":"codex", "model":"gpt-6.2-sol",
                "options":[{"id":"reasoningEffort","value":effort}]
            });
            write("configured", &config.to_string())
        };
        selection("medium");
        let pool = cli.preflight(&job).await.unwrap();
        assert_eq!(
            json!(cli.review_route(&job)),
            "local/t3@0.1.16/codex/gpt-6.2-sol/medium"
        );
        for changed in [
            Provider {
                capacity: 1,
                ..pool.clone()
            },
            Provider {
                instance: None,
                ..pool.clone()
            },
        ] {
            assert_eq!(
                cli.launch(&job, &changed).await,
                Err(LaunchError::Unsent(Error::ProjectAmbiguous))
            );
        }
        assert!(matches!(
            cli.launch(&job, &pool).await,
            Err(LaunchError::PossiblySent(_))
        ));
        assert_eq!(
            fs::read_to_string(dir.path().join("prompt")).unwrap(),
            job.prompt().unwrap()
        );
        assert_eq!(cli.inspect(&job, None).await, Err(Error::Missing));
        let thread = &report["thread"];
        write("history", &json!([thread, thread]).to_string());
        assert_eq!(cli.inspect(&job, None).await, Err(Error::Uncertain));
        write("history", &json!([thread]).to_string());
        let (found, result) = cli.inspect(&job, None).await.unwrap();
        assert!(found.same_turn(&binding));
        let m = found.measurement.unwrap();
        assert_eq!(m.prompt_bytes, Some(job.prompt().unwrap().len() as u64));
        assert_eq!(m.observed, Some(axiom_engine::planning::Model::SolMedium));
        assert_eq!(
            m.response_bytes,
            Some(report["messages"][1]["text"].as_str().unwrap().len() as u64)
        );
        assert_eq!((m.tokens(), m.executed), (None, None));
        assert!(matches!(result, ReviewResult::Completed(_)));
        assert!(matches!(cli.preflight(&job).await, Err(Error::Uncertain)));
        assert_eq!(
            cli.launch(&job, &pool).await,
            Err(LaunchError::PossiblySent(Error::Uncertain))
        );
        write("version", "t3 v0.1.17");
        assert_eq!(cli.inspect(&job, Some(&binding)).await, Err(Error::Stale));
        write("version", "t3 v0.1.16");
        selection("high");
        assert_eq!(cli.inspect(&job, Some(&binding)).await, Err(Error::Stale));
        assert_eq!(
            fs::read_to_string(dir.path().join("starts")).unwrap(),
            format!(
                "thread start {} - --provider codex --model gpt-6.2-sol --option reasoningEffort=medium --title Axiom review {} --json\n",
                job.project, job.id
            )
        );
    }
}

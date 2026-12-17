//! T3 0.1.16 may resolve an external Git worktree to its sibling project.
//! Register the exact checkout, then use only that fresh project's UUID.
use super::{Error, LocalCli, Profile, ProjectId, Receipt, Reply, Report, ThreadId, cli};
use axiom_engine::feature::{AgentStatus, Binding, FeatureThreads, Run};
use serde::Deserialize;

fn project_receipt(text: &str, title: &str, path: &str) -> Result<ProjectId, Error> {
    let id = text
        .trim_end_matches(['\r', '\n'])
        .strip_prefix("Added project ")
        .and_then(|s| s.strip_suffix(&format!(" ({title}) at {path}.")))
        .ok_or(Error::ProjectAmbiguous)?;
    let project = ProjectId::parse(id)?;
    if project.to_string() != id {
        return Err(Error::ProjectAmbiguous);
    }
    Ok(project)
}

async fn require_absent(path: &std::path::Path) -> Result<(), Error> {
    match tokio::fs::symlink_metadata(path).await {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(Error::ProjectAmbiguous),
    }
}

// The host CLI has no force-root flag. Qualify only an explicit, uncustomized
// profile. Do not read the user's settings, project database or credentials.
async fn local_defaults(home: &std::path::Path, policy: &str) -> Result<(), Error> {
    let data = home.join("userdata");
    if !home.is_absolute()
        || !tokio::fs::metadata(&data).await.is_ok_and(|m| m.is_dir())
        || !policy
            .starts_with("No managed policy on this machine. Every setting belongs to the user.")
        || !policy
            .trim_end()
            .ends_with(") runs without a policy, as installed.")
    {
        return Err(Error::ProjectAmbiguous);
    }
    require_absent(&data.join("settings.json")).await
}

async fn checkout(run: &Run) -> Result<&str, Error> {
    require_absent(&run.path.join("t3.json")).await?;
    run.path
        .to_str()
        .filter(|s| !s.contains(['\n', '\r']))
        .ok_or(Error::InvalidInput)
}

fn title(run: &Run) -> String {
    format!("Axiom feature {}", run.id)
}

fn prompt(run: &Run, brief: &str) -> String {
    format!(
        "{}\nBefore editing, verify the current Git branch is {} and HEAD is {}. Stop on mismatch. Work only in this checkout. Do not commit, create another worktree, push, publish, delegate or change branches.\n{}",
        title(run),
        run.branch,
        run.base,
        brief
    )
}

#[derive(Deserialize)]
struct Workspace {
    branch: String,
    // Required, explicitly null. A path would mean T3 created another checkout.
    #[serde(rename = "worktreePath")]
    _root: (),
}

fn inspect(data: &serde_json::Value, run: &Run, thread: ThreadId) -> Result<Binding, Error> {
    let project = run.project.ok_or(Error::Stale)?;
    let workspace: Workspace =
        serde_json::from_value(data["thread"].clone()).map_err(|_| Error::Unexpected)?;
    let report: Report = serde_json::from_value(data.clone()).map_err(|_| Error::Unexpected)?;
    let turn = report.check(project, thread, &title(run))?;
    let t = &report.thread;
    let mut sent = report.messages.iter().filter(|m| m.role == "user");
    if workspace.branch != run.branch
        || t.run_count != 1
        || !sent.next().is_some_and(|m| {
            m.run_id.as_ref() == Some(&turn) && m.text.starts_with(&prompt(run, ""))
        })
        || sent.next().is_some()
    {
        return Err(Error::Uncertain);
    }
    let status = match t.status.as_str() {
        "preparing" | "running" | "queued" | "starting" => AgentStatus::Running,
        "waiting" => return Err(Error::NativeRequest),
        _ if t.active_run_id.is_some() => return Err(Error::Uncertain),
        "failed" => AgentStatus::Failed,
        "interrupted" | "cancelled" | "rolled_back" => AgentStatus::Interrupted,
        "completed"
            if report
                .messages
                .iter()
                .any(|m| m.role == "assistant" && m.run_id.as_ref() == Some(&turn)) =>
        {
            AgentStatus::Completed
        }
        _ => return Err(Error::Uncertain),
    };
    Ok(Binding {
        project,
        thread,
        turn,
        status,
    })
}

impl LocalCli {
    async fn check_defaults(&self) -> Result<(), Error> {
        let home = std::env::var_os("T3CODE_HOME").ok_or(Error::ProjectAmbiguous)?;
        let Ok(Reply::Success(policy)) = cli::execute(&self.0, &["policy", "show"], None).await
        else {
            return Err(Error::Unavailable);
        };
        local_defaults(std::path::Path::new(&home), &policy).await
    }
}

impl FeatureThreads for LocalCli {
    async fn preflight(&self, run: &Run) -> Result<(), Error> {
        checkout(run).await?;
        for (command, sub, required) in [
            ("project", "add", &["--title"][..]),
            ("thread", "show", &["--json", "--messages"][..]),
            (
                "thread",
                "start",
                &["--json", "--title", "--option", "--provider", "--model"][..],
            ),
        ] {
            let Ok(Reply::Success(help)) =
                cli::execute(&self.0, &[command, sub, "--help"], None).await
            else {
                return Err(Error::Unavailable);
            };
            if crate::flags(&help, &format!("{command} {sub}"), required)
                != crate::Support::Supported
            {
                return Err(Error::Unavailable);
            }
        }
        self.check_defaults().await?;
        Ok(())
    }

    async fn register(&self, run: &Run) -> Result<ProjectId, Error> {
        let path = checkout(run).await?;
        let name = format!("Axiom-{}", run.id);
        match cli::execute(&self.0, &["project", "add", path, "--title", &name], None).await {
            Ok(Reply::Success(text)) => project_receipt(&text, &name, path),
            _ => Err(Error::Uncertain),
        }
    }

    async fn before_launch(&self, run: &Run) -> Result<(), Error> {
        let project = run.project.ok_or(Error::Stale)?;
        checkout(run).await?;
        super::exclude_path(&self.0, project).await?;
        if !self.list(project).await?.is_empty() {
            return Err(Error::ProjectAmbiguous);
        }
        self.check_defaults().await
    }

    async fn launch(&self, run: &Run, brief: &str) -> Result<Binding, Error> {
        let project = run.project.ok_or(Error::Stale)?;
        let receipt: Receipt = self
            .call(
                &[
                    "thread",
                    "start",
                    &project.to_string(),
                    "-",
                    "--provider",
                    "codex",
                    "--model",
                    Profile::MODEL,
                    "--option",
                    "reasoningEffort=medium",
                    "--title",
                    &title(run),
                    "--json",
                ],
                Some(&prompt(run, brief)),
            )
            .await?;
        if receipt.project_id != Some(project) {
            return Err(Error::Uncertain);
        }
        Ok(Binding {
            project,
            thread: receipt.thread_id,
            turn: receipt.run_id,
            status: AgentStatus::Running,
        })
    }

    async fn find(&self, run: &Run) -> Result<Option<Binding>, Error> {
        let project = run.project.ok_or(Error::Stale)?;
        let thread = if let Some(binding) = &run.binding {
            binding.thread
        } else {
            super::exclude_path(&self.0, project).await?;
            let entries = self.list(project).await?;
            match entries.as_slice() {
                [] => return Ok(None),
                [entry] if entry.title == title(run) => entry.thread_id,
                _ => return Err(Error::Uncertain),
            }
        };
        let report = self
            .call(
                &[
                    "thread",
                    "show",
                    &thread.to_string(),
                    "--messages",
                    "100",
                    "--json",
                ],
                None,
            )
            .await?;
        inspect(&report, run, thread).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::feature::Phase;
    use serde_json::{Value, json};

    #[tokio::test]
    async fn reject_customized_profiles_before_dispatch() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("userdata");
        std::fs::create_dir(&data).unwrap();
        let policy = "No managed policy on this machine. Every setting belongs to the user.\n\nThe running server (pid 42, started now) runs without a policy, as installed.";
        assert_eq!(local_defaults(root.path(), policy).await, Ok(()));
        assert!(local_defaults(root.path(), "managed").await.is_err());
        std::fs::write(
            data.join("settings.json"),
            r#"{"defaultThreadEnvMode":"worktree"}"#,
        )
        .unwrap();
        assert!(local_defaults(root.path(), policy).await.is_err());
    }

    #[test]
    fn registration_requires_an_exact_receipt() {
        let id = "01111111-2222-4333-a444-555555555555";
        let path = "/work/Unità 1";
        let text = format!("Added project {id} (Axiom-1) at {path}.\n");
        assert_eq!(
            project_receipt(&text, "Axiom-1", path),
            ProjectId::parse(id)
        );
        for other in [
            text.replace(path, "/work"),
            text.replace("Axiom-1", "Axiom-2"),
            text.repeat(2),
            text.replace(id, ""),
        ] {
            assert!(project_receipt(&other, "Axiom-1", path).is_err());
        }
    }

    #[test]
    fn only_a_single_matching_turn_in_the_registered_checkout_can_finish() {
        let mut report: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/clarification-0.1.16.json"
        ))
        .unwrap();
        let thread = serde_json::from_value(report["thread"]["threadId"].clone()).unwrap();
        let run = Run {
            profile: Profile::LocalCodex,
            id: "e286e9b4-9a65-448c-ad64-49564c133c76".parse().unwrap(),
            revision: 5,
            repository: "repo".into(),
            path: "work".into(),
            base: "1".repeat(40),
            branch: "axiom/feature".into(),
            phase: Phase::Launching,
            cancelled: false,
            project: serde_json::from_value(report["thread"]["projectId"].clone()).unwrap(),
            binding: None,
            implementation: None,
            delivery: None,
        };
        report["thread"]["branch"] = json!(run.branch);
        report["thread"]["title"] = json!(title(&run));
        report["thread"]["worktreePath"] = Value::Null;
        report["messages"][0]["text"] = json!(prompt(&run, "brief"));
        assert_eq!(
            inspect(&report, &run, thread).unwrap().status,
            AgentStatus::Completed
        );
        for (key, bad) in [
            ("branch", json!("main")),
            ("worktreePath", json!("extra")),
            ("runCount", json!(2)),
            ("activeRunId", json!("busy")),
            ("pendingRequestCount", json!(1)),
        ] {
            let mut changed = report.clone();
            changed["thread"][key] = bad;
            assert!(inspect(&changed, &run, thread).is_err(), "{key}");
        }
        let mut missing = report.clone();
        missing["thread"]
            .as_object_mut()
            .unwrap()
            .remove("worktreePath");
        assert!(inspect(&missing, &run, thread).is_err());
        report["messages"][0]["text"] = json!("different operation");
        assert!(inspect(&report, &run, thread).is_err());
    }
}

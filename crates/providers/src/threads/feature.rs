//! T3 0.1.16 may resolve an external Git worktree to its sibling project.
//! Register the exact checkout, then use only that fresh project's UUID.
use super::{Error, LocalCli, Profile, ProjectId, Reply, Report, ThreadId, cli};
use axiom_engine::{
    defects::WorkerDisposition,
    feature::{AgentStatus, Binding, FeatureThreads, LaunchError, Run},
    ids::DefectId,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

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
// profile. Ordinary profiles never open a settings file. A dedicated worker
// server can create one migration-only file on restart (T3 0.1.16).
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
    let file = data.join("settings.json");
    if require_absent(&file).await.is_ok() {
        return Ok(());
    }
    if tokio::fs::symlink_metadata(&file)
        .await
        .is_ok_and(|m| m.is_file() && m.len() <= 65536)
        && let Ok(bytes) = tokio::fs::read(&file).await
    {
        #[cfg(target_os = "linux")]
        if bytes == include_bytes!("../../tests/fixtures/t3-worker-0.1.16.json")
            && worker_receipt(home, policy).await.is_ok()
        {
            return Ok(());
        }
        #[cfg(not(target_os = "linux"))]
        if cli::native::native_settings(&bytes)
            && cli::config::WorkerPaths::saved().is_ok_and(|p| p.is_some())
        {
            return Ok(());
        }
    }
    Err(Error::ProjectAmbiguous)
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
    run.prompt(brief)
}

#[derive(Deserialize)]
struct Workspace {
    branch: String,
    // Required, explicitly null. A path would mean T3 created another checkout.
    #[serde(rename = "worktreePath")]
    _root: (),
}

fn dispositions(selected: &[DefectId], text: &str) -> BTreeMap<DefectId, WorkerDisposition> {
    use WorkerDisposition::*;
    let mut claims: BTreeMap<_, _> = selected
        .iter()
        .map(|&id| (id, WorkerDisposition::default()))
        .collect();
    let mut seen = BTreeSet::new();
    for line in text.lines() {
        let mut words = line.split_ascii_whitespace();
        if words.next() != Some("AXIOM_DISPOSITION") {
            continue;
        }
        let Some(id) = words.next().and_then(|id| DefectId::parse(id).ok()) else {
            continue;
        };
        let Some(claim) = claims.get_mut(&id) else {
            continue;
        };
        *claim = match (seen.insert(id), words.next(), words.next()) {
            (true, Some("addressed"), None) => Addressed,
            (true, Some("unresolved"), None) => Unresolved,
            _ => Unverified,
        };
    }
    claims
}

fn inspect(data: &serde_json::Value, run: &Run, thread: ThreadId) -> Result<Binding, Error> {
    let project = run.project.ok_or(Error::Stale)?;
    let workspace: Workspace =
        serde_json::from_value(data["thread"].clone()).map_err(|_| Error::Unexpected)?;
    let report: Report = serde_json::from_value(data.clone()).map_err(|_| Error::Unexpected)?;
    let turn = report.check(project, thread, &title(run), run.profile)?;
    let t = &report.thread;
    let mut sent = report.messages.iter().filter(|m| m.role == "user");
    if workspace.branch != run.branch
        || t.run_count != 1
        || !sent.next().is_some_and(|m| {
            m.run_id.as_ref() == Some(&turn)
                && match &run.implementation {
                    Some(work) => m.text == prompt(run, &work.request.prompt()),
                    None => {
                        m.text.starts_with(&prompt(run, ""))
                            && run.prompt_bytes.is_none_or(|n| n == m.text.len() as u64)
                    }
                }
        })
        || sent.next().is_some()
    {
        return Err(Error::Uncertain);
    }
    let final_answer = report
        .messages
        .iter()
        .rev()
        .find(|m| m.role == "assistant" && m.run_id.as_ref() == Some(&turn));
    let status = match t.status.as_str() {
        "preparing" | "running" | "queued" | "starting" => AgentStatus::Running,
        "waiting" => return Err(Error::NativeRequest),
        _ if t.active_run_id.is_some() => return Err(Error::Uncertain),
        "failed" => AgentStatus::Failed,
        "interrupted" | "cancelled" | "rolled_back" => AgentStatus::Interrupted,
        "completed" if final_answer.is_some() => AgentStatus::Completed,
        _ => return Err(Error::Uncertain),
    };
    let dispositions = match (status, &run.implementation, final_answer) {
        (AgentStatus::Completed, Some(work), Some(answer))
            if !work.request.repair_defects.is_empty() =>
        {
            dispositions(&work.request.repair_defects, &answer.text)
        }
        (AgentStatus::Failed | AgentStatus::Interrupted, Some(work), _) => {
            dispositions(&work.request.repair_defects, "")
        }
        _ => BTreeMap::new(),
    };
    Ok(Binding {
        measurement: Some(report.measurement(&turn)),
        project,
        thread,
        turn,
        status,
        dispositions,
    })
}

impl LocalCli {
    async fn launch_feature(
        &self,
        run: &Run,
        brief: &str,
        timeout_secs: u32,
    ) -> Result<Binding, LaunchError> {
        let project = run.project.ok_or(LaunchError::Unsent(Error::Stale))?;
        let (model, effort) = super::route(run.profile);
        let text = prompt(run, brief);
        let (thread, turn) = self
            .start_turn_tracked(
                project,
                &title(run),
                cli::Input::Standard(&text),
                model,
                &format!("reasoningEffort={effort}"),
                timeout_secs,
            )
            .await?;
        Ok(Binding {
            measurement: Some(super::Measurement::prompt(&text)),
            project,
            thread,
            turn,
            status: AgentStatus::Running,
            dispositions: Default::default(),
        })
    }

    async fn check_defaults(&self) -> Result<(), Error> {
        let home = cli::config::home().ok_or(Error::ProjectAmbiguous)?;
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
        super::require_flags(&self.0, "project", "add", &["--title"]).await?;
        super::require_thread_flags(&self.0).await?;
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

    async fn launch(&self, run: &Run, brief: &str) -> Result<Binding, LaunchError> {
        self.launch_feature(run, brief, 30).await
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
        let mut binding = inspect(&report, run, thread)?;
        if run.profile != Profile::LocalCodex {
            let (model, effort) = super::route(run.profile);
            self.check_selection(thread, model, effort).await?;
            binding.measurement.get_or_insert_default().observed =
                Some(axiom_engine::planning::Model::TerraHigh);
        }
        Ok(Some(binding))
    }
}

use axiom_engine::{
    execution::WorkerThreads,
    scheduler::{Launch, PoolIdentity},
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct WorkerPool {
    instance: PoolIdentity,
    capacity: u16,
}

/// Only the dedicated, process-bound worker profile may start scheduled turns.
/// Ordinary T3 profiles retain the M2 controls and can still be inspected.
#[derive(Clone)]
pub struct WorkerCli {
    cli: LocalCli,
    admitted: Option<WorkerPool>,
    route: Profile,
    verify_effort: bool,
    timeout_secs: u32,
}

impl LocalCli {
    pub fn worker(&self) -> WorkerCli {
        WorkerCli {
            cli: self.clone(),
            admitted: None,
            route: Profile::LocalCodex,
            verify_effort: false,
            timeout_secs: 30,
        }
    }
}

impl WorkerThreads for WorkerCli {
    fn for_grant(mut self, launch: &Launch) -> Result<Self, Error> {
        self.route = Profile::LocalCodex;
        self.verify_effort = false;
        self.timeout_secs = 30;
        if axiom_engine::execution::writer(&launch.task).is_none() {
            // A local verifier runs the approved checks without a model.
            self.admitted = None;
            return Ok(self);
        }
        if let Some(pin) = launch
            .generation
            .agent(axiom_engine::profiles::Slot::Worker)?
        {
            self.route = launch.worker_profile()?.ok_or(Error::Denied)?;
            self.verify_effort = !pin.profile.builtin || launch.routing.is_some();
            self.timeout_secs = pin.profile.definition.timeout_secs;
        }
        self.admitted = launch
            .instance()
            .filter(|_| launch.may_start())
            .map(|instance| WorkerPool {
                capacity: launch.lease.provider_capacity,
                instance: instance.clone(),
            });
        Ok(self)
    }
}

fn receipt_fields(receipt: &str) -> Option<(u16, &str)> {
    let (slots, body) = receipt
        .strip_prefix("axiom-single-worker-v2\n")?
        .split_once('\n')?;
    if !body.contains("The running server (pid ") || !body.contains(", started ") {
        return None;
    }
    let slots = slots.parse::<u16>().ok().filter(|n| *n > 0)?;
    Some((slots, body.trim_end()))
}

#[cfg(any(target_os = "linux", test))]
fn worker_slots(receipt: &str, policy: &str) -> Option<u16> {
    let (slots, saved) = receipt_fields(receipt)?;
    (saved == policy.trim_end()).then_some(slots)
}

async fn read_receipt(home: &std::path::Path) -> Result<Option<String>, Error> {
    let path = home.join("axiom-worker-policy");
    match tokio::fs::symlink_metadata(&path).await {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Ok(meta) if meta.is_file() && meta.len() <= 1024 => tokio::fs::read_to_string(path)
            .await
            .map(Some)
            .map_err(|_| Error::ProjectAmbiguous),
        _ => Err(Error::ProjectAmbiguous),
    }
}

#[cfg(target_os = "linux")]
async fn worker_receipt(home: &std::path::Path, policy: &str) -> Result<u16, Error> {
    let saved = read_receipt(home).await?.ok_or(Error::ProjectAmbiguous)?;
    worker_slots(&saved, policy).ok_or(Error::ProjectAmbiguous)
}

impl WorkerCli {
    /// A receipt restricts standalone starts even while no worker is active.
    /// Only a live, qualified server can give the worker queue priority.
    /// A missing receipt is an ordinary profile. A malformed one fails closed.
    pub async fn start_profile() -> axiom_engine::scheduler::Provider {
        use axiom_engine::scheduler::Provider;
        let ordinary = Provider {
            capacity: u16::MAX,
            ..Provider::default()
        };
        let Some(home) = cli::config::home() else {
            return ordinary;
        };
        #[cfg(not(target_os = "linux"))]
        if cli::config::WorkerPaths::saved().is_ok_and(|saved| saved.is_some()) {
            if let Ok((_, Some(cli))) = super::T3.local().await
                && let Ok(pool) = cli.worker().pool().await
            {
                return pool;
            }
            return Provider::default();
        }
        let saved = match read_receipt(std::path::Path::new(&home)).await {
            Ok(None) => return ordinary,
            Ok(Some(saved)) => saved,
            Err(_) => return Provider::default(),
        };
        let Some((capacity, _)) = receipt_fields(&saved) else {
            return Provider::default();
        };
        if let Ok((_, Some(cli))) = super::T3.local().await
            && let Ok(mut pool) = cli.worker().pool().await
        {
            pool.capacity = pool.capacity.min(capacity);
            return pool;
        }
        Provider {
            capacity,
            ..Provider::default()
        }
    }

    async fn qualified(&self) -> Result<WorkerPool, Error> {
        let home = cli::config::home().ok_or(Error::ProjectAmbiguous)?;
        let home = std::path::Path::new(&home);
        let Ok(Reply::Success(policy)) = cli::execute(&self.cli.0, &["policy", "show"], None).await
        else {
            return Err(Error::Unavailable);
        };
        if !policy.contains("The running server (pid ") {
            return Err(Error::Unavailable);
        }
        local_defaults(home, &policy).await?;
        #[cfg(target_os = "linux")]
        let capacity = worker_receipt(home, &policy).await?;
        #[cfg(not(target_os = "linux"))]
        let capacity = cli::native::attest(&self.cli.0, &policy)
            .await
            .map_err(|_| Error::ProjectAmbiguous)?;
        // The verified policy includes the running server PID and start time.
        // Keep this opaque marker in the one-shot grant, never in SQLite.
        Ok(WorkerPool {
            instance: PoolIdentity(policy.trim_end().to_owned()),
            capacity,
        })
    }

    fn check_grant(&self, current: &WorkerPool) -> Result<(), Error> {
        let expected = self.admitted.as_ref().ok_or(Error::ProjectAmbiguous)?;
        if current.capacity != expected.capacity || current.instance != expected.instance {
            return Err(Error::ProjectAmbiguous);
        }
        Ok(())
    }

    async fn require_grant(&self) -> Result<(), Error> {
        self.check_grant(&self.qualified().await?)
    }

    /// Preserve the provider diagnostic for an interactive admission check.
    pub async fn check_pool(&self) -> Result<(), Error> {
        self.qualified().await.map(drop)
    }

    /// The caller has separately authorized the approved plan, its commands
    /// and subscription route. No additional paid route can be selected here.
    pub async fn pool(
        &self,
    ) -> Result<axiom_engine::scheduler::Provider, axiom_engine::scheduler::Error> {
        use axiom_engine::scheduler::{Error as Admission, Provider};
        self.qualified()
            .await
            .map(|pool| Provider {
                instance: Some(pool.instance),
                ..Provider::local(pool.capacity)
            })
            .map_err(|e| match e {
                Error::Unavailable => Admission::Offline,
                _ => Admission::Profile,
            })
    }
}

impl FeatureThreads for WorkerCli {
    fn route(&self) -> Profile {
        self.route
    }

    async fn preflight(&self, run: &Run) -> Result<(), Error> {
        self.require_grant().await?;
        if self.verify_effort || self.route != Profile::LocalCodex {
            super::require_flags(&self.cli.0, "thread", "configure", &["--json"]).await?;
        }
        self.cli.preflight(run).await
    }
    async fn register(&self, run: &Run) -> Result<ProjectId, Error> {
        self.cli.register(run).await
    }
    async fn before_launch(&self, run: &Run) -> Result<(), Error> {
        self.cli.before_launch(run).await?;
        self.require_grant().await
    }
    async fn launch(&self, run: &Run, brief: &str) -> Result<Binding, LaunchError> {
        self.require_grant().await.map_err(LaunchError::Unsent)?;
        if run.profile != self.route {
            return Err(LaunchError::Unsent(Error::Stale));
        }
        self.cli.launch_feature(run, brief, self.timeout_secs).await
    }
    async fn find(&self, run: &Run) -> Result<Option<Binding>, Error> {
        if run.profile != self.route {
            return Err(Error::Stale);
        }
        let mut observed = self.cli.find(run).await?;
        if self.verify_effort
            && run.profile == Profile::LocalCodex
            && let Some(binding) = &mut observed
        {
            self.cli
                .check_selection(binding.thread, Profile::MODEL, "medium")
                .await?;
            binding.measurement.get_or_insert_default().observed =
                Some(axiom_engine::planning::Model::SolMedium);
        }
        Ok(observed)
    }
}

pub enum PlanningRegistration {
    Project(ProjectId),
    Product(axiom_engine::ids::RunId),
}

impl LocalCli {
    pub async fn check_brief_registration(&self) -> Result<(), Error> {
        self.worker().pool().await.map_err(|_| Error::Unavailable)?;
        super::require_flags(&self.0, "project", "add", &["--title"]).await
    }

    /// Register a fresh, private planning directory. This is deliberately
    /// separate from any eventual user-selected repository destination.
    pub async fn register_brief(
        &self,
        path: &std::path::Path,
        identity: PlanningRegistration,
    ) -> Result<ProjectId, Error> {
        self.check_brief_registration().await?;
        if !path.is_absolute()
            || !tokio::fs::symlink_metadata(path)
                .await
                .is_ok_and(|m| m.is_dir())
        {
            return Err(Error::ProjectAmbiguous);
        }
        let path = path.to_str().ok_or(Error::InvalidInput)?;
        let name = match identity {
            PlanningRegistration::Project(id) => format!("Axiom-{id}"),
            PlanningRegistration::Product(run) => format!("Axiom-{run}"),
        };
        match cli::execute(&self.0, &["project", "add", path, "--title", &name], None).await {
            Ok(Reply::Success(text)) => project_receipt(&text, &name, path),
            _ => Err(Error::Uncertain),
        }
    }
}

#[cfg(all(test, unix))]
mod criteria_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_worker_pool_cannot_spend_an_earlier_reservation() {
        let first = WorkerPool {
            instance: PoolIdentity("pid 4, started now".into()),
            capacity: 2,
        };
        let mut cli = LocalCli("unused".into()).worker();
        assert_eq!(cli.check_grant(&first), Err(Error::ProjectAmbiguous));
        cli.admitted = Some(first.clone());
        assert_eq!(cli.check_grant(&first), Ok(()));
        let restarted = WorkerPool {
            instance: PoolIdentity("pid 4, started later".into()),
            capacity: 1,
        };
        assert_eq!(cli.check_grant(&restarted), Err(Error::ProjectAmbiguous));
        assert_eq!(
            cli.check_grant(&WorkerPool {
                capacity: 2,
                ..restarted
            }),
            Err(Error::ProjectAmbiguous)
        );
        assert_eq!(
            cli.check_grant(&WorkerPool {
                capacity: 1,
                ..first
            }),
            Err(Error::ProjectAmbiguous)
        );
    }

    #[test]
    fn worker_receipt_expires_when_t3_restarts() {
        let session =
            "The running server (pid 4, started now) runs without a policy, as installed.";
        let receipt = format!("axiom-single-worker-v2\n2\n{session}\n");
        assert_eq!(worker_slots(&receipt, session), Some(2));
        for other in [
            session.replace("now", "later"),
            session.replace("pid 4", "pid 5"),
        ] {
            assert_eq!(worker_slots(&receipt, &other), None);
        }
        for bad in ["0", "65536", "", "-1"] {
            assert_eq!(
                worker_slots(&receipt.replace("\n2\n", &format!("\n{bad}\n")), session),
                None
            );
        }
        assert_eq!(worker_slots(session, session), None);
    }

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
        std::fs::write(
            root.path().join("axiom-worker-policy"),
            format!("axiom-single-worker-v2\n2\n{policy}\n"),
        )
        .unwrap();
        assert!(local_defaults(root.path(), policy).await.is_err());
        #[cfg(target_os = "linux")]
        {
            let defaults = serde_json::json!({"projectSettingsFolded":true, "providerDisplayNamesMigrated":true, "idleCompaction":"onReturn"});
            let text = include_str!("../../tests/fixtures/t3-worker-0.1.16.json");
            assert_eq!(serde_json::from_str::<Value>(text).unwrap(), defaults);
            std::fs::write(data.join("settings.json"), text).unwrap();
            assert_eq!(local_defaults(root.path(), policy).await, Ok(()));
            assert!(
                local_defaults(root.path(), &policy.replace("now", "later"))
                    .await
                    .is_err()
            );
        }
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

    pub(super) fn launch_fixture() -> (Run, Value) {
        let report: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/clarification-0.1.16.json"
        ))
        .unwrap();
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
            prompt_bytes: None,
            implementation: None,
            delivery: None,
        };
        (run, report)
    }

    #[tokio::test]
    async fn final_worker_qualification_failure_is_unsent_even_after_launch_intent() {
        let (run, _) = launch_fixture();
        let dir = tempfile::tempdir().unwrap();
        let cli = LocalCli(dir.path().join("missing-t3"));
        assert!(matches!(
            cli.worker().launch(&run, "brief").await,
            Err(LaunchError::Unsent(
                Error::Unavailable | Error::ProjectAmbiguous
            ))
        ));
        assert_eq!(
            cli.launch(&run, "brief").await,
            Err(LaunchError::Unsent(Error::Unavailable))
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn terra_worker_selection_and_receipt_timeout_are_checked_without_retry() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let (mut run, mut report) = launch_fixture();
        run.profile = Profile::TerraHigh;
        let dir = tempfile::tempdir().unwrap();
        let cli = LocalCli(dir.path().join("t3"));
        fs::write(
            &cli.0,
            r#"#!/bin/sh
set -eu
case "$2" in
  start) echo "$*" >> calls; cat > prompt; exec sleep 15 ;;
  show) cat report ;;
  configure) cat selection ;;
  *) exit 1 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&cli.0, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            cli.launch_feature(&run, "brief", 1).await,
            Err(LaunchError::PossiblySent(Error::Timeout))
        );
        let args = fs::read_to_string(dir.path().join("calls")).unwrap();
        assert!(args.contains("--model gpt-6.1-terra --option reasoningEffort=high"));
        report["thread"]["branch"] = json!(run.branch);
        report["thread"]["title"] = json!(title(&run));
        report["thread"]["worktreePath"] = Value::Null;
        report["thread"]["model"] = json!("gpt-6.1-terra");
        report["messages"][0]["text"] = json!(prompt(&run, "brief"));
        let thread = serde_json::from_value(report["thread"]["threadId"].clone()).unwrap();
        run.binding = Some(inspect(&report, &run, thread).unwrap());
        fs::write(dir.path().join("report"), report.to_string()).unwrap();
        for effort in ["medium", "high"] {
            fs::write(dir.path().join("selection"),json!({"instanceId":"codex","model":"gpt-6.1-terra","options":[{"id":"reasoningEffort","value":effort}]}).to_string()).unwrap();
            let found = cli.find(&run).await;
            if effort == "medium" {
                assert_eq!(found, Err(Error::Stale))
            } else {
                let mut expected = run.binding.clone().unwrap();
                expected.measurement.as_mut().unwrap().observed =
                    Some(axiom_engine::planning::Model::TerraHigh);
                assert_eq!(found, Ok(Some(expected)))
            }
        }
        // A routed built-in Sol worker also needs a verified effort before
        // the terminal observation can contribute to future rankings.
        let mut worker = cli.worker();
        worker.verify_effort = true;
        run.profile = Profile::LocalCodex;
        report["thread"]["model"] = json!(Profile::MODEL);
        report["messages"][0]["text"] = json!(prompt(&run, "brief"));
        fs::write(dir.path().join("report"), report.to_string()).unwrap();
        for effort in ["high", "medium"] {
            fs::write(dir.path().join("selection"),json!({"instanceId":"codex","model":Profile::MODEL,"options":[{"id":"reasoningEffort","value":effort}]}).to_string()).unwrap();
            let found = worker.find(&run).await;
            if effort == "high" {
                assert_eq!(found, Err(Error::Stale));
            } else {
                let mut expected = run.binding.clone().unwrap();
                expected.measurement.as_mut().unwrap().observed =
                    Some(axiom_engine::planning::Model::SolMedium);
                assert_eq!(found, Ok(Some(expected)));
            }
        }
        assert_eq!(
            fs::read_to_string(dir.path().join("calls"))
                .unwrap()
                .lines()
                .count(),
            1
        );
    }

    #[test]
    fn only_a_single_matching_turn_in_the_registered_checkout_can_finish() {
        let (run, mut report) = launch_fixture();
        let thread = serde_json::from_value(report["thread"]["threadId"].clone()).unwrap();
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

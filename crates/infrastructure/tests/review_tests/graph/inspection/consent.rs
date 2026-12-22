use super::*;
use axiom_engine::settings::Limit;

#[tokio::test]
async fn restoring_limits_during_a_pending_review_does_not_restore_consent() {
    use super::super::super::scheduler::set;
    let dir = tempfile::tempdir().unwrap();
    let (db, run, _) = ready(dir.path()).await;
    let editor = SqliteJournal::open(dir.path()).await.unwrap();
    let reviewer = Reviewer::reporting(VERSION);
    let shown = db.review_limits(run).await.unwrap();
    let pending = db.start_review(run, &reviewer).await.unwrap().unwrap();
    assert_eq!(pending.stage, Stage::Running);
    let project = pending.candidate().input.project;
    assert_eq!(shown.attempts, 2);
    set(&editor, project, Layer::NextRun, &[(Limit::Attempts, 0)]).await;
    assert_eq!(db.review_limits(run).await.unwrap(), shown);
    set(&editor, project, Layer::Ceilings, &[(Limit::Attempts, 0)]).await;
    assert_eq!(db.review_limits(run).await.unwrap().attempts, 0);
    set(&editor, project, Layer::Ceilings, &[(Limit::Attempts, 2)]).await;
    let restored = db.review_limits(run).await.unwrap();
    assert_eq!(
        (restored.attempts, restored.cycles),
        (shown.attempts, shown.cycles)
    );
    assert_ne!(restored, shown);
    let reviewed = db.inspect_review(run, &reviewer).await.unwrap();
    assert!(reviewed.repairable());
    assert_eq!(
        reviewed.requested_route,
        Some(axiom_engine::clarification::Profile::LocalCodex)
    );
    assert_eq!(reviewed.observed_route, reviewed.requested_route);
    assert_eq!(
        db.repair_review_at(RequestId::new(), run, reviewed.revision, shown)
            .await,
        Err(feature::Error::Stale)
    );
    assert_eq!(db.repair_budget(run).await.unwrap().cycles, 0);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(db.review(run).await.unwrap(), Some(reviewed.clone()));
    assert_eq!(db.review_limits(run).await.unwrap(), restored);
    let batch = db
        .repair_review_at(RequestId::new(), run, reviewed.revision, restored)
        .await
        .unwrap();
    assert_eq!(batch.stage, Stage::Repairing);
    assert_eq!(reviewer.starts.get(), 1);
}

// Use the production LocalCli adapter with a disposable CLI transcript.
// Only the child sees the fixture's launcher and worker policy.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn local_route_is_observed_only_after_selection_check_and_survives_reopen() {
    use axiom_engine::clarification::Profile;
    use serde_json::json;
    use std::{env, os::unix::fs::PermissionsExt, process::Command};
    let Some(home) = env::var_os("AXIOM_TEST_ROUTE_HOME").map(PathBuf::from) else {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let policy = "No managed policy on this machine. Every setting belongs to the user. The running server (pid 123, started now) runs without a policy, as installed.";
        fs::create_dir(home.join("userdata")).unwrap();
        fs::write(home.join("policy"), policy).unwrap();
        fs::write(
            home.join("axiom-worker-policy"),
            format!("axiom-single-worker-v2\n2\n{policy}"),
        )
        .unwrap();
        let path = home.join("t3");
        fs::write(&path, r#"#!/bin/sh
set -eu
case "$*" in
    --version) echo 't3 v0.1.16' ;;
    --help) printf 'SUBCOMMANDS\n  thread\n' ;;
    'thread --help') printf 'SUBCOMMANDS\n  list\n  show\n  start\n  send\n  configure\n' ;;
    'thread '*' --help') printf 't3 thread %s [flags]\nFLAGS\n  --json\n  --title\n  --messages\n  --option\n  --provider\n  --model\n  --project\n' "$2" ;;
    'policy show') cat policy ;;
    'thread list --project ./'*) echo "No T3 Code project matches '$4'. Pass a project id or a path inside a project." >&2; exit 1 ;;
    'thread list '*) echo '[]' ;;
    'thread start '*) cat >prompt; printf '{"projectId":"%s","threadId":"12345678-2222-4333-a444-555555555555","runId":"test"}' "$3" ;;
    'thread show '*) cat report ;;
    'thread configure '*) cat selection ;;
    *) exit 1 ;;
esac
"#).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let status = Command::new(env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env("AXIOM_TEST_ROUTE_HOME", home)
            .env("T3CODE_HOME", home)
            .env("AXIOM_T3_PATH", &path)
            .status()
            .unwrap();
        assert!(status.success());
        return;
    };
    assert_eq!(env::var_os("AXIOM_T3_PATH").unwrap(), home.join("t3"));
    let cli = axiom_providers::T3.local().await.unwrap().1.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let body = format!("{VERSION}\n{}", "\\".repeat(60 * 1024));
    let (db, run, _) = ready_with(dir.path(), &body, Overrides::default(), None).await;
    let pending = db.start_review(run, &cli).await.unwrap().unwrap();
    let ctx = pending.job.context.as_ref().unwrap();
    assert!(ctx.echo_bytes > 240 * 1024);
    assert_eq!(
        fs::read_to_string(home.join("prompt")).unwrap(),
        pending.job.prompt().unwrap()
    );
    assert_eq!(pending.requested_route, Some(Profile::LocalCodex));
    assert_eq!(pending.observed_route, None);
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(db.review(run).await.unwrap(), Some(pending.clone()));
    let mut report = json!({
        "thread": {
            "threadId": pending.binding.as_ref().unwrap().thread, "projectId": pending.job.project,
            "title": pending.job.title(), "model":"gpt-6.2-sol","providerInstanceId":"codex",
            "status":"running", "runCount":1, "pendingRequestCount":0, "archived":false,
            "latestRunId":"test","activeRunId":"test"
        },
        "messages":[{"role":"user","runId":"test","text":fs::read_to_string(home.join("prompt")).unwrap()}]
    });
    fs::write(home.join("report"), report.to_string()).unwrap();
    let select = |effort| {
        fs::write(
            home.join("selection"),
            json!({
                "instanceId":"codex", "model":"gpt-6.2-sol",
                "options":[{"id":"reasoningEffort","value":effort}]
            })
            .to_string(),
        )
        .unwrap()
    };
    select("high");
    assert!(db.inspect_review(run, &cli).await.is_err());
    assert_eq!(db.review(run).await.unwrap(), Some(pending));
    select("medium");
    let observed = db.inspect_review(run, &cli).await.unwrap();
    assert_eq!(observed.stage, Stage::Running);
    assert_eq!(observed.observed_route, Some(Profile::LocalCodex));
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(db.review(run).await.unwrap(), Some(observed.clone()));
    assert_eq!(db.inspect_review(run, &cli).await.unwrap(), observed);
    report["thread"]["status"] = json!("completed");
    report["thread"]["activeRunId"] = json!(null);
    report["messages"].as_array_mut().unwrap().push(json!({
        "role":"assistant", "runId":"test",
        "text":json!({
            "vector":observed.candidate().vector,"coverage":coverage(&observed.job),
            "criteria":[{"criterion":1,"met":true,"evidence":CONTRACT_CHECK}],
            "findings":[],"resolutions":[]
        }).to_string()
    }));
    let mut truncated = report.clone();
    truncated["messages"][0]["text"] = json!(&observed.job.prompt().unwrap()[..100]);
    fs::write(home.join("report"), truncated.to_string()).unwrap();
    assert!(db.inspect_review(run, &cli).await.is_err());
    assert_eq!(db.review(run).await.unwrap(), Some(observed));
    assert!(report.to_string().len() < 512 * 1024);
    fs::write(home.join("report"), report.to_string()).unwrap();
    assert!(db.inspect_review(run, &cli).await.unwrap().clear());
}

#[tokio::test]
async fn only_proven_unsent_review_can_be_explicitly_requested_again_on_the_same_revision() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, _) = ready(dir.path()).await;
    let mut reviewer = Reviewer::reporting("clean");
    reviewer.unsent = true;
    assert!(db.start_review(run, &reviewer).await.is_err());
    assert_eq!(reviewer.starts.get(), 0);
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let first = db.review(run).await.unwrap().unwrap();
    assert_eq!(first.stage, Stage::Unsent);
    assert!(!first.pending() && !first.clear() && first.can_start(first.candidate().sequence));
    assert!(db.catalog().await.unwrap().active.is_empty());
    let owner = first.candidate().input.project;
    let before = db.analytics(owner).await.unwrap().totals();
    assert_eq!((before.retries, before.interventions), (0, 0));
    reviewer.unsent = false;
    let retry_id = RequestId::new();
    let retry = db
        .clone()
        .with_input(retry_id, axiom_engine::analytics::Input::Review, false);
    let second = retry.start_review(run, &reviewer).await.unwrap().unwrap();
    let history = db.history(owner).await.unwrap();
    assert_eq!(
        history.entries[0].status,
        axiom_engine::history::Status::Active
    );
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let mut audit = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(dir.path().join("clarifications.sqlite3"))
            .read_only(true),
    )
    .await
    .unwrap();
    let receipt: (String, bool) =
        sqlx::query_as("SELECT action, review_retry FROM run_inputs WHERE command_id=?")
            .bind(retry_id.to_string())
            .fetch_one(&mut audit)
            .await
            .unwrap();
    assert_eq!(receipt, ("Review".into(), true));
    audit.close().await.unwrap();
    assert_eq!(second.job.packet, first.job.packet);
    assert_ne!(second.job.id, first.job.id);
    assert!(!second.can_start(second.candidate().sequence));
    assert!(db.inspect_review(run, &reviewer).await.unwrap().clear());
    assert!(db.start_review(run, &reviewer).await.is_err());
    let report = db.analytics(owner).await.unwrap();
    let after = report.totals();
    assert_eq!((after.retries, after.interventions), (1, 1));
    let retries = report.runs[0]
        .starts
        .iter()
        .filter(|s| s.role == axiom_engine::analytics::Role::Review)
        .map(|s| s.retry)
        .collect::<Vec<_>>();
    assert_eq!(retries, [Some(false), Some(true)]);
    assert_eq!(reviewer.starts.get(), 1);
    assert_eq!(db.repair_budget(run).await.unwrap().cycles, 0);
}

#[tokio::test]
async fn reviewer_budget_counts_a_lost_receipt_across_repair_and_catalog_reset() {
    use axiom_engine::profiles::{Change as AgentChange, Role as AgentRole};
    let dir = tempfile::tempdir().unwrap();
    let mut definition = AgentRole::CodeReviewer.definition();
    definition.instructions = "Check boundary cases".into();
    definition.budget = 1;
    let (db, run, _) =
        ready_with(dir.path(), VERSION, Overrides::default(), Some(definition)).await;
    let mut reviewer = Reviewer::reporting(VERSION);
    reviewer.lost = true;
    assert_eq!(
        db.start_review(run, &reviewer).await,
        Err(feature::Error::Provider(ProviderError::Timeout))
    );
    let pending = db.review(run).await.unwrap().unwrap();
    let project = pending.candidate().input.project;
    let id = pending.job.agent.as_ref().unwrap().profile.id;
    db.change_profiles(project, 2, AgentChange::Reset(id))
        .await
        .unwrap();
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let review = db.inspect_review(run, &reviewer).await.unwrap();
    assert!(
        review
            .job
            .prompt()
            .unwrap()
            .contains("Check boundary cases")
    );
    db.repair_review(run, review.revision).await.unwrap();
    writer(dir.path(), &db, "filter-v1 repaired", true).await;
    use axiom_engine::routing::Point;
    let routes = db.routes(run).await.unwrap();
    assert!(matches!(
        routes.last().unwrap().point,
        Point::Worker { fix: true, .. }
    ));
    assert_eq!(
        routes
            .iter()
            .find(|r| r.point == Point::Review(review.job.id))
            .unwrap()
            .decision,
        *review.job.routing.unwrap()
    );
    let exhausted = context::ProbeReview(reviewer, context::Fault::NeverCall);
    assert_eq!(
        db.start_review(run, &exhausted).await,
        Err(feature::Error::Provider(ProviderError::Limit))
    );
    assert_eq!(exhausted.0.starts.get(), 1);
}

#[tokio::test]
async fn voluntary_review_and_prompt_ceiling_stop_before_a_correction_charge() {
    use super::super::super::scheduler::set;
    use axiom_engine::settings::Flag;
    for (limit, value) in [(Limit::AiStarts, 4), (Limit::PromptKiB, 0)] {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = Overrides::default();
        settings.flags.insert(Flag::IndependentReview, false);
        let (db, run, _) = ready_with(dir.path(), VERSION, settings, None).await;
        let reviewer = Reviewer::reporting(VERSION);
        db.start_review(run, &reviewer).await.unwrap().unwrap();
        let r = db.inspect_review(run, &reviewer).await.unwrap();
        assert!(r.repairable());
        let project = r.candidate().input.project;
        set(&db, project, Layer::Ceilings, &[(limit, value)]).await;
        let report = db.analytics(project).await.unwrap();
        assert_eq!(report.runs[0].starts.len(), 3);
        assert!(report.runs[0].budget.independent_review_reserved);
        assert!(db.repair_review(run, r.revision).await.is_err());
        assert_eq!(db.repair_budget(run).await.unwrap().cycles, 0);
        assert_eq!(db.review(run).await.unwrap().unwrap(), r);
    }
}

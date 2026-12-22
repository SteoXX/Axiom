use super::*;
use axiom_engine::{
    analytics::{ActiveTime, Error as AnalyticsError, Method, Provider, Work},
    scheduler::{Control, Observation},
};
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};

fn work(seconds: u64, method: Method) -> Work {
    Work {
        revision: 0,
        active: Some(ActiveTime { seconds, method }),
    }
}

#[tokio::test]
async fn stale_time_edits_cannot_cross_projects_or_overwrite_missing_and_zero() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let other = scheduler::project(dir.path(), db, "Other").await;
    let g = scheduler::graph(&p, &a, &request, &["src"]).await;
    let run = g.input.run;
    let reader = SqliteJournal::open_read_only(dir.path()).await.unwrap();
    let measured = work(0, Method::Measured);
    let estimated = work(135, Method::Estimated);
    assert_eq!(
        db.save_active_time(RequestId::new(), other.id, run, measured)
            .await,
        Err(AnalyticsError::Missing)
    );
    assert_eq!(
        db.save_active_time(
            RequestId::new(),
            a.id,
            run,
            work(u64::MAX, Method::Estimated)
        )
        .await,
        Err(AnalyticsError::Invalid)
    );
    assert!(reader.analytics(other.id).await.unwrap().runs.is_empty());
    assert_eq!(
        reader
            .analytics(a.id)
            .await
            .unwrap()
            .totals()
            .active_missing,
        1
    );
    let original = RequestId::new();
    let saved = db
        .save_active_time(original, a.id, run, measured)
        .await
        .unwrap();
    assert_eq!(saved.revision, 1);
    assert_eq!(
        reader.analytics(a.id).await.unwrap().totals().measured_secs,
        Some(0)
    );
    assert_eq!(
        db.save_active_time(RequestId::new(), a.id, run, estimated)
            .await,
        Err(AnalyticsError::Stale)
    );
    let saved = db
        .save_active_time(
            RequestId::new(),
            a.id,
            run,
            Work {
                revision: 1,
                ..estimated
            },
        )
        .await
        .unwrap();
    assert_eq!(saved.revision, 2);
    // Retrying the first command with a fresh revision cannot append it again.
    assert_eq!(
        db.save_active_time(original, a.id, run, saved).await,
        Err(AnalyticsError::Stale)
    );
    let mut audit = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(dir.path().join("clarifications.sqlite3"))
            .read_only(true),
    )
    .await
    .unwrap();
    let row: (i64, i64, i64) = sqlx::query_as(
        "SELECT revision, format_version, unixepoch(recorded_at) FROM active_time WHERE command_id=?"
    ).bind(original.to_string()).fetch_one(&mut audit).await.unwrap();
    assert_eq!((row.0, row.1), (1, 1));
    assert!(row.2 > 0);
    audit.close().await.unwrap();
    assert!(
        reader
            .save_active_time(RequestId::new(), a.id, run, saved)
            .await
            .is_err()
    );
    let totals = reader.analytics(a.id).await.unwrap().totals();
    assert_eq!(totals.measured_secs, None);
    assert_eq!(totals.estimated_secs, Some(135));
    assert_eq!(totals.active_missing, 0);
    db.save_active_time(
        RequestId::new(),
        a.id,
        run,
        Work {
            revision: 2,
            active: None,
        },
    )
    .await
    .unwrap();
    reader.close().await;
    p.journal.close().await;
    let reopened = SqliteJournal::open(dir.path()).await.unwrap();
    let report = reopened.analytics(a.id).await.unwrap();
    assert_eq!(
        report.runs[0].work,
        Work {
            revision: 3,
            active: None
        }
    );
    assert_eq!(report.totals().active_missing, 1);
}

#[tokio::test]
async fn route_reservations_do_not_claim_turns_and_exports_have_no_private_input() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, mut request) = setup(dir.path()).await;
    let db = &p.journal;
    request.brief = "A confidential question for a private team".into();
    request.criteria = vec!["sensitive receipt".into()];
    request.impacts.insert(Impact::SharedContract);
    let g = scheduler::graph(&p, &a, &request, &["secret_task"]).await;
    let g = edit(db, &g, Edit::Approve).await.unwrap();
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let first = db.reserve(&scheduler::provider()).await.unwrap().unwrap();
    let run = g.input.run;
    let report = db.analytics(a.id).await.unwrap();
    let summary = &report.runs[0];
    assert_eq!(summary.approvals, 1);
    assert_eq!(summary.interventions, 0);
    assert_eq!(summary.providers.len(), 1);
    let usage = summary.providers[0];
    assert_eq!(usage.provider, Provider::T3Codex);
    assert_eq!(usage.model, Some(Model::SolMedium));
    assert_eq!((usage.reservations, usage.confirmed_turns), (2, 1));
    assert_eq!(
        (usage.tokens, usage.charged_micros, usage.estimated_micros),
        (None, None, None)
    );
    assert_eq!(summary.accepted, None);
    assert_eq!((summary.checks_passed, summary.checks_failed), (0, 0));
    db.observe(first.lease.operation, Observation::Failed)
        .await
        .unwrap();
    let current = scheduler::view(db, &g).await;
    db.control(RequestId::new(), &current, Control::Retry(first.task.id))
        .await
        .unwrap();
    assert_eq!(db.analytics(a.id).await.unwrap().totals().retries, 0);
    let _retry = db.reserve(&scheduler::provider()).await.unwrap().unwrap();
    let report = db.analytics(a.id).await.unwrap();
    assert_eq!(report.totals().retries, 1);
    assert_eq!(report.totals().interventions, 1);
    assert_eq!(report.totals().providers[0].reservations, 3);
    let export = report.export_json().unwrap();
    for secret in [
        "secret_task",
        "confidential",
        "sensitive",
        "Example",
        "cargo test",
        &run.to_string(),
        &a.id.to_string(),
        &first.lease.operation.to_string(),
        &dir.path().to_string_lossy(),
    ] {
        assert!(!export.contains(secret), "private value leaked");
    }
    let value: serde_json::Value = serde_json::from_str(&export).unwrap();
    assert_eq!(value["units"]["time"], "seconds");
    assert_eq!(value["units"]["money"], "millionths of USD");
    assert_eq!(value["runs"][0]["providers"][0]["confirmed_turns"], 1);
    assert!(value["runs"][0]["providers"][0]["charged_micros"].is_null());
}

#[tokio::test]
async fn v20_upgrade_preserves_run_and_does_not_infer_human_time_from_wall_time() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let g = scheduler::graph(&p, &a, &request, &["src"]).await;
    p.journal.close().await;
    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::raw_sql("DROP VIEW ai_reservations; DROP VIEW run_durations; DROP TABLE active_time; PRAGMA user_version=20;")
        .execute(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let report = db.analytics(a.id).await.unwrap();
    assert_eq!(report.runs[0].run, g.input.run);
    assert_eq!(report.runs[0].work, Work::default());
    assert!(report.runs[0].elapsed_secs.is_some());
    assert_eq!(report.runs[0].providers[0].confirmed_turns, 1);
}

#[tokio::test]
async fn distinguish_a_single_operator_grant_from_its_writes_and_marked_test_commands() {
    use axiom_engine::analytics::{Input, Inputs};
    let dir = tempfile::tempdir().unwrap();
    let (mut p, a, mut request) = setup(dir.path()).await;
    let db = p.journal.clone();
    p.journal = db.clone().with_input(RequestId::new(), Input::Plan, false);
    request.impacts.insert(Impact::SharedContract);
    let g = scheduler::graph(&p, &a, &request, &["src"]).await;
    let approve = db
        .clone()
        .with_input(RequestId::new(), Input::Approve, false);
    let approved = edit(&approve, &g, Edit::Approve).await.unwrap();
    let stale = db
        .clone()
        .with_input(RequestId::new(), Input::Approve, false);
    assert!(edit(&stale, &g, Edit::Approve).await.is_err());
    let launch = db
        .clone()
        .with_input(RequestId::new(), Input::Execute, false);
    launch
        .enqueue(RequestId::new(), &approved, Default::default(), false)
        .await
        .unwrap();
    let lease = db.reserve(&scheduler::provider()).await.unwrap().unwrap();
    db.observe(lease.lease.operation, Observation::Failed)
        .await
        .unwrap();
    let current = scheduler::view(&db, &approved).await;
    let retry = db.clone().with_input(RequestId::new(), Input::Retry, true);
    retry
        .control(RequestId::new(), &current, Control::Retry(lease.task.id))
        .await
        .unwrap();
    let report = db.analytics(a.id).await.unwrap();
    assert_eq!(
        report.runs[0].inputs,
        Some(Inputs {
            operator_actions: 3,
            policy_approvals: 1,
            execution_consents: 1,
            test_actions: 1,
            ..Default::default()
        })
    );
    assert_eq!(report.totals().interventions, 0);
    assert_eq!(report.totals().operator_actions, Some(3));
    assert_eq!(report.totals().test_actions, Some(1));
    // A project containing an older run must not present a partial total.
    p.journal = db.clone();
    let old = scheduler::graph(&p, &a, &request, &["historical"]).await;
    edit(&stale, &old, Edit::Approve).await.unwrap();
    let mixed = db.analytics(a.id).await.unwrap();
    assert!(
        mixed
            .runs
            .iter()
            .any(|r| r.run == old.input.run && r.inputs.is_none())
    );
    assert_eq!(mixed.totals().operator_actions, None);
    assert_eq!(mixed.totals().test_actions, None);
}

#[tokio::test]
async fn upgrade_early_v26_preserves_inputs_without_inventing_retry_coverage() {
    use axiom_engine::analytics::Input;
    let dir = tempfile::tempdir().unwrap();
    let (p, project, request) = setup(dir.path()).await;
    let g = scheduler::graph(&p, &project, &request, &["src"]).await;
    p.journal.close().await;
    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::query("DROP TABLE run_inputs")
        .execute(&mut conn)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("../../migrations/0026_interactions.sql"))
        .execute(&mut conn)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO run_inputs(command_id,run_id,origin,action) VALUES (?,?,'Operator','Plan')",
    )
    .bind(RequestId::new().to_string())
    .bind(g.input.run.to_string())
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let old = db.analytics(project.id).await.unwrap();
    assert_eq!(old.runs[0].inputs, None);
    db.clone()
        .with_input(RequestId::new(), Input::Execute, false)
        .enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let mut audit = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(dir.path().join("clarifications.sqlite3"))
            .read_only(true),
    )
    .await
    .unwrap();
    let markers: Vec<Option<bool>> =
        sqlx::query_scalar("SELECT review_retry FROM run_inputs ORDER BY rowid")
            .fetch_all(&mut audit)
            .await
            .unwrap();
    assert_eq!(markers, [None, Some(false)]);
    audit.close().await.unwrap();
    assert_eq!(
        db.analytics(project.id)
            .await
            .unwrap()
            .totals()
            .operator_actions,
        None
    );
}

#[tokio::test]
async fn racing_workers_cannot_spend_the_reserved_review_slot_after_restart() {
    use axiom_engine::{
        analytics::Role,
        scheduler::{Blocked, TaskState},
        settings::Limit,
    };

    let dir = tempfile::tempdir().unwrap();
    let (p, project, mut request) = setup(dir.path()).await;
    request.impacts.insert(Impact::SharedContract);
    let db = &p.journal;
    scheduler::set(db, project.id, Layer::NextRun, &[(Limit::AiStarts, 3)]).await;
    let g = scheduler::graph(&p, &project, &request, &["first", "second"]).await;
    let g = edit(db, &g, Edit::Approve).await.unwrap();
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();

    let other = SqliteJournal::open(dir.path()).await.unwrap();
    let provider = scheduler::provider();
    let (left, right) = tokio::join!(db.reserve(&provider), other.reserve(&provider));
    let granted = [left.unwrap(), right.unwrap()];
    assert_eq!(granted.iter().flatten().count(), 1);
    let operation = granted.iter().flatten().next().unwrap().lease.operation;
    assert_eq!(db.active().await.unwrap()[0].lease.operation, operation);

    other.close().await;
    db.clone().close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert!(db.reserve(&provider).await.unwrap().is_none());
    assert!(!db.waiting_for_capacity(&provider).await.unwrap());
    assert!(
        scheduler::view(&db, &g)
            .await
            .tasks
            .iter()
            .any(|t| t.state == TaskState::Queued(Some(Blocked::Usage)))
    );
    let report = db.analytics(project.id).await.unwrap();
    let run = &report.runs[0];
    assert_eq!(run.request, Some(g.input.request));
    assert_eq!(run.budget.remaining_starts, Some(1));
    assert!(run.budget.independent_review_reserved);
    assert_eq!(run.starts.len(), 2);
    let worker = run.starts.iter().find(|s| s.role == Role::Worker).unwrap();
    assert_eq!(worker.operation, Some(operation));
    assert!(worker.reserved);
    assert!(worker.binding.is_none());
    assert!(worker.measurement.is_none());
}

#[tokio::test]
async fn planner_limits_deny_without_a_start_or_consuming_upcoming_settings() {
    use axiom_engine::{
        planning::Error as PlanError,
        settings::{Flag, Limit},
    };
    for key in [
        Some(Limit::PlanningStarts),
        Some(Limit::PromptKiB),
        Some(Limit::AiMinutes),
        None,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (p, project, request) = setup(dir.path()).await;
        let db = &p.journal;
        let current = db.settings(project.id).await.unwrap();
        let mut prefs = current.next_run;
        if let Some(key) = key {
            prefs.limits.insert(key, u16::from(key == Limit::PromptKiB));
        } else {
            prefs.flags.insert(Flag::RequireTokenAccounting, true);
            prefs.limits.insert(Limit::TokenWarningK, 100);
        }
        let configured = db
            .save_settings(project.id, current.revision, Layer::NextRun, prefs.clone())
            .await
            .unwrap();
        let frozen = configured.effective().unwrap();
        let result = p.request(&project, request, Model::SolMedium, frozen).await;
        assert!(
            matches!(result, Err(PlanError::Limit)),
            "{key:?}: {result:?}"
        );
        assert_eq!(p.threads.launches.get(), 0);
        assert!(db.analytics(project.id).await.unwrap().runs.is_empty());
        assert_eq!(db.settings(project.id).await.unwrap().next_run, prefs);
    }
}

#[tokio::test]
async fn late_planner_receipts_keep_a_single_original_start_and_report_partial_usage() {
    use axiom_engine::{
        analytics::{Measurement, Role},
        planning::{Journal, State},
        settings::Limit,
    };
    let dir = tempfile::tempdir().unwrap();
    let (mut p, project, request) = setup(dir.path()).await;
    let run = request.run;
    scheduler::set(
        &p.journal,
        project.id,
        Layer::NextRun,
        &[(Limit::TokenWarningK, 1)],
    )
    .await;
    p.threads.lose_receipt = true;
    let frozen = p
        .journal
        .settings(project.id)
        .await
        .unwrap()
        .effective()
        .unwrap();
    assert!(
        p.request(&project, request, Model::SolMedium, frozen)
            .await
            .is_err()
    );
    let crash = p.journal.analytics(project.id).await.unwrap();
    let pending = &crash.runs[0].starts[0];
    assert_eq!(pending.role, Role::Planning);
    let prepared = p
        .journal
        .generation(run)
        .await
        .unwrap()
        .unwrap()
        .prompt()
        .unwrap();
    assert_eq!(pending.prepared_prompt_bytes, Some(prepared.len() as u64));
    assert!(pending.binding.is_none());
    assert!(pending.measurement.is_none());
    p.journal.close().await;

    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let mut snapshot = db.generation(run).await.unwrap().unwrap();
    snapshot.state = State::Running;
    snapshot.binding = Some(binding());
    snapshot.sequence += 1;
    snapshot.binding.as_mut().unwrap().measurement = Some(Measurement {
        input: Some(1_200),
        cached: Some(1_000),
        observed: Some(Model::SolMedium),
        ..Default::default()
    });
    db.append(&snapshot).await.unwrap();
    let report = db.analytics(project.id).await.unwrap();
    assert_eq!(report.runs[0].starts.len(), 1);
    assert_eq!(report.runs[0].budget.observed_tokens, None);
    assert!(report.runs[0].budget.token_warning_reached);

    let terminal = Measurement {
        input: Some(1_500),
        output: Some(100),
        reasoning: Some(20),
        ..Default::default()
    };
    for receipt in [terminal, terminal] {
        snapshot.sequence += 1;
        Measurement::enrich(
            &mut snapshot.binding.as_mut().unwrap().measurement,
            Some(receipt),
        );
        db.append(&snapshot).await.unwrap();
    }
    let report = db.analytics(project.id).await.unwrap();
    let run = &report.runs[0];
    assert_eq!(run.starts.len(), 1);
    assert_eq!(
        run.starts[0].prepared_prompt_bytes,
        Some(prepared.len() as u64)
    );
    assert_eq!(run.budget.observed_tokens, Some(1_600));
    assert_eq!(run.providers[0].tokens, Some(1_600));
    let measure = run.starts[0].measurement.unwrap();
    assert_eq!(measure.uncached(), Some(500));
    assert_eq!(run.starts[0].binding.as_ref().unwrap().turn, binding().turn);
    let export = report.export_json().unwrap();
    assert!(!export.contains(&binding().thread.to_string()));
    assert!(!export.contains(&binding().turn.0));
    let view: serde_json::Value = serde_json::from_str(&export).unwrap();
    assert_eq!(
        view["runs"][0]["ai_starts"][0]["observations"]["reasoning_tokens"],
        20
    );
}

#[tokio::test]
async fn token_policy_observes_next_run_precedence_and_later_tightening() {
    use axiom_engine::settings::Flag;
    let dir = tempfile::tempdir().unwrap();
    let (p, project, request) = setup(dir.path()).await;
    let db = &p.journal;
    let current = db.settings(project.id).await.unwrap();
    let mut prefs = current.user;
    prefs.flags.insert(Flag::RequireTokenAccounting, true);
    let global = db
        .save_settings(project.id, current.revision, Layer::User, prefs)
        .await
        .unwrap();
    let mut next = global.next_run;
    next.flags.insert(Flag::RequireTokenAccounting, false);
    let configured = db
        .save_settings(project.id, global.revision, Layer::NextRun, next)
        .await
        .unwrap();
    p.request(
        &project,
        request,
        Model::SolMedium,
        configured.effective().unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(p.threads.launches.get(), 1);
    assert!(
        !db.analytics(project.id).await.unwrap().runs[0]
            .budget
            .requires_tokens
    );

    let project = scheduler::project(dir.path(), db, "Other with local override").await;
    let current = db.settings(project.id).await.unwrap();
    let mut initial = current.project;
    initial.flags.insert(Flag::RequireTokenAccounting, false);
    db.save_settings(project.id, current.revision, Layer::Project, initial)
        .await
        .unwrap();
    // Start with accounting disabled on this project and tighten later.
    let request = axiom_engine::planning::review::Request {
        request: RequestId::new(),
        run: RunId::new(),
        brief: "Add diagnostics".into(),
        criteria: vec!["Report failures".into()],
        conventions: "Rust".into(),
        repositories: vec![Scope {
            repository: project.repositories[0].id,
            read: vec![".".into()],
            write: vec![".".into()],
        }],
        impacts: Default::default(),
    };
    let g = scheduler::graph(&p, &project, &request, &["src"]).await;
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();

    let current = db.settings(project.id).await.unwrap();
    let mut tighter = current.project;
    tighter.flags.insert(Flag::RequireTokenAccounting, true);
    db.save_settings(project.id, current.revision, Layer::Project, tighter)
        .await
        .unwrap();
    assert!(
        db.analytics(project.id).await.unwrap().runs[0]
            .budget
            .requires_tokens
    );
    assert!(db.reserve(&scheduler::provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn oversized_worker_prompt_denies_before_reserving_a_start() {
    use axiom_engine::{
        analytics::Role,
        scheduler::{Blocked, TaskState},
        settings::Limit,
    };
    let dir = tempfile::tempdir().unwrap();
    let (p, project, request) = setup(dir.path()).await;
    let db = &p.journal;
    scheduler::set(db, project.id, Layer::NextRun, &[(Limit::AiStarts, 3)]).await;
    let frozen = db.settings(project.id).await.unwrap().effective().unwrap();
    let g = p
        .request(&project, request, Model::SolMedium, frozen)
        .await
        .unwrap();
    let mut worker = task(&g, "worker", &[]);
    worker.objective =
        "Keep the approved interface and verify the date filter preserves existing entries. "
            .repeat(18);
    let g = propose(&p, &g, vec![worker], &[]).await;
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    scheduler::set(db, project.id, Layer::Ceilings, &[(Limit::PromptKiB, 1)]).await;

    let provider = scheduler::provider();
    assert!(db.reserve(&provider).await.unwrap().is_none());
    assert!(db.active().await.unwrap().is_empty());
    let schedule = scheduler::view(db, &g).await;
    assert_eq!(
        schedule.tasks[0].state,
        TaskState::Queued(Some(Blocked::Usage))
    );
    assert_eq!(schedule.tasks[0].attempts, 0);
    let report = db.analytics(project.id).await.unwrap();
    let run = &report.runs[0];
    assert_eq!(run.budget.remaining_starts, Some(2));
    assert!(run.starts.iter().all(|s| s.role != Role::Worker));

    scheduler::set(db, project.id, Layer::Ceilings, &[(Limit::PromptKiB, 3)]).await;
    assert!(db.reserve(&provider).await.unwrap().is_none());
}

#[tokio::test]
async fn relaxing_a_temporary_usage_ceiling_cannot_restart_a_frozen_queue() {
    use axiom_engine::settings::Limit;
    let dir = tempfile::tempdir().unwrap();
    let (p, project, request) = setup(dir.path()).await;
    let db = &p.journal;
    let g = scheduler::graph(&p, &project, &request, &["src"]).await;
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();

    scheduler::set(db, project.id, Layer::Ceilings, &[(Limit::AiStarts, 1)]).await;
    let provider = scheduler::provider();
    assert!(db.reserve(&provider).await.unwrap().is_none());
    let current = db.settings(project.id).await.unwrap();
    let mut relaxed = current.ceilings;
    relaxed.limits.remove(&Limit::AiStarts);
    db.save_settings(project.id, current.revision, Layer::Ceilings, relaxed)
        .await
        .unwrap();
    db.clone().close().await;
    let reopened = SqliteJournal::open(dir.path()).await.unwrap();
    let report = reopened.analytics(project.id).await.unwrap();
    assert_eq!(report.runs[0].budget.remaining_starts, Some(0));
    assert!(reopened.reserve(&provider).await.unwrap().is_none());
    let p = Planner {
        journal: reopened,
        threads: Fixture::default(),
    };
    let next = scheduler::graph(&p, &project, &request, &["src"]).await;
    p.journal
        .enqueue(RequestId::new(), &next, Default::default(), false)
        .await
        .unwrap();
    assert_eq!(
        p.journal
            .reserve(&provider)
            .await
            .unwrap()
            .unwrap()
            .generation
            .input
            .run,
        next.input.run
    );
}

#[tokio::test]
async fn early_v30_projection_is_replaced_without_losing_grants() {
    let dir = tempfile::tempdir().unwrap();
    let (p, project, request) = setup(dir.path()).await;
    let g = scheduler::graph(&p, &project, &request, &["src"]).await;
    p.journal
        .enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let granted = p
        .journal
        .reserve(&scheduler::provider())
        .await
        .unwrap()
        .unwrap();
    let before = p.journal.analytics(project.id).await.unwrap();
    assert_eq!(before.runs[0].starts.len(), 2);
    p.journal.close().await;
    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::raw_sql(
        "DROP VIEW ai_reservations;
        CREATE VIEW ai_reservations AS SELECT run_id FROM runs;
        PRAGMA user_version=30;",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    let reopened = SqliteJournal::open(dir.path()).await.unwrap();
    let after = reopened.analytics(project.id).await.unwrap();
    assert_eq!(after.runs[0].starts, before.runs[0].starts);
    assert_eq!(
        reopened.active().await.unwrap()[0].lease.operation,
        granted.lease.operation
    );
}

use axiom_engine::{
    catalog::{Change, Registration, Target},
    clarification::{self, ProjectId},
    decisions::Autonomy,
    feature,
    history::{Error, Filter, Status, Workflow},
    ids::{RequestId, RunId},
    planning::{self, Generation, Journal, Model, PlanId, Revision, State},
    settings::{Invalid, Limit, Overrides, Scope, Source},
};
use axiom_infrastructure::SqliteJournal;
use std::process::Command;

fn plan(project: ProjectId) -> Generation {
    let mut input: planning::Input =
        serde_json::from_str(include_str!("../examples/planning/simple.json")).unwrap();
    input.project = project;
    input.run = RunId::new();
    input.request = RequestId::new();
    input.repositories[0].project = project;
    Generation {
        id: PlanId::new(),
        revision: Revision::FIRST,
        sequence: 1,
        input,
        t3_project: project,
        model: Model::SolMedium,
        protocol: Default::default(),
        workspace: None,
        binding: None,
        state: State::Launching,
    }
}

async fn projects(db: &SqliteJournal) -> (ProjectId, ProjectId) {
    db.change_catalog(0, Change::Create("Alpha".into(), None))
        .await
        .unwrap();
    let catalog = db
        .change_catalog(1, Change::Create("Beta".into(), None))
        .await
        .unwrap();
    (catalog.projects[0].id, catalog.projects[1].id)
}

#[tokio::test]
async fn freeze_settings_once_and_keep_requests_and_filters_project_scoped() {
    let temp = tempfile::tempdir().unwrap();
    let db = SqliteJournal::open(temp.path()).await.unwrap();
    let (a, b) = projects(&db).await;
    let mut prefs = Overrides::default();
    prefs.limits.insert(Limit::ProjectAgents, 2);
    db.save_settings(a, 0, Scope::User, prefs.clone())
        .await
        .unwrap();
    prefs.limits.insert(Limit::ProjectAgents, 3);
    assert_eq!(
        db.save_settings(a, 0, Scope::Project, prefs.clone()).await,
        Err(Error::Stale)
    );
    let preview = db
        .save_settings(a, 1, Scope::Project, prefs.clone())
        .await
        .unwrap();
    assert_eq!(
        preview.effective().unwrap().limits[&Limit::ProjectAgents].value,
        3
    );
    prefs.limits.insert(Limit::ProjectAgents, 0);
    assert_eq!(
        db.save_settings(a, 2, Scope::User, prefs.clone()).await,
        Err(Error::Invalid(Invalid::ZeroConcurrency))
    );
    prefs.limits.insert(Limit::ProjectAgents, 4);
    db.save_settings(a, 2, Scope::Ceilings, prefs.clone())
        .await
        .unwrap();
    prefs.limits.insert(Limit::ProjectAgents, 7);
    prefs.autonomy = Some(Autonomy::Supervised);
    db.save_settings(a, 3, Scope::NextRun, prefs).await.unwrap();
    let beta = plan(b);
    db.append(&beta).await.unwrap();
    let beta_settings = db.run_settings(beta.input.run).await.unwrap().unwrap();
    assert_eq!(beta_settings.limits[&Limit::ProjectAgents].value, 2);
    assert_eq!(beta_settings.autonomy.value, Autonomy::Autonomous);
    let mut alpha = plan(a);
    db.append(&alpha).await.unwrap();
    let first = db.run_settings(alpha.input.run).await.unwrap().unwrap();
    assert_eq!(first.revision, 4);
    assert_eq!(first.autonomy.value, Autonomy::Supervised);
    assert_eq!(first.autonomy.source, Source::Run);
    assert_eq!(first.limits[&Limit::ProjectAgents].source, Source::Ceiling);
    assert_eq!(first.limits[&Limit::ProjectAgents].value, 4);
    assert_eq!(db.settings(a).await.unwrap().next_run, Overrides::default());
    db.save_settings(a, 5, Scope::Ceilings, Overrides::default())
        .await
        .unwrap();
    alpha.sequence += 1;
    alpha.state = State::Failed;
    db.append(&alpha).await.unwrap();
    let retry = Generation {
        id: PlanId::new(),
        input: planning::Input {
            run: RunId::new(),
            ..alpha.input.clone()
        },
        sequence: 1,
        state: State::Launching,
        ..alpha.clone()
    };
    db.append(&retry).await.unwrap();
    let filter = Filter {
        status: Some(Status::Failed),
        workflow: Some(Workflow::Planning),
    };
    db.save_filter(a, Filter::default(), filter).await.unwrap();
    assert_eq!(
        db.save_filter(a, Filter::default(), Filter::default())
            .await,
        Err(axiom_engine::history::Error::Stale)
    );
    db.close().await;
    let db = SqliteJournal::open(temp.path()).await.unwrap();
    let history = db.history(a).await.unwrap();
    assert_eq!(history.entries.len(), 2);
    assert_eq!(history.entries[0].run, retry.input.run);
    assert_eq!(history.entries[0].request, history.entries[1].request);
    assert_eq!(
        history.entries[0].settings.as_ref().unwrap().autonomy.value,
        Autonomy::Autonomous
    );
    assert_eq!(history.filter, filter);
    assert_eq!(history.visible().count(), 1);
    let old = history.visible().next().unwrap();
    assert_eq!(old.run, alpha.input.run);
    assert_eq!(old.settings, Some(first));
    let other = db.history(b).await.unwrap();
    assert_eq!(other.filter, Filter::default());
    assert_eq!(other.entries.len(), 1);
    assert_eq!(other.entries[0].run, beta.input.run);
}

#[tokio::test]
async fn mismatched_request_rolls_back_planning_intent_and_preserves_next_run_policy() {
    let temp = tempfile::tempdir().unwrap();
    let db = SqliteJournal::open(temp.path()).await.unwrap();
    let (a, b) = projects(&db).await;
    let first = plan(a);
    db.append(&first).await.unwrap();
    let mut second = plan(b);
    second.input.request = first.input.request;
    let overrides = Overrides {
        autonomy: Some(Autonomy::Assisted),
        ..Overrides::default()
    };
    db.save_settings(b, 0, Scope::NextRun, overrides.clone())
        .await
        .unwrap();
    assert!(db.append(&second).await.is_err());
    assert!(db.generation(second.input.run).await.unwrap().is_none());
    assert_eq!(db.settings(b).await.unwrap().next_run, overrides);
    assert!(db.history(b).await.unwrap().entries.is_empty());
}

#[tokio::test]
async fn keep_feature_evidence_and_clarification_owner_after_reusing_a_path_and_t3_binding() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let source = dir.join("Città nuova");
    std::fs::create_dir(&source).unwrap();
    assert!(
        Command::new("git")
            .current_dir(&source)
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success()
    );
    let mut old: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/m2-v4.json")).unwrap();
    let mut run: feature::Run = serde_json::from_value(old["features"].take()).unwrap();
    run.revision = 1;
    run.repository = dunce::canonicalize(&source).unwrap();
    run.implementation
        .as_mut()
        .unwrap()
        .evidence
        .as_mut()
        .unwrap()
        .directory = run.check_path();
    run.delivery = None;
    let mut clarification: clarification::Run =
        serde_json::from_value(old["clarifications"].take()).unwrap();
    clarification.revision = 1;
    clarification.phase = clarification::Phase::Completed;
    let db = SqliteJournal::open(dir).await.unwrap();
    let a = db
        .change_catalog(
            0,
            Change::Create("Alpha".into(), Some(clarification.project)),
        )
        .await
        .unwrap()
        .projects[0]
        .id;
    let registration = Registration {
        profile: None,
        target: Target::Local(source),
        base: "main".into(),
        checks: vec!["test".into()],
    };
    db.change_catalog(1, Change::Attach(a, registration.clone()))
        .await
        .unwrap();
    feature::Journal::append(&db, &run).await.unwrap();
    clarification::Journal::append(&db, &clarification)
        .await
        .unwrap();
    db.change_catalog(2, Change::Remove(a)).await.unwrap();
    let b = db
        .change_catalog(
            3,
            Change::Create("Beta".into(), Some(clarification.project)),
        )
        .await
        .unwrap()
        .projects[0]
        .id;
    db.change_catalog(4, Change::Attach(b, registration))
        .await
        .unwrap();
    db.close().await;
    let db = SqliteJournal::open(dir).await.unwrap();
    let history = db.history(a).await.unwrap();
    assert_eq!(history.entries.len(), 2);
    let check = history.entries[1].evidence.as_ref().unwrap();
    assert_eq!(Some(&check.head), run.verified_head());
    assert!(check.passed);
    assert_eq!(check.exit_code, Some(0));
    assert!(history.entries[0].request.brief.is_none());
    assert!(db.history(b).await.unwrap().entries.is_empty());
    let report = db.analytics(a).await.unwrap();
    assert!(db.analytics(b).await.unwrap().runs.is_empty());
    let totals = report.totals();
    assert_eq!(totals.runs, 2);
    assert_eq!(totals.interventions, 1);
    assert_eq!((totals.checks_passed, totals.checks_failed), (1, 0));
    assert_eq!(totals.providers[0].confirmed_turns, 2);
    let export = report.export_json().unwrap();
    for secret in [
        "feature.txt",
        "private",
        "turn-1",
        "Città nuova",
        "python3",
        "Add a file",
    ] {
        assert!(!export.contains(secret));
    }
}

#[tokio::test]
async fn real_v6_upgrade_preserves_unfinished_work_without_inventing_ownership_or_settings() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let db = SqliteJournal::open(dir).await.unwrap();
    let old: serde_json::Value = serde_json::from_str(include_str!("fixtures/m2-v4.json")).unwrap();
    let mut clarification: clarification::Run =
        serde_json::from_value(old["clarifications"].clone()).unwrap();
    clarification.revision = 1;
    let a = db
        .change_catalog(0, Change::Create("A".into(), Some(clarification.project)))
        .await
        .unwrap()
        .projects[0]
        .id;
    let pending = plan(a);
    db.append(&pending).await.unwrap();
    clarification::Journal::append(&db, &clarification)
        .await
        .unwrap();
    db.close().await;
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::raw_sql(include_str!("fixtures/before_v7.sql"))
        .execute(&pool)
        .await
        .unwrap();
    // v6 keyed operations by run, without enforcing global request identity.
    let mut other = plan(ProjectId::parse("fee319af-5f2d-4c8a-8d15-fb79c06ee717").unwrap());
    other.input.request = pending.input.request;
    other.input.run = clarification.id.try_into().unwrap();
    other.input.brief = "A different request on a second project".into();
    sqlx::query("INSERT INTO planning(project_id,run_id,sequence,plan_id,state) VALUES(?,?,1,?,?)")
        .bind(other.input.project.to_string())
        .bind(other.input.run.to_string())
        .bind(other.id.to_string())
        .bind(serde_json::to_string(&other).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("PRAGMA user_version=6")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    let db = SqliteJournal::open(dir).await.unwrap();
    assert_eq!(
        db.generation(pending.input.run).await.unwrap(),
        Some(pending.clone())
    );
    assert_eq!(
        clarification::Journal::current(&db).await.unwrap(),
        Some(clarification.clone())
    );
    let catalog = db.catalog().await.unwrap();
    assert_eq!(catalog.active.len(), 2);
    assert_eq!(catalog.unassigned.len(), 1);
    assert_eq!(catalog.unassigned[0].run, other.input.run);
    assert_eq!(
        db.generation(other.input.run).await.unwrap(),
        Some(other.clone())
    );
    let imported = db.history(other.input.project).await.unwrap();
    assert_eq!(imported.entries.len(), 1);
    assert_eq!(imported.entries[0].request.id, pending.input.request);
    assert_eq!(imported.entries[0].run, other.input.run);
    let report = db.analytics(other.input.project).await.unwrap();
    let imported_run = &report.runs[0];
    assert_eq!(imported_run.run, other.input.run);
    assert_eq!(imported_run.request, Some(pending.input.request));
    assert!(imported_run.request_alias);
    assert_eq!(imported_run.starts.len(), 1);
    assert_eq!(
        imported_run.starts[0].role,
        axiom_engine::analytics::Role::Planning
    );
    assert!(
        db.analytics(a)
            .await
            .unwrap()
            .runs
            .iter()
            .filter(|r| r.workflow == Workflow::Clarification)
            .all(|r| r
                .starts
                .iter()
                .all(|s| s.role == axiom_engine::analytics::Role::Clarification))
    );
    assert_eq!(
        imported.entries[0].request.brief.as_ref(),
        Some(&other.input.brief)
    );
    assert!(
        db.durations(other.input.project)
            .await
            .unwrap()
            .contains_key(&other.input.run)
    );
    other.sequence += 1;
    other.state = State::Failed;
    db.append(&other).await.unwrap();
    assert!(
        db.durations(other.input.project)
            .await
            .unwrap()
            .contains_key(&other.input.run)
    );
    db.close().await;
    let db = SqliteJournal::open(dir).await.unwrap();
    assert_eq!(db.generation(other.input.run).await.unwrap(), Some(other));
    assert_eq!(
        db.run_settings(clarification.id.try_into().unwrap())
            .await
            .unwrap(),
        None
    );
    let history = db.history(a).await.unwrap();
    assert_eq!(history.entries.len(), 1);
    assert_eq!(history.entries[0].run, pending.input.run);
    assert_eq!(history.entries[0].settings, None);
}

#[tokio::test]
async fn racing_starts_consume_one_override_exactly_once_even_across_connections() {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let other = SqliteJournal::open(dir.path()).await.unwrap();
    let (a, _) = projects(&db).await;
    db.save_settings(
        a,
        0,
        Scope::NextRun,
        Overrides {
            autonomy: Some(Autonomy::Assisted),
            ..Overrides::default()
        },
    )
    .await
    .unwrap();
    let first = plan(a);
    let second = plan(a);
    let (x, y) = tokio::join!(db.append(&first), other.append(&second));
    x.unwrap();
    y.unwrap();
    let history = db.history(a).await.unwrap();
    let modes: Vec<_> = history
        .entries
        .iter()
        .map(|e| e.settings.as_ref().unwrap().autonomy.value)
        .collect();
    assert_eq!(modes, [Autonomy::Autonomous, Autonomy::Assisted]);
    assert!(db.settings(a).await.unwrap().next_run.autonomy.is_none());
}

#[tokio::test]
async fn planning_and_original_local_tools_reserve_the_same_global_capacity() {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let other = SqliteJournal::open(dir.path()).await.unwrap();
    let (project, _) = projects(&db).await;
    let mut ceiling = Overrides::default();
    ceiling.limits.insert(Limit::GlobalAgents, 1);
    db.save_settings(project, 0, Scope::Ceilings, ceiling)
        .await
        .unwrap();
    let old: serde_json::Value = serde_json::from_str(include_str!("fixtures/m2-v4.json")).unwrap();
    let mut question: clarification::Run =
        serde_json::from_value(old["clarifications"].clone()).unwrap();
    question.revision = 1;
    question.phase = clarification::Phase::Launching;
    let mut feature: feature::Run = serde_json::from_value(old["features"].clone()).unwrap();
    feature.revision = 1;
    feature.phase = feature::Phase::Preparing;
    feature.delivery = None;
    let mut first = plan(project);
    db.append(&first).await.unwrap();
    assert_eq!(
        clarification::Journal::append(&other, &question).await,
        Err(clarification::Error::Limit)
    );
    assert_eq!(
        feature::Journal::append(&other, &feature).await,
        Err(feature::Error::Provider(clarification::Error::Limit))
    );
    assert!(
        clarification::Journal::current(&other)
            .await
            .unwrap()
            .is_none()
    );
    assert!(feature::Journal::current(&other).await.unwrap().is_none());
    // The provider reports a native prompt even when it also reports
    // background work. This can resume without a local launch command.
    first.sequence += 1;
    first.state = State::NativePending;
    first.binding = Some(planning::Binding {
        measurement: None,
        thread: clarification::ThreadId::try_from(
            "mcp:82f3adb5-10a2-4aa3-88dc-cfe364151c28".to_owned(),
        )
        .unwrap(),
        turn: clarification::TurnId("native-test".into()),
    });
    db.append(&first).await.unwrap();
    assert_eq!(
        db.history(project).await.unwrap().entries[0].status,
        Status::Waiting
    );
    assert_eq!(
        other.append(&plan(project)).await,
        Err(planning::Error::Limit)
    );
    assert_eq!(
        clarification::Journal::append(&other, &question).await,
        Err(clarification::Error::Limit)
    );
    first.sequence += 1;
    first.state = State::Failed;
    db.append(&first).await.unwrap();
    clarification::Journal::append(&other, &question)
        .await
        .unwrap();
    let second = plan(project);
    assert_eq!(db.append(&second).await, Err(planning::Error::Limit));
    question.revision += 1;
    question.phase = clarification::Phase::Waiting;
    clarification::Journal::append(&other, &question)
        .await
        .unwrap();
    db.append(&second).await.unwrap();
    question.revision += 1;
    question.phase = clarification::Phase::Sending;
    assert_eq!(
        clarification::Journal::append(&other, &question).await,
        Err(clarification::Error::Limit)
    );
    assert_eq!(
        clarification::Journal::current(&other)
            .await
            .unwrap()
            .unwrap()
            .phase,
        clarification::Phase::Waiting
    );
}

#[tokio::test]
async fn lost_clarification_ack_preserves_simulation_without_inventing_a_turn() {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let old: serde_json::Value = serde_json::from_str(include_str!("fixtures/m2-v4.json")).unwrap();
    let mut run: clarification::Run =
        serde_json::from_value(old["clarifications"].clone()).unwrap();
    let project = db
        .change_catalog(0, Change::Create("Fixture".into(), Some(run.project)))
        .await
        .unwrap()
        .projects[0]
        .id;
    run.revision = 1;
    run.phase = clarification::Phase::Launching;
    run.first = None;
    run.second = None;
    run.thread = None;
    run.answer_key = None;
    run.first_measurement = Some(axiom_engine::analytics::Measurement::prompt("è", true));
    clarification::Journal::append(&db, &run).await.unwrap();
    let report = db.analytics(project).await.unwrap();
    let row = &report.runs[0];
    assert_eq!(row.starts.len(), 1);
    assert_eq!(
        row.providers[0].provider,
        axiom_engine::analytics::Provider::Simulation
    );
    assert_eq!(row.providers[0].confirmed_turns, 0);
    assert_eq!(row.starts[0].prepared_prompt_bytes, Some(2));
    assert!(row.starts[0].binding.is_none());
}

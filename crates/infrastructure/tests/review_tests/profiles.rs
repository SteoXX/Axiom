use super::*;
use axiom_engine::{
    execution,
    profiles::{Change as AgentChange, Error as AgentError, Role as AgentRole, Slot, Tool},
    scheduler::{Blocked, Delegation, Requirements, TaskState},
    settings::Limit,
};

#[tokio::test]
async fn stale_or_forged_profiles_never_launch_and_restart_keeps_original_restrictions() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let other = SqliteJournal::open(dir.path()).await.unwrap();
    let b = scheduler::project(dir.path(), db, "Other").await;
    let old = db.settings(a.id).await.unwrap().effective().unwrap();
    let baseline = db.profiles(a.id).await.unwrap();
    let developer = baseline.selected(Slot::Worker);
    let catalog = db
        .change_profiles(a.id, 0, AgentChange::Duplicate(developer.id))
        .await
        .unwrap();
    let id = catalog.profiles.last().unwrap().id;
    let mut definition = developer.definition.clone();
    definition.name = "Restricted".into();
    definition.tools.remove(&Tool::Network);
    definition.mcp.push("issue-reader".into());
    definition.skills.push("tests".into());
    definition.files.push("src".into());
    definition.depth = 6;
    let save = AgentChange::Save(id, definition.clone());
    assert_eq!(
        other.change_profiles(a.id, 0, save.clone()).await,
        Err(AgentError::Stale)
    );
    other.change_profiles(a.id, 1, save).await.unwrap();
    db.change_profiles(a.id, 2, AgentChange::Select(Slot::Worker, id))
        .await
        .unwrap();
    assert_eq!(db.profiles(b.id).await.unwrap(), baseline);
    assert_eq!(
        db.change_profiles(b.id, 0, AgentChange::Select(Slot::Worker, id))
            .await,
        Err(AgentError::Missing)
    );
    assert_eq!(
        p.request(&a, request.clone(), Model::SolMedium, old).await,
        Err(Error::Stale)
    );
    let mut forged = db.settings(a.id).await.unwrap().effective().unwrap();
    forged
        .profiles
        .as_mut()
        .unwrap()
        .agents
        .get_mut(&Slot::Worker)
        .unwrap()
        .profile
        .definition = developer.definition.clone();
    assert_eq!(
        p.request(&a, request.clone(), Model::SolMedium, forged)
            .await,
        Err(Error::Stale)
    );
    assert_eq!(p.threads.launches.get(), 0);
    scheduler::set(db, a.id, Layer::Ceilings, &[(Limit::Depth, 1)]).await;
    let g = scheduler::graph(&p, &a, &request, &["src"]).await;
    let run = g.input.run;
    let saved = db.run_profiles(run).await.unwrap().unwrap();
    assert_eq!(saved.revision, 3);
    let worker = &saved.agents[&Slot::Worker];
    assert_eq!(worker.profile.definition, definition);
    assert_eq!(worker.profile.revision, 2);
    assert_eq!(worker.depth, 1);
    let reset = db
        .change_profiles(a.id, 3, AgentChange::Reset(id))
        .await
        .unwrap();
    assert_eq!(reset.selected(Slot::Worker).revision, 3);
    assert_eq!(
        reset.selected(Slot::Worker).definition,
        developer.definition
    );
    assert_eq!(reset.builtin(AgentRole::Developer), developer);
    other.close().await;
    p.journal.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(db.run_profiles(run).await.unwrap(), Some(saved));
    assert_eq!(db.profiles(a.id).await.unwrap(), reset);
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    assert_eq!(
        scheduler::view(&db, &g).await.tasks[0].state,
        TaskState::Queued(Some(Blocked::Permission))
    );
    assert!(db.reserve(&scheduler::provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn custom_worker_instructions_and_limits_follow_every_grant() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let mut definition = AgentRole::BackendDeveloper.definition();
    definition.instructions = "Add contract tests".into();
    definition.depth = 0;
    definition.budget = 1;
    definition.preferred = Some(Model::TerraHigh);
    let c = db
        .change_profiles(
            a.id,
            0,
            AgentChange::Create(AgentRole::BackendDeveloper, definition),
        )
        .await
        .unwrap();
    let id = c.profiles.last().unwrap().id;
    db.change_profiles(a.id, 1, AgentChange::Select(Slot::Worker, id))
        .await
        .unwrap();
    let g = scheduler::graph(&p, &a, &request, &["a", "b", "c"]).await;
    let first = &g.plan().unwrap().tasks[0];
    let requirements = Requirements {
        delegation: Delegation::Managed {
            depth: 1,
            descendants: 1,
        },
        ..Default::default()
    };
    db.enqueue(
        RequestId::new(),
        &g,
        [(first.id.clone(), requirements)].into(),
        false,
    )
    .await
    .unwrap();
    assert_eq!(
        scheduler::view(db, &g).await.tasks[0].state,
        TaskState::Queued(Some(Blocked::Depth))
    );
    let launch = db.reserve(&scheduler::provider()).await.unwrap().unwrap();
    let brief = execution::request(&launch.generation, &launch.task)
        .unwrap()
        .brief;
    assert!(brief.contains("Add contract tests"));
    assert_eq!(
        launch
            .generation
            .agent(Slot::Worker)
            .unwrap()
            .unwrap()
            .route(),
        Ok(axiom_engine::clarification::Profile::TerraHigh)
    );
    assert_eq!(
        scheduler::view(db, &g).await.tasks[2].state,
        TaskState::Queued(Some(Blocked::Attempts))
    );
    p.journal.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert!(db.reserve(&scheduler::provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn planner_checks_model_and_refuses_a_second_turn_even_after_a_reset() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let mut d = AgentRole::Architect.definition();
    d.preferred = Some(Model::SolHigh);
    d.fallback = Some(Model::SolMedium);
    d.budget = 1;
    let catalog = db
        .change_profiles(a.id, 0, AgentChange::Create(AgentRole::Architect, d))
        .await
        .unwrap();
    let id = catalog.profiles.last().unwrap().id;
    db.change_profiles(a.id, 1, AgentChange::Select(Slot::Planner, id))
        .await
        .unwrap();
    let settings = db.settings(a.id).await.unwrap().effective().unwrap();
    assert_eq!(
        p.request(&a, request.clone(), Model::SolMedium, settings.clone())
            .await,
        Err(Error::Provider(ProviderError::ModelUnavailable))
    );
    let g = p
        .request(&a, request, Model::SolHigh, settings)
        .await
        .unwrap();
    let t = task(&g, "src", &[]);
    let reviewed = propose(&p, &g, vec![t.clone()], &[]).await;
    let question = Question {
        question: "Apply to archived items?".into(),
        reason: "Storage".into(),
        choices: vec![],
        recommended: None,
    };
    let pending = edit(db, &reviewed, Edit::Ask(t.id, question))
        .await
        .unwrap();
    let ctx = pending.decision().unwrap().unwrap().context;
    decisions::answer(
        db,
        &ctx,
        Answer {
            choice: None,
            text: "Include".into(),
        },
    )
    .await
    .unwrap();
    db.change_profiles(a.id, 2, AgentChange::Reset(id))
        .await
        .unwrap();
    let answered = db.generation(ctx.run).await.unwrap().unwrap();
    assert_eq!(p.continue_after_answer(&answered).await, Err(Error::Limit));
    assert_eq!(db.generation(ctx.run).await.unwrap(), Some(answered));
    assert_eq!(p.threads.launches.get(), 1);
}

#[tokio::test]
async fn v18_approval_does_not_inherit_the_next_projects_profiles() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let (planner, project, req) = setup(dir.path()).await;
    let g = scheduler::graph(&planner, &project, &req, &["old"]).await;
    planner.journal.close().await;
    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::raw_sql(
        "DROP TABLE agent_profiles;
        UPDATE runs SET settings=json_remove(settings,'$.profiles');
        UPDATE planning SET state=json_remove(state,'$.workspace.settings.profiles');
        PRAGMA user_version=18;",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    let before: String =
        sqlx::query_scalar("SELECT state FROM planning ORDER BY sequence DESC LIMIT 1")
            .fetch_one(&mut conn)
            .await
            .unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let old = db.generation(g.input.run).await.unwrap().unwrap();
    assert!(old.agent(Slot::Planner).unwrap().is_none());
    assert_eq!(old.plan(), g.plan());
    let base = db.profiles(project.id).await.unwrap();
    db.change_profiles(
        project.id,
        0,
        AgentChange::Duplicate(base.selected(Slot::Planner).id),
    )
    .await
    .unwrap();
    assert_eq!(db.run_profiles(g.input.run).await.unwrap(), None);
    let after: String =
        sqlx::query_scalar("SELECT state FROM planning ORDER BY sequence DESC LIMIT 1")
            .fetch_one(&mut conn)
            .await
            .unwrap();
    assert_eq!(before, after);
    db.enqueue(RequestId::new(), &old, Default::default(), false)
        .await
        .unwrap();
    assert!(db.reserve(&scheduler::provider()).await.unwrap().is_some());
}

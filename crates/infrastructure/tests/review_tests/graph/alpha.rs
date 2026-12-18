//! An opt-in synthetic profile for the native desktop acceptance harness.
use super::*;
use axiom_engine::decisions::{Choice, Layout, Preview};

#[tokio::test]
#[ignore = "explicitly seeds the isolated alpha desktop profile"]
async fn seed_desktop_alpha() {
    let dir = PathBuf::from(std::env::var_os("AXIOM_ALPHA_FIXTURE").unwrap());
    assert!(dir.is_absolute() && dir.is_dir());
    assert!(
        dir.read_dir().unwrap().next().is_none(),
        "use an empty directory"
    );

    let (db, approved, _, _) = enqueue(&dir).await;
    let root = axiom_infrastructure::worktree_root(&dir).await.unwrap();
    let contract = reserve(&db, "contract").await;
    let worker = Threads::new(Some(CONTRACT), None);
    assert_eq!(
        drive(&db, &contract, &worker, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    let receipt = finish(&db, &contract, &worker).await;

    let backend = reserve(&db, "backend").await;
    let worker = Threads::new(Some(BACKEND), Some(candidate(&receipt)));
    assert_eq!(
        drive(&db, &backend, &worker, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    db.observe(backend.lease.operation, Observation::Unknown)
        .await
        .unwrap();

    let catalog = db.catalog().await.unwrap();
    let project = catalog.project(approved.input.project).unwrap();
    let settings = db.settings(project.id).await.unwrap().effective().unwrap();
    let planner = Planner {
        journal: db,
        threads: Fixture::default(),
    };
    let request = Request {
        request: RequestId::new(),
        run: RunId::new(),
        brief: "Add a date range filter to the activity feed".into(),
        criteria: vec!["The date range can be set using the keyboard".into()],
        conventions: "Keep display and data logic in separate modules".into(),
        repositories: vec![Scope {
            repository: project.repositories[0].id,
            read: vec![".".into()],
            write: vec![".".into()],
        }],
        impacts: BTreeSet::new(),
    };
    let started = planner
        .request(project, request, Model::SolHigh, settings)
        .await
        .unwrap();
    let mut tasks = fork_tasks(&started);
    for (task, title) in tasks.iter_mut().zip([
        "Define the filter contract",
        "Implement date range queries",
        "Build the date range controls",
        "Verify the complete filter",
    ]) {
        task.title = title.into();
        task.objective = format!("{title} for the activity feed.");
    }
    let affected = tasks[2].id.clone();
    let planned = propose(&planner, &started, tasks, &[]).await;
    let choice = |label: &str, consequence: &str, layout| Choice {
        label: label.into(),
        consequence: consequence.into(),
        preview: Some(Preview {
            layout,
            fields: vec!["Start date".into(), "End date".into()],
        }),
    };
    let pending = edit(
        &planner.journal,
        &planned,
        Edit::Ask(
            affected,
            Question {
                question: "How should the date fields be arranged?".into(),
                reason: "The query can proceed independently while the form layout is decided."
                    .into(),
                choices: vec![
                    choice(
                        "Side by side",
                        "Compare both dates in one row.",
                        Layout::Row,
                    ),
                    choice("Stacked", "Give each date its own line.", Layout::Stack),
                ],
                recommended: Some(1),
            },
        ),
    )
    .await
    .unwrap();
    let decisions = planner.journal.inbox(Some(project.id)).await.unwrap();
    assert_eq!(decisions, vec![pending.decision().unwrap().unwrap()]);
    println!("AXIOM_ALPHA_SCHEDULED {}", approved.input.run);
    println!("AXIOM_ALPHA_WAITING {}", pending.input.run);
    planner.journal.close().await;
    fs::write(
        dir.join(".axiom-alpha-fixture"),
        "synthetic alpha profile\n",
    )
    .unwrap();
}

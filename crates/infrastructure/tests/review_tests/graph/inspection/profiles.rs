//! Duplicate declarations in an embedded WebView module survive a real
//! Cargo build and test. Only worker and planner replies are synthetic.
use super::*;
use axiom_engine::checks::Coverage;
use axiom_engine::checks::{Kind as CheckKind, Selection, Stage as Gate};
use axiom_infrastructure::discovery::scan;

const SCRIPT: &str = "ui/smoke.js";

#[tokio::test]
async fn embedded_module_syntax_blocks_a_cargo_green_candidate() {
    let dir = tempfile::tempdir().unwrap();
    let (planner, project, mut request) = setup(dir.path()).await;
    let db = &planner.journal;
    let repo = &project.repositories[0];
    let mut reg = repo.registration.clone();
    let Target::Local(source) = &reg.target else {
        unreachable!()
    };
    fs::create_dir(source.join("ui")).unwrap();
    fs::create_dir(source.join("src")).unwrap();
    fs::write(
        source.join("Cargo.toml"),
        "[package]\nname='webview'\nversion='0.1.0'\nedition='2024'\n",
    )
    .unwrap();
    fs::write(
        source.join("Cargo.lock"),
        "version = 4\n[[package]]\nname='webview'\nversion='0.1.0'\n",
    )
    .unwrap();
    fs::write(
        source.join("src/lib.rs"),
        r#"pub const MODULE:&str = include_str!("../ui/smoke.js");
#[test] fn embedded() { assert!(!MODULE.is_empty()); }"#,
    )
    .unwrap();
    fs::write(source.join(SCRIPT), "const statusFilter = 1;").unwrap();
    git(source, &["add", "."]);
    git(source, &["commit", "-m", "embedded module"]);
    let start = std::time::Instant::now();
    let mut profile = scan(source, &false.into()).unwrap();
    let elapsed = start.elapsed();
    let mut order = vec![];
    for kind in [
        CheckKind::Compilation,
        CheckKind::Unit,
        CheckKind::StaticAnalysis,
    ] {
        let c = profile.checks.iter_mut().find(|c| c.kind == kind).unwrap();
        if c.command.starts_with("cargo ") {
            c.command.push_str(" --offline --locked");
        }
        c.approved = true;
        c.required = true;
        order.push(c.command.clone());
    }
    let paths = vec![SCRIPT.to_owned()];
    let selection = Selection {
        paths: &paths,
        ..Default::default()
    };
    let feedback = profile.select(Gate::Task, &selection);
    assert!(
        feedback
            .iter()
            .zip(&profile.checks)
            .any(|((selected, _), c)| *selected && c.command.contains("node --check"))
    );
    let targeted = feedback.iter().filter(|(yes, _)| *yes).count();
    let proposals = profile.checks.len();
    reg.checks = profile.commands();
    reg.profile = Some(profile);
    let project = db
        .change_catalog(2, Change::Update(project.id, repo.id, reg.clone()))
        .await
        .unwrap()
        .projects
        .remove(0);
    request.criteria = vec!["The desktop interaction still works".into()];
    let settings = db.settings(project.id).await.unwrap().effective().unwrap();
    let g = planner
        .request(&project, request, Model::SolHigh, settings)
        .await
        .unwrap();
    let mut task = task(&g, "ui", &[]);
    task.checks[0].command.clone_from(&order[0]);
    let g = propose(&planner, &g, vec![task], &[]).await;
    let plan = g.plan().unwrap();
    assert_eq!(plan.tasks.len(), 2);
    assert!(plan.supplemental(&plan.tasks[1].id));
    assert_eq!(plan.tasks[1].checks.len(), 2);
    let mut invalid = plan.tasks[1].checks.clone();
    invalid[1] = invalid[0].clone();
    assert!(!plan.matches_suite(&plan.tasks[1], &invalid));
    let run = g.input.run;
    db.enqueue_local(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let launch = db.reserve(&provider()).await.unwrap().unwrap();
    assert_eq!(
        db.change_catalog(3, Change::Update(project.id, repo.id, reg))
            .await,
        Err(axiom_engine::catalog::Error::Busy)
    );
    let mut threads = Threads::new(Some(SCRIPT), None);
    threads.value = "const statusFilter = 1;\nconst statusFilter = 2;";
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    assert_eq!(
        drive(db, &launch, &threads, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    threads.completed.set(true);
    let status = drive(db, &launch, &threads, Step::Inspect).await;
    let writer = db
        .worker_run(launch.lease.operation)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        status,
        Ok(Observation::Succeeded),
        "{:?}",
        writer.implementation
    );
    let control = db.reserve(&provider()).await.unwrap().unwrap();
    assert_eq!(
        drive(db, &control, &Threads::new(None, None), Step::Start(&root)).await,
        Ok(Observation::Failed)
    );
    let suite = db
        .integration(control.lease.operation)
        .await
        .unwrap()
        .unwrap()
        .suite
        .unwrap();
    assert_eq!(suite.vector[&repo.id].as_str(), candidate(&writer));
    assert_eq!(suite.evidence.len(), 2);
    assert_eq!(suite.evidence[0].exit, Some(0));
    assert!(
        suite.evidence[1].output.contains("SyntaxError"),
        "{:?}",
        suite.evidence
    );
    assert_ne!(suite.evidence[1].exit, Some(0));
    assert!(db.delivery_candidates(run).await.is_err());
    let reviewer = Reviewer::reporting("clean");
    assert!(db.start_review(run, &reviewer).await.is_err());
    assert_eq!(reviewer.starts.get(), 0);
    let reports = db.coverage(run).await.unwrap();
    let report = &reports[0];
    assert!(report.ui_gap && !report.stale);
    let node = report
        .rows
        .iter()
        .find(|r| r.check.kind == CheckKind::StaticAnalysis)
        .unwrap();
    assert!(node.feedback.0 && node.integrated.0);
    assert_eq!(node.status, Coverage::Failed);
    assert_eq!(node.results[0].sha.as_str(), candidate(&writer));
    assert!(node.results[0].criteria.is_empty());
    assert_eq!(
        db.coverage_inbox(Some(project.id)).await.unwrap(),
        [(project.id, run)]
    );
    let reopened = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(reopened.coverage(run).await.unwrap(), reports);
    assert!(reopened.delivery_candidates(run).await.is_err());
    let stats = db.analytics(project.id).await.unwrap().totals();
    assert_eq!((stats.checks_passed, stats.checks_failed), (2, 1));
    eprintln!(
        "WebView discovery {elapsed:?}, proposed {proposals}, targeted {targeted}, full 3, executed 3, passed 2, failed 1"
    );
}

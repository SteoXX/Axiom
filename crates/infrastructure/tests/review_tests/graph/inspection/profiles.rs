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
    assert_eq!(node.feedback.1, axiom_engine::checks::Reason::Regression);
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

#[tokio::test]
async fn approved_checks_are_reviewed_on_the_same_sha_and_cannot_survive_reapproval() {
    use axiom_engine::checks::{Availability, CheckId, Definition, Profile};
    let dir = tempfile::tempdir().unwrap();
    let (planner, project, mut request) = setup(dir.path()).await;
    request.criteria = vec!["The keyboard UI works".into()];
    let db = &planner.journal;
    let repo = &project.repositories[0];
    let mut reg = repo.registration.clone();
    let Target::Local(source) = &reg.target else {
        unreachable!()
    };
    git(source, &["commit", "--allow-empty", "-m", "base"]);
    let mut profile = Profile::default();
    for (name, command, kind) in [
        ("contract", CONTRACT_CHECK, CheckKind::Functional),
        ("slow", "git ls-files", CheckKind::Compilation),
        ("fast", "git status --short", CheckKind::Lint),
    ] {
        profile.checks.push(Definition {
            id: CheckId(name.into()),
            name: name.into(),
            origin: "operator".into(),
            command: command.into(),
            cwd: ".".into(),
            paths: vec!["contract".into()],
            prerequisites: vec![],
            platforms: vec![],
            kind,
            dependencies: vec![],
            timeout_secs: 5,
            approved: true,
            required: true,
            availability: Availability::Suggested,
        });
    }
    reg.checks = profile.commands();
    reg.profile = Some(profile);
    let project = db
        .change_catalog(2, Change::Update(project.id, repo.id, reg.clone()))
        .await
        .unwrap()
        .projects
        .remove(0);
    let settings = db.settings(project.id).await.unwrap().effective().unwrap();
    let g = planner
        .request(&project, request, Model::SolHigh, settings)
        .await
        .unwrap();
    let mut owner = task(&g, "contract", &[]);
    owner.checks[0].command = CONTRACT_CHECK.into();
    let approved = propose(&planner, &g, vec![owner], &[]).await;
    let run = approved.input.run;
    assert!(db.coverage(run).await.unwrap()[0].ui_gap);
    let mut missing = approved.clone();
    missing.workspace.as_mut().unwrap().registrations[0]
        .registration
        .profile
        .as_mut()
        .unwrap()
        .checks[1]
        .availability = Availability::Missing(vec!["tool".into()]);
    assert!(!missing.complete_profile());
    assert!(
        db.coverage(run).await.unwrap()[0]
            .rows
            .iter()
            .all(|r| r.status == Coverage::NotRun)
    );
    db.enqueue_local(RequestId::new(), &approved, Default::default(), false)
        .await
        .unwrap();
    let original = writer(dir.path(), db, VERSION, true).await;
    let control = db.reserve(&provider()).await.unwrap().unwrap();
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    assert_eq!(
        drive(db, &control, &Threads::new(None, None), Step::Start(&root)).await,
        Ok(Observation::Succeeded)
    );
    let suite = db
        .integration(control.lease.operation)
        .await
        .unwrap()
        .unwrap()
        .suite
        .unwrap();
    assert_eq!(suite.commands[0].command, "git status --short");
    assert_eq!(suite.evidence.len(), 2);
    let reports = db.coverage(run).await.unwrap();
    assert!(!reports[0].ui_gap);
    let rows = &reports[0].rows;
    assert_eq!(rows[0].results[0].criteria, [1]);
    assert!(rows.iter().all(|r| r.status == Coverage::Passed
        && r.results.len() == 1
        && r.results[0].sha.as_str() == candidate(&original)));
    assert_eq!(
        rows[2].results[0].duration_ms,
        suite.evidence[0].duration_ms
    );
    let clean = Reviewer::reporting("clean");
    db.start_review(run, &clean).await.unwrap().unwrap();
    assert!(db.inspect_review(run, &clean).await.unwrap().clear());
    assert!(db.delivery_candidates(run).await.is_ok());
    db.change_catalog(3, Change::Update(project.id, repo.id, reg))
        .await
        .unwrap();
    assert!(db.delivery_candidates(run).await.is_err());
    assert!(db.coverage(run).await.unwrap()[0].ui_gap);
    assert!(
        db.coverage(run).await.unwrap()[0]
            .rows
            .iter()
            .all(|r| r.status == Coverage::Stale)
    );
}

#[tokio::test]
async fn criterion_prerequisites_run_in_the_consuming_copy_for_writers_and_verifiers() {
    use axiom_engine::checks::{Availability, CheckId, Definition, Profile};
    for writer_owns_check in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (planner, project, mut request) = setup(dir.path()).await;
        if writer_owns_check {
            request
                .criteria
                .push("Preserve the other interaction".into());
        }
        let db = &planner.journal;
        let repository = &project.repositories[0];
        let mut reg = repository.registration.clone();
        let Target::Local(source) = &reg.target else {
            unreachable!()
        };
        git(source, &["commit", "--allow-empty", "-m", "base"]);
        let mut profile = Profile::default();
        for (name, cmd, deps) in [
            ("build", "git ls-files", vec![]),
            ("smoke", CONTRACT_CHECK, vec![CheckId("build".into())]),
        ] {
            profile.checks.push(Definition {
                id: CheckId(name.into()),
                name: name.into(),
                origin: "operator".into(),
                command: cmd.into(),
                cwd: ".".into(),
                paths: vec![],
                prerequisites: vec![],
                platforms: vec![],
                kind: CheckKind::Custom,
                dependencies: deps,
                timeout_secs: 5,
                approved: true,
                required: true,
                availability: Availability::Suggested,
            });
        }
        reg.checks = profile.commands();
        reg.profile = Some(profile);
        let project = db
            .change_catalog(2, Change::Update(project.id, repository.id, reg))
            .await
            .unwrap()
            .projects
            .remove(0);
        let settings = db.settings(project.id).await.unwrap().effective().unwrap();
        let g = planner
            .request(&project, request, Model::SolHigh, settings)
            .await
            .unwrap();
        let mut owner = task(&g, "contract", &[]);
        owner.checks[0].command = CONTRACT_CHECK.into();
        let tasks = if writer_owns_check {
            let mut second = owner.checks[0].clone();
            second.criterion = std::num::NonZeroU16::new(2).unwrap();
            owner.checks.push(second);
            vec![owner]
        } else {
            let mut verify = owner.clone();
            verify.id = "validation".to_owned().try_into().unwrap();
            verify.dependencies = vec![owner.id.clone()];
            verify.role = Role::Verifier;
            verify.scopes[0].write.clear();
            verify
                .capabilities
                .retain(|c| *c != axiom_engine::planning::Capability::Write);
            owner.checks[0].command = "git ls-files".into();
            vec![owner, verify]
        };
        let approved = propose(&planner, &g, tasks, &[]).await;
        let plan = approved.plan().unwrap();
        assert_eq!(plan.tasks.len(), 2);
        assert!(approved.complete_profile());
        let verifier = &plan.tasks[1];
        assert_eq!(verifier.checks.len(), if writer_owns_check { 3 } else { 2 });
        if writer_owns_check {
            let prompt = axiom_engine::execution::request(&approved, &plan.tasks[0]).unwrap();
            let expected = approved
                .input
                .criteria
                .iter()
                .enumerate()
                .map(|(index, text)| format!("Criterion {}: {text}", index + 1))
                .collect::<Vec<_>>()
                .join("\n");
            assert_eq!(prompt.criteria, expected);
        }
        assert!(plan.independent_control(&verifier.id, &verifier.checks[0]));
        assert!(!plan.independent_control(&verifier.id, &verifier.checks[1]));
        db.enqueue_local(RequestId::new(), &approved, Default::default(), false)
            .await
            .unwrap();
        writer(dir.path(), db, VERSION, true).await;
        let launch = db.reserve(&provider()).await.unwrap().unwrap();
        let root = axiom_infrastructure::worktree_root(dir.path())
            .await
            .unwrap();
        assert_eq!(
            drive(db, &launch, &Threads::new(None, None), Step::Start(&root)).await,
            Ok(Observation::Succeeded)
        );
        let suite = db
            .integration(launch.lease.operation)
            .await
            .unwrap()
            .unwrap()
            .suite
            .unwrap();
        assert_eq!(suite.evidence.len(), verifier.checks.len());
        assert_eq!(suite.evidence[0].directory, suite.evidence[1].directory);
        if writer_owns_check {
            let report = db.coverage(g.input.run).await.unwrap();
            assert_eq!(report[0].rows[1].results[0].criteria, [1, 2]);
            continue;
        }
        let clean = Reviewer::reporting("clean");
        db.start_review(g.input.run, &clean).await.unwrap().unwrap();
        assert!(
            db.inspect_review(g.input.run, &clean)
                .await
                .unwrap()
                .clear()
        );
    }
}

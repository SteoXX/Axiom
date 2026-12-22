//! Real registration, Git, subprocesses, admission and review journal. Only
//! worker edits and independent reviewer responses are scripted.
mod promotion;
use super::*;
use axiom_engine::defects::{Error as DefectError, Outcome, Probe, Report as Bug, Source};

async fn fixture(dir: &Path) -> (SqliteJournal, Probe, PathBuf) {
    let (planner, project, _) = setup(dir).await;
    let db = planner.journal;
    let repo = &project.repositories[0];
    let mut registration = repo.registration.clone();
    let Target::Local(source) = registration.target.clone() else {
        unreachable!()
    };
    fs::create_dir(source.join("contract")).unwrap();
    fs::write(source.join(CONTRACT), VERSION).unwrap();
    git(&source, &["add", "."]);
    git(&source, &["commit", "-m", "known good contract"]);
    let reference = git(&source, &["rev-parse", "HEAD"]);
    let regression = format!("git diff --exit-code -R {reference} -- contract/version");
    fs::write(source.join(CONTRACT), "old").unwrap();
    git(&source, &["add", "."]);
    git(&source, &["commit", "-m", "buggy contract"]);
    fs::write(source.join(CONTRACT), "dirty source").unwrap();
    registration.checks = vec![regression.clone(), CONTRACT_CHECK.into()];
    let repository = db
        .change_catalog(2, Change::Update(project.id, repo.id, registration))
        .await
        .unwrap()
        .projects
        .remove(0)
        .repositories
        .remove(0);
    let probe = Probe {
        project: project.id,
        repository,
        command: regression,
        source: Source::Reported {
            report: Box::new(Bug {
                scenario: "contract.version".into(),
                title: "Wrong contract".into(),
                description: "Version does not match".into(),
                severity: Severity::High,
                impact: "Incompatible clients".into(),
                steps: "Read the version".into(),
                expected: VERSION.into(),
                observed: "old".into(),
                environment: "local".into(),
                evidence: "fixture".into(),
            }),
            failure_line: "-old".into(),
        },
    };
    (db, probe, source)
}

#[tokio::test]
async fn reported_regression_reaches_review_on_the_candidate_only() {
    let dir = tempfile::Builder::new()
        .prefix("Axiom bug è ")
        .tempdir()
        .unwrap();
    let (db, probe, source) = fixture(dir.path()).await;
    let base = git(&source, &["rev-parse", "HEAD"]);
    let refs = git(&source, &["show-ref"]);
    let trees = git(&source, &["worktree", "list", "--porcelain"]);
    let row = db
        .reproduce_report(dir.path(), probe.clone())
        .await
        .unwrap();
    assert_eq!(row.outcome, Outcome::Confirmed, "{row:?}");
    assert_eq!(row.base.as_str(), base);
    assert_eq!(row.receipts.len(), 2);
    assert!(row.receipts.iter().all(|r| r.matches_failure("-old")));
    assert_eq!(refs, git(&source, &["show-ref"]));
    assert_eq!(trees, git(&source, &["worktree", "list", "--porcelain"]));
    let project = probe.project;
    let repo = probe.repository.id;
    for write in ["", ".", "../other"] {
        assert_eq!(
            db.repair_report(project, row.operation, write.into()).await,
            Err(DefectError::Invalid)
        );
    }
    let create = || db.repair_report(project, row.operation, CONTRACT.into());
    let (a, b) = tokio::join!(create(), create());
    assert_ne!(a.is_ok(), b.is_ok());
    let run = a.or(b).unwrap();
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(db.generations(project).await.unwrap().len(), 1);
    assert_eq!(db.observations(project).await.unwrap()[0].repair, Some(run));
    let g = db.generation(run).await.unwrap().unwrap();
    assert!(g.binding.is_none());
    assert_eq!(g.input.repositories[0].write, [CONTRACT]);
    let tasks = &g.plan().unwrap().tasks;
    assert_eq!(tasks[0].scopes[0].write, [CONTRACT]);
    assert!(tasks[1].scopes[0].write.is_empty());
    assert_eq!(tasks[1].dependencies, [tasks[0].id.clone()]);
    assert!(
        db.analytics(project)
            .await
            .unwrap()
            .totals()
            .providers
            .iter()
            .all(|p| p.reservations == 0)
    );
    assert_eq!(g.plan().unwrap().disposition, review::Disposition::Awaiting);
    assert!(
        db.enqueue_local(RequestId::new(), &g, Default::default(), true)
            .await
            .is_err()
    );
    let mut changed = g.plan().unwrap().tasks[1].clone();
    changed.checks.pop();
    assert!(edit(&db, &g, Edit::Replace(changed)).await.is_err());
    let g = edit(&db, &g, Edit::Approve).await.unwrap();
    assert!(
        db.enqueue(RequestId::new(), &g, Default::default(), true)
            .await
            .is_err()
    );
    db.enqueue_local(RequestId::new(), &g, Default::default(), true)
        .await
        .unwrap();
    let original = writer(dir.path(), &db, VERSION, true).await;
    let verify = reserve(&db, "verify").await;
    let threads = Threads::new(None, None);
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    assert_eq!(
        drive(&db, &verify, &threads, Step::Start(&root)).await,
        Ok(Observation::Succeeded)
    );
    let reviewer = Reviewer::reporting("clean");
    db.start_review(run, &reviewer).await.unwrap().unwrap();
    let reviewed = db.inspect_review(run, &reviewer).await.unwrap();
    assert!(reviewed.clear());
    let mut unlinked = reviewed.report.clone().unwrap();
    assert_eq!(unlinked.criteria[0].evidence, probe.command);
    unlinked.criteria[0].evidence = CONTRACT_CHECK.into();
    assert_eq!(
        reviewed.job.assess(unlinked),
        Err(feature::Error::InvalidInput)
    );
    let c = reviewed.candidate();
    assert_eq!(c.vector[&repo].as_str(), candidate(&original));
    assert_eq!(c.changes[&repo].base, row.base);
    assert!(c.changes[&repo].diff.contains("+filter-v1"));
    for command in [probe.command.as_str(), CONTRACT_CHECK] {
        assert!(c.checks.iter().any(|r| r.owner == verify.task.id
            && r.check.command == command
            && r.vector == c.vector
            && r.exit == 0));
    }
    assert_eq!(
        fs::read_to_string(source.join(CONTRACT)).unwrap(),
        "dirty source"
    );
}

#[tokio::test]
async fn reported_evidence_and_base_cannot_be_substituted() {
    let dir = tempfile::tempdir().unwrap();
    let (db, probe, source) = fixture(dir.path()).await;
    let project = probe.project;
    let mut wrong = probe.clone();
    if let Source::Reported { failure_line, .. } = &mut wrong.source {
        *failure_line = "old".into();
    }
    let row = db.reproduce_report(dir.path(), wrong).await.unwrap();
    assert_eq!(row.outcome, Outcome::NeedsEvidence);
    assert_eq!(row.receipts.len(), 1);
    assert_eq!(
        db.repair_report(project, row.operation, CONTRACT.into())
            .await,
        Err(DefectError::Denied)
    );
    assert!(db.generations(project).await.unwrap().is_empty());
    let row = db.reproduce_report(dir.path(), probe).await.unwrap();
    let run = db
        .repair_report(project, row.operation, CONTRACT.into())
        .await
        .unwrap();
    let g = db.generation(run).await.unwrap().unwrap();
    let g = edit(&db, &g, Edit::Approve).await.unwrap();
    git(&source, &["commit", "--allow-empty", "-m", "advance"]);
    assert_eq!(
        db.enqueue_local(RequestId::new(), &g, Default::default(), true)
            .await,
        Err(axiom_engine::scheduler::Error::Stale)
    );
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn reported_repair_requires_review_and_a_passing_wider_suite() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut probe, _) = fixture(dir.path()).await;
    let project = probe.project;
    let mut reg = probe.repository.registration.clone();
    reg.checks[1] = "git grep -l -F missing -- contract/version".into();
    probe.repository = db
        .change_catalog(3, Change::Update(project, probe.repository.id, reg))
        .await
        .unwrap()
        .projects
        .remove(0)
        .repositories
        .remove(0);
    let row = db.reproduce_report(dir.path(), probe).await.unwrap();
    let mut prefs = db.settings(project).await.unwrap();
    prefs.project.flags.insert(Flag::IndependentReview, false);
    let disabled = db
        .save_settings(project, prefs.revision, Layer::Project, prefs.project)
        .await
        .unwrap();
    assert_eq!(
        db.repair_report(project, row.operation, CONTRACT.into())
            .await,
        Err(DefectError::Denied)
    );
    assert!(db.generations(project).await.unwrap().is_empty());
    db.save_settings(
        project,
        disabled.revision,
        Layer::Project,
        Overrides::default(),
    )
    .await
    .unwrap();
    let run = db
        .repair_report(project, row.operation, CONTRACT.into())
        .await
        .unwrap();
    let g = db.generation(run).await.unwrap().unwrap();
    let g = edit(&db, &g, Edit::Approve).await.unwrap();
    db.enqueue_local(RequestId::new(), &g, Default::default(), true)
        .await
        .unwrap();
    writer(dir.path(), &db, VERSION, true).await;
    let verify = reserve(&db, "verify").await;
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    assert_ne!(
        drive(&db, &verify, &Threads::new(None, None), Step::Start(&root)).await,
        Ok(Observation::Succeeded)
    );
    let suite = db
        .integration(verify.lease.operation)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(suite.phase, Phase::Failed);
    let reviewer = Reviewer::reporting("clean");
    assert!(db.start_review(run, &reviewer).await.is_err());
    assert_eq!(reviewer.starts.get(), 0);
    assert!(db.delivery_candidates(run).await.is_err());
}

#[tokio::test]
async fn reported_passing_check_and_inconsistent_second_result_request_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut probe, source) = fixture(dir.path()).await;
    let row = db
        .reproduce_report(dir.path(), probe.clone())
        .await
        .unwrap();
    let mut receipts = row.receipts;
    receipts[1].output = "unrelated".to_owned();
    assert_eq!(probe.classify_report(&receipts).0, Outcome::NeedsEvidence);
    fs::write(source.join(CONTRACT), VERSION).unwrap();
    git(&source, &["commit", "-am", "fix in original"]);
    assert_eq!(
        db.repair_report(probe.project, row.operation, CONTRACT.into())
            .await,
        Err(DefectError::Stale)
    );
    let passed = db
        .reproduce_report(dir.path(), probe.clone())
        .await
        .unwrap();
    assert_eq!(passed.outcome, Outcome::NeedsEvidence);
    assert_eq!(passed.receipts[0].exit, Some(0));
    assert!(passed.defect.is_none());
    probe.source = Source::Journey;
    assert_eq!(
        db.reproduce_report(dir.path(), probe).await,
        Err(DefectError::Invalid)
    );
}

#[tokio::test]
async fn reported_manual_capture_without_a_test_is_never_actionable() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut probe, _) = fixture(dir.path()).await;
    probe.command.clear();
    if let Source::Reported { failure_line, .. } = &mut probe.source {
        failure_line.clear();
    }
    let project = probe.project;
    let row = db.reproduce_report(dir.path(), probe).await.unwrap();
    assert_eq!(row.outcome, Outcome::NeedsEvidence);
    assert!(row.receipts.is_empty() && row.pending.is_none() && row.defect.is_none());
    assert_eq!(db.observations(project).await.unwrap(), vec![row.clone()]);
    assert_eq!(
        db.repair_report(project, row.operation, CONTRACT.into())
            .await,
        Err(DefectError::Denied)
    );
}

#[tokio::test]
async fn reported_output_assertion_rejects_a_false_green_and_checks_the_same_command() {
    for (value, success) in [("still wrong", false), (VERSION, true)] {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut probe, _) = fixture(dir.path()).await;
        let project = probe.project;
        let mut reg = probe.repository.registration.clone();
        probe.command = "git show HEAD:contract/version".into();
        reg.checks[0] = probe.command.clone();
        probe.repository = db
            .change_catalog(3, Change::Update(project, probe.repository.id, reg))
            .await
            .unwrap()
            .projects
            .remove(0)
            .repositories
            .remove(0);
        if let Source::Reported { failure_line, .. } = &mut probe.source {
            failure_line.clear();
        }
        let row = db
            .reproduce_report(dir.path(), probe.clone())
            .await
            .unwrap();
        assert_eq!(row.outcome, Outcome::Confirmed);
        assert!(
            row.receipts
                .iter()
                .all(|r| r.exit == Some(0) && r.output == "old")
        );
        let run = db
            .repair_report(project, row.operation, CONTRACT.into())
            .await
            .unwrap();
        let g = db.generation(run).await.unwrap().unwrap();
        let assertion = &g.plan().unwrap().assertions[&probe.command];
        assert!(!assertion.accepts("old"));
        let g = edit(&db, &g, Edit::Approve).await.unwrap();
        db.enqueue_local(RequestId::new(), &g, Default::default(), true)
            .await
            .unwrap();
        writer(dir.path(), &db, value, true).await;
        let verify = reserve(&db, "verify").await;
        let root = axiom_infrastructure::worktree_root(dir.path())
            .await
            .unwrap();
        let result = drive(&db, &verify, &Threads::new(None, None), Step::Start(&root)).await;
        assert_eq!(result == Ok(Observation::Succeeded), success);
        let suite = db
            .integration(verify.lease.operation)
            .await
            .unwrap()
            .unwrap()
            .suite
            .unwrap();
        assert_eq!(suite.commands[0].command, probe.command);
        assert_eq!(suite.evidence[0].exit, Some(0));
        assert_eq!(suite.evidence[0].output, value);
        assert_eq!(suite.evidence.len(), 2);
        assert_eq!(suite.verdicts, vec![success, success]);
        assert_eq!(suite.passed(), success);
        if !success {
            assert!(
                db.start_review(run, &Reviewer::reporting("clean"))
                    .await
                    .is_err()
            );
        }
    }
}

#[tokio::test]
async fn reported_newer_inconclusive_evidence_retires_earlier_authority() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut probe, _) = fixture(dir.path()).await;
    let row = db
        .reproduce_report(dir.path(), probe.clone())
        .await
        .unwrap();
    assert_eq!(row.outcome, Outcome::Confirmed);
    if let Source::Reported { failure_line, .. } = &mut probe.source {
        *failure_line = "unconfirmed".to_owned();
    }
    let project = probe.project;
    let newer = db.reproduce_report(dir.path(), probe).await.unwrap();
    assert_eq!(newer.outcome, Outcome::NeedsEvidence);
    let request = axiom_engine::defects::Promotion {
        project,
        operations: vec![row.operation],
        write: CONTRACT.into(),
        automatic: true,
        impact: axiom_engine::defects::Impact::Routine,
    };
    assert_eq!(db.promote(&request).await, Err(DefectError::Stale));
    assert!(db.generations(project).await.unwrap().is_empty());
}

#[tokio::test]
async fn retained_failure_line_on_exit_zero_allows_authorized_correction() {
    use axiom_engine::analytics::Input;
    use axiom_infrastructure::verification::Failure;

    let dir = tempfile::tempdir().unwrap();
    let (db, mut probe, source) = fixture(dir.path()).await;
    fs::write(
        source.join("verify.py"),
        r#"from pathlib import Path
value = Path('contract/version').read_text()
if value != 'filter-v1':
    print('-old')
raise SystemExit(int(value == 'old'))
"#,
    )
    .unwrap();
    git(&source, &["add", "verify.py"]);
    git(&source, &["commit", "-m", "Register diagnostic"]);
    let python = if cfg!(windows) { "python" } else { "python3" };
    probe.command = format!("{python} -B verify.py");
    let mut reg = probe.repository.registration.clone();
    reg.checks[0] = probe.command.clone();
    probe.repository = db
        .change_catalog(3, Change::Update(probe.project, probe.repository.id, reg))
        .await
        .unwrap()
        .projects
        .remove(0)
        .repositories
        .remove(0);
    let row = db
        .reproduce_report(dir.path(), probe.clone())
        .await
        .unwrap();
    assert_eq!(row.outcome, Outcome::Confirmed);
    let mut receipts = row.receipts;
    receipts[0].exit = Some(0);
    assert_eq!(probe.classify_report(&receipts).0, Outcome::NeedsEvidence);

    let run = db
        .repair_report(probe.project, row.operation, CONTRACT.into())
        .await
        .unwrap();
    let generation = db.generation(run).await.unwrap().unwrap();
    let approved = edit(&db, &generation, Edit::Approve).await.unwrap();
    db.enqueue_local(RequestId::new(), &approved, Default::default(), true)
        .await
        .unwrap();
    let first = writer(dir.path(), &db, "filter-v1-preview", true).await;
    let check = reserve(&db, "verify").await;
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    assert_eq!(
        drive(&db, &check, &Threads::new(None, None), Step::Start(&root)).await,
        Ok(Observation::Failed)
    );
    let state = db.verification(run).await.unwrap().unwrap();
    assert_eq!(state.failure, Some(Failure::Functional));
    assert!(state.can_authorize);
    assert!(db.delivery_candidates(run).await.is_err());
    let command = RequestId::new();
    let owner = db
        .clone()
        .with_input(command, Input::RecoverVerification, false)
        .with_feature_automation(run, command);
    assert_eq!(
        owner
            .correct_verification(state.receipt().unwrap(), true)
            .await,
        Ok(true)
    );
    assert_eq!(db.repair_budget(run).await.unwrap().cycles, 1);
    let next = writer(dir.path(), &db, VERSION, true).await;
    assert_eq!(next.base, candidate(&first));
    let retry = db.reserve(&provider()).await.unwrap().unwrap();
    assert_eq!(retry.task.checks, check.task.checks);
    assert_eq!(
        drive(&db, &retry, &Threads::new(None, None), Step::Start(&root)).await,
        Ok(Observation::Succeeded)
    );
}

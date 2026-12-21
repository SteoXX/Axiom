//! Exercise the real check and approval path with a disposable shipping module.
//! Only worker edits and reviewer responses are scripted.
mod recovery;
use super::*;
use axiom_engine::{
    defects::{Observation as Finding, Promotion},
    ids::OperationId,
    settings::Limit,
};

const FILE: &str = "src/shipping.py";
const ORIGINAL: &str =
    "def fee(total, member=False, pickup=False):\n    return 0 if total > 50 else 5\n";
const FIX: &str =
    "def fee(total, member=False, pickup=False):\n    return 0 if member or total >= 50 else 5\n";
const REGRESSION: &str =
    "def fee(total, member=False, pickup=False):\n    return 0 if member or total == 50 else 5\n";

const CHECKS: &str = r#"
from src.shipping import fee
import json
import sys

case = sys.argv[1]
total, member, expected = {
    "threshold": (50, False, 0),
    "premium": (20, True, 0),
    "standard": (49, False, 5),
    "invalid": (50, False, 0),
    "suite": (51, False, 0),
    "pickup": (10, False, 0),
}[case]
observed = fee(total, member, case == "pickup")
if observed == expected:
    sys.exit(0)
if case == "invalid":
    print("AXIOM_JOURNEY {}")
else:
    print("AXIOM_JOURNEY", json.dumps(dict(
        scenario="shipping." + case, title="Unexpected shipping fee for " + case,
        description="Shipping differs from the quoted rate.",
        severity="High" if case == "threshold" else "Medium",
        impact="Overcharge at checkout", steps=f"Checkout at {total}, member={member}",
        expected=f"{case} costs {expected}", observed=f"{case} costs {observed}",
        environment="Synthetic cart", evidence=f"total={total}, shipping={observed}",
    )))
sys.exit(1)
"#;

async fn shipping(dir: &Path) -> (SqliteJournal, Probe) {
    let (planner, project, _) = setup(dir).await;
    let db = planner.journal;
    let repo = &project.repositories[0];
    let mut reg = repo.registration.clone();
    let Target::Local(source) = &reg.target else {
        unreachable!()
    };
    fs::create_dir(source.join("src")).unwrap();
    fs::write(source.join(FILE), ORIGINAL).unwrap();
    fs::write(source.join("checks.py"), CHECKS).unwrap();
    git(source, &["add", "."]);
    git(source, &["commit", "-m", "seed shipping defects"]);
    let python = if cfg!(windows) { "python" } else { "python3" };
    // A ground-truth check outside the registered scan measures a blind spot.
    let missed = std::process::Command::new(python)
        .current_dir(source)
        .args(["-B", "checks.py", "pickup"])
        .output()
        .unwrap();
    assert_eq!(missed.status.code(), Some(1));
    assert!(
        String::from_utf8(missed.stdout)
            .unwrap()
            .contains("shipping.pickup")
    );
    reg.checks = ["threshold", "premium", "standard", "invalid", "suite"]
        .map(|case| format!("{python} -B checks.py {case}"))
        .into();
    let repository = db
        .change_catalog(2, Change::Update(project.id, repo.id, reg))
        .await
        .unwrap()
        .projects
        .remove(0)
        .repositories
        .remove(0);
    (
        db,
        Probe {
            project: project.id,
            repository,
            command: String::new(),
            source: Source::Journey,
        },
    )
}

async fn scan(db: &SqliteJournal, dir: &Path, probe: &Probe, index: usize) -> Finding {
    let mut check = probe.clone();
    check
        .command
        .clone_from(&probe.repository.registration.checks[index]);
    db.probe(dir, check, axiom_engine::journeys::classify)
        .await
        .unwrap()
}

fn request(probe: &Probe, operations: &[OperationId], automatic: bool) -> Promotion {
    Promotion {
        project: probe.project,
        operations: operations.to_vec(),
        write: FILE.into(),
        automatic,
        impact: axiom_engine::defects::Impact::Routine,
    }
}

struct ShippingReview(Reviewer);

impl ReviewThreads for ShippingReview {
    fn review_route(&self, job: &Job) -> Option<axiom_engine::clarification::Profile> {
        self.0.review_route(job)
    }
    async fn preflight(&self, job: &Job) -> Result<Provider, ProviderError> {
        let prompt = job.prompt().unwrap();
        assert!(prompt.contains("checks.py threshold") && prompt.contains("checks.py premium"));
        assert!(
            prompt.contains("checks.py suite")
                && prompt.contains("+    return 0 if member or total >= 50")
        );
        Ok(provider())
    }
    async fn launch(&self, job: &Job, p: &Provider) -> Result<Binding, feature::LaunchError> {
        self.0.launch(job, p).await
    }
    async fn inspect(
        &self,
        job: &Job,
        saved: Option<&Binding>,
    ) -> Result<(Binding, ReviewResult), ProviderError> {
        let c = &job.packet.candidate;
        let binding = self.0.binding(job);
        assert_eq!(saved, Some(&binding));
        let criteria: Vec<_> = c
            .input
            .criteria
            .iter()
            .enumerate()
            .map(|(i, criterion)| {
                let number = u16::try_from(i + 1).unwrap();
                let case = if criterion.contains("pickup") {
                    "pickup"
                } else if criterion.contains("threshold") {
                    "threshold"
                } else {
                    "premium"
                };
                let receipt = c
                    .checks
                    .iter()
                    .find(|r| {
                        r.check.criterion.get() == number
                            && r.check.command.ends_with(case)
                            && r.exit == 0
                            && r.vector == c.vector
                    })
                    .unwrap();
                Decision {
                    criterion: number,
                    met: true,
                    evidence: receipt.check.command.clone(),
                }
            })
            .collect();
        let report = Report {
            coverage: coverage(job),
            vector: c.vector.clone(),
            criteria,
            findings: vec![],
            resolutions: vec![],
        };
        let mut swapped = report.clone();
        let [first, second, ..] = swapped.criteria.as_mut_slice() else {
            panic!("The fixture selects two regressions");
        };
        std::mem::swap(&mut first.evidence, &mut second.evidence);
        assert_eq!(job.assess(swapped), Err(feature::Error::InvalidInput));
        Ok((binding, ReviewResult::Completed(report)))
    }
}

#[tokio::test]
async fn promotion_recovers_one_worker_for_two_defects_and_reviews_the_exact_commit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let (db, probe) = shipping(path).await;
    let first = scan(&db, path, &probe, 0).await;
    let premium = scan(&db, path, &probe, 1).await;
    let standard = scan(&db, path, &probe, 2).await;
    let invalid = scan(&db, path, &probe, 3).await;
    let latest = scan(&db, path, &probe, 0).await;
    for row in [&first, &premium, &latest] {
        assert_eq!(row.outcome, Outcome::Confirmed);
        assert_eq!(row.receipts.len(), 2);
        assert!(row.defect.is_some());
    }
    assert_eq!(first.defect, latest.defect);
    assert_ne!(first.defect, premium.defect);
    assert_eq!(standard.outcome, Outcome::Passed);
    assert_eq!(invalid.outcome, Outcome::Inconclusive);
    assert!(standard.defect.is_none() && invalid.defect.is_none());
    for unusable in [
        standard.operation,
        invalid.operation,
        first.operation,
        latest.operation,
    ] {
        let invalid_batch = request(&probe, &[latest.operation, unusable], true);
        assert!(db.promote(&invalid_batch).await.is_err());
    }
    // The first link in this batch is still current. The older second
    // request must roll it back with the plan and all its frozen settings.
    let stale = request(&probe, &[premium.operation, first.operation], true);
    assert_eq!(db.promote(&stale).await, Err(DefectError::Stale));
    assert!(db.generations(probe.project).await.unwrap().is_empty());
    let selection = request(&probe, &[latest.operation, premium.operation], true);
    let g = db.promote(&selection).await.unwrap();
    let run = g.input.run;
    assert_eq!(g.input.criteria.len(), 2);
    assert_eq!(
        g.plan().unwrap().disposition,
        review::Disposition::Automatic
    );
    assert_eq!(g.input.repositories[0].write, [FILE]);
    assert!(db.schedule(run, &provider()).await.unwrap().is_none());
    db.enqueue_local(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let launch = reserve(&db, "repair").await;
    assert_eq!(
        db.repair_state(run, latest.operation).await.unwrap(),
        axiom_engine::defects::RepairState::Reconcile(launch.lease.operation)
    );
    let mut worker = Threads::new(Some(FILE), None);
    worker.value = FIX;
    let root = axiom_infrastructure::worktree_root(path).await.unwrap();
    assert_eq!(
        drive(&db, &launch, &worker, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    db.close().await;
    let db = SqliteJournal::open(path).await.unwrap();
    let after = scan(&db, path, &probe, 1).await;
    assert_eq!(after.defect, premium.defect);
    assert!(
        db.promote(&request(&probe, &[after.operation], true))
            .await
            .is_err()
    );
    assert!(db.promote(&selection).await.is_err());
    let rows = db.observations(probe.project).await.unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(rows.iter().map(|r| r.receipts.len()).sum::<usize>(), 10);
    assert_eq!(rows.iter().filter(|r| r.repair == Some(run)).count(), 4);
    assert_eq!(db.generations(probe.project).await.unwrap().len(), 1);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    let active = db.active().await.unwrap();
    let [saved] = active.as_slice() else {
        panic!("expected exactly one worker")
    };
    assert_eq!(saved.lease.operation, launch.lease.operation);
    assert!(!saved.may_start());
    let original = finish(&db, saved, &worker).await;
    assert_eq!(worker.starts.get(), 1);
    let verify = reserve(&db, "verify").await;
    assert_eq!(
        drive(&db, &verify, &Threads::new(None, None), Step::Start(&root)).await,
        Ok(Observation::Succeeded)
    );
    let reviewer = ShippingReview(Reviewer::reporting("clean"));
    db.start_review(run, &reviewer).await.unwrap().unwrap();
    let reviewed = db.inspect_review(run, &reviewer).await.unwrap();
    assert_eq!(reviewer.0.starts.get(), 1);
    assert!(reviewed.clear());
    let c = reviewed.candidate();
    let repo = probe.repository.id;
    use axiom_engine::defects::RepairState;
    assert_eq!(
        db.repair_state(run, after.operation).await.unwrap(),
        RepairState::Historical
    );
    assert_eq!(
        db.repair_state(run, selection.operations[0]).await.unwrap(),
        RepairState::Verified(c.vector[&repo].clone())
    );
    assert_eq!(c.vector[&repo].as_str(), candidate(&original));
    assert_eq!(c.changes[&repo].base, first.base);
    assert_eq!(c.changes[&repo].owners.keys().collect::<Vec<_>>(), [FILE]);
    for cmd in &probe.repository.registration.checks {
        assert!(c.checks.iter().any(|r| r.owner == verify.task.id
            && r.check.command == *cmd
            && r.vector == c.vector
            && r.exit == 0));
    }
}

#[tokio::test]
async fn promotion_respects_policy_scope_and_manual_selection() {
    let dir = tempfile::tempdir().unwrap();
    let (db, probe) = shipping(dir.path()).await;
    let threshold = scan(&db, dir.path(), &probe, 0).await;
    let premium = scan(&db, dir.path(), &probe, 1).await;
    let mut selection = request(&probe, &[threshold.operation], true);
    use axiom_engine::defects::Impact;
    for impact in [
        Impact::Uncertain,
        Impact::SharedContract,
        Impact::ConsequentialData,
        Impact::Both,
    ] {
        assert!(
            db.promote(&Promotion {
                impact,
                ..selection.clone()
            })
            .await
            .is_err()
        );
    }
    for write in [".", "../outside", "checks.py"] {
        let bad = Promotion {
            write: write.into(),
            ..selection.clone()
        };
        assert!(db.promote(&bad).await.is_err());
    }
    let project = probe.project;
    let mut revision = db.settings(project).await.unwrap().revision;
    for key in [Limit::Attempts, Limit::RepairCycles] {
        let mut settings = Overrides::default();
        settings.limits.insert(key, 0);
        revision = db
            .save_settings(project, revision, Layer::Project, settings)
            .await
            .unwrap()
            .revision;
        assert!(db.promote(&selection).await.is_err());
    }
    let mut no_review = Overrides::default();
    no_review.flags.insert(Flag::IndependentReview, false);
    revision = db
        .save_settings(project, revision, Layer::Project, no_review)
        .await
        .unwrap()
        .revision;
    assert_eq!(db.promote(&selection).await, Err(DefectError::Denied));
    let supervised = Overrides {
        autonomy: Some(decisions::Autonomy::Supervised),
        ..Overrides::default()
    };
    db.save_settings(project, revision, Layer::Project, supervised)
        .await
        .unwrap();
    assert!(db.promote(&selection).await.is_err());
    assert!(db.generations(project).await.unwrap().is_empty());
    selection.automatic = false;
    let g = db.promote(&selection).await.unwrap();
    assert_eq!(g.plan().unwrap().disposition, review::Disposition::Awaiting);
    assert_eq!(g.input.criteria.len(), 1);
    assert!(
        db.observation(project, premium.operation)
            .await
            .unwrap()
            .repair
            .is_none()
    );
    assert!(
        db.enqueue_local(RequestId::new(), &g, Default::default(), true)
            .await
            .is_err()
    );
    let g = edit(&db, &g, Edit::Approve).await.unwrap();
    db.enqueue_local(RequestId::new(), &g, Default::default(), true)
        .await
        .unwrap();
    let launch = reserve(&db, "repair").await;
    let mut worker = Threads::new(Some(FILE), None);
    worker.value = REGRESSION;
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    assert_eq!(
        drive(&db, &launch, &worker, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    finish(&db, &launch, &worker).await;
    let verify = reserve(&db, "verify").await;
    assert_ne!(
        drive(&db, &verify, &Threads::new(None, None), Step::Start(&root)).await,
        Ok(Observation::Succeeded)
    );
    let integration = db
        .integration(verify.lease.operation)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(integration.phase, Phase::Failed);
    let suite = integration.suite.unwrap();
    assert!(suite.commands.last().unwrap().command.ends_with(" suite"));
    assert_eq!(suite.evidence.last().unwrap().exit, Some(1));
    assert!(
        suite
            .evidence
            .last()
            .unwrap()
            .output
            .contains("shipping.suite")
    );
    assert!(
        db.start_review(g.input.run, &ShippingReview(Reviewer::reporting("clean")))
            .await
            .is_err()
    );
    assert!(db.delivery_candidates(g.input.run).await.is_err());
}

#[tokio::test]
async fn promotion_rejects_an_automatic_worker_that_also_edits_the_check() {
    let dir = tempfile::tempdir().unwrap();
    let (db, probe) = shipping(dir.path()).await;
    let threshold = scan(&db, dir.path(), &probe, 0).await;
    let selection = request(&probe, &[threshold.operation], true);
    let g = db.promote(&selection).await.unwrap();
    db.enqueue_local(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let launch = reserve(&db, "repair").await;
    let mut worker = Threads::new(Some(FILE), None);
    worker.value = FIX;
    worker.remove = Some("checks.py");
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    assert_eq!(
        drive(&db, &launch, &worker, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    worker.completed.set(true);
    assert_eq!(
        drive(&db, &launch, &worker, Step::Inspect).await,
        Ok(Observation::Failed)
    );
    let run = db
        .worker_run(launch.lease.operation)
        .await
        .unwrap()
        .unwrap();
    assert!(run.implementation.unwrap().evidence.is_none());
    assert_eq!(
        fs::read_to_string(run.repository.join("checks.py"))
            .unwrap()
            .replace("\r\n", "\n"),
        CHECKS
    );
    assert!(db.delivery_candidates(g.input.run).await.is_err());
}

#[tokio::test]
async fn promotion_loses_consent_when_queued_settings_change_even_temporarily() {
    let dir = tempfile::tempdir().unwrap();
    let (db, probe) = shipping(dir.path()).await;
    let threshold = scan(&db, dir.path(), &probe, 0).await;
    let selection = request(&probe, &[threshold.operation], true);
    let g = db.promote(&selection).await.unwrap();
    let run = g.input.run;
    let original = db.review_limits(run).await.unwrap();
    db.enqueue_local(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    use axiom_engine::defects::RepairState;
    assert_eq!(
        db.repair_state(run, threshold.operation).await.unwrap(),
        RepairState::Queued
    );
    let mut revision = db.settings(probe.project).await.unwrap().revision;
    let mut off = Overrides::default();
    off.limits.insert(Limit::RepairCycles, 0);
    for overrides in [off, Overrides::default()] {
        revision = db
            .save_settings(probe.project, revision, Layer::Project, overrides)
            .await
            .unwrap()
            .revision;
        assert_eq!(
            db.repair_state(run, threshold.operation).await.unwrap(),
            RepairState::NeedsAction
        );
        assert_ne!(db.review_limits(run).await.unwrap(), original);
        assert!(db.reserve(&provider()).await.unwrap().is_none());
    }
}

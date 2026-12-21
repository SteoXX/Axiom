//! Real local repositories, workers and journal. GitHub is scripted in memory.
use super::*;
use axiom_engine::{
    decisions::Autonomy,
    delivery::{
        self,
        publication::{Block, Ci, Destination, Effect, Pull, PullState, Remote},
    },
    feature::Error,
};
use axiom_infrastructure::publication::{Publisher, Release, State};
use std::{cell::RefCell, num::NonZeroU64};

const PR: NonZeroU64 = NonZeroU64::MIN;

fn github(release: &Release) -> delivery::Target {
    delivery::Target::parse(
        &format!("example/repo-{}", release.repository),
        &release.base_branch,
        "Add filters",
    )
    .unwrap()
}

struct Forge<'a> {
    profile: &'a Path,
    remote: RefCell<Remote>,
    reads: Cell<usize>,
    simultaneous_reads: Option<tokio::sync::Barrier>,
    effects: RefCell<Vec<Effect>>,
    unavailable: bool,
    lose_receipt: bool,
    revoke_during_read: bool,
    delayed: RefCell<Option<Remote>>,
}

impl<'a> Forge<'a> {
    fn new(profile: &'a Path, release: &Release) -> Self {
        Self {
            profile,
            remote: RefCell::new(Remote {
                base: release.base.clone(),
                branch: None,
                pull: None,
                permitted: true,
                ci: Ci::Unavailable,
                rules_pass: false,
            }),
            reads: Cell::new(0),
            simultaneous_reads: None,
            effects: RefCell::new(vec![]),
            unavailable: false,
            lose_receipt: false,
            revoke_during_read: false,
            delayed: RefCell::new(None),
        }
    }
}

impl<'a> Publisher<axiom_infrastructure::publication::Grant<'a>> for Forge<'_> {
    async fn observe(&self, root: &Path, dest: &Destination) -> Result<Remote, Error> {
        self.reads.set(self.reads.get() + 1);
        if self.unavailable {
            return Err(Error::Uncertain);
        }
        assert_eq!(git(root, &["rev-parse", "HEAD"]), dest.base.as_str());
        let snapshot = self.remote.borrow().clone();
        if self.reads.get() <= 2
            && let Some(barrier) = &self.simultaneous_reads
        {
            tokio::time::timeout(std::time::Duration::from_secs(30), barrier.wait())
                .await
                .unwrap();
        }
        Ok(snapshot)
    }

    async fn apply(
        &self,
        grant: axiom_infrastructure::publication::Grant<'_>,
    ) -> Result<(), Error> {
        let dest = grant.destination();
        let before = grant.before().clone();
        let effect = grant.effect();
        // The intent must already be visible to another writer before dispatch.
        let other = SqliteJournal::open(self.profile).await.unwrap();
        let intent = other
            .publications(dest.run)
            .await
            .unwrap()
            .into_iter()
            .find(|row| row.destination == *dest)
            .unwrap();
        assert_eq!(intent.state, State::Pending(effect));
        assert!(intent.authorized);
        let readback = other
            .refresh_publication(
                dest.run,
                dest.repository,
                RequestId::new(),
                Some(intent.revision),
                self,
            )
            .await
            .unwrap();
        assert_eq!(
            readback, intent,
            "another window cannot supersede the pending grant"
        );
        grant
            .dispatch(
                async {
                    if self.revoke_during_read && effect == Effect::Merge {
                        // Simulate a delayed GitHub read. A second window can
                        // persist a revocation while the adapter is awaiting it.
                        let project = other.catalog().await.unwrap().projects[0].id;
                        let mut prefs = other.settings(project).await.unwrap();
                        assert_eq!(
                            prefs.project.flags.insert(Flag::AutomaticMerge, false),
                            Some(true)
                        );
                        other
                            .save_settings(project, prefs.revision, Layer::Project, prefs.project)
                            .await
                            .unwrap();
                    }
                    other.close().await;
                    Ok(self.remote.borrow().clone())
                },
                async {
                    assert_eq!(*self.remote.borrow(), before);
                    self.effects.borrow_mut().push(effect);
                    let mut after = before.clone();
                    match effect {
                        Effect::Push => {
                            assert!(before.branch.is_none());
                            after.branch = Some(dest.head.clone());
                        }
                        Effect::Create => {
                            assert_eq!(before.branch.as_ref(), Some(&dest.head));
                            assert!(before.pull.is_none());
                            assert_eq!(before.ci, Ci::Passed);
                            after.pull = Some(Pull {
                                number: PR,
                                head: dest.head.clone(),
                                state: PullState::Open,
                            });
                            after.rules_pass = true;
                        }
                        Effect::Merge => {
                            assert_eq!(intent.pr, Some(PR));
                            assert!(before.rules_pass);
                            assert_eq!(before.ci, Ci::Passed);
                            let pull = after.pull.as_mut().unwrap();
                            assert_eq!(pull.head, dest.head);
                            pull.state = PullState::Merged;
                            after.base = dest.head.clone();
                            after.branch = None;
                        }
                    }
                    if self.lose_receipt {
                        assert!(self.delayed.replace(Some(after)).is_none());
                        return Err(Error::Uncertain);
                    }
                    self.remote.replace(after);
                    Ok(())
                },
            )
            .await
    }
}

pub(super) async fn two_repositories(dir: &Path) -> (SqliteJournal, RunId) {
    let (planner, project, mut request) = setup(dir).await;
    let db = &planner.journal;
    let repo = &project.repositories[0];
    let mut registration = repo.registration.clone();
    registration.checks = vec![CONTRACT_CHECK.into()];
    db.change_catalog(2, Change::Update(project.id, repo.id, registration.clone()))
        .await
        .unwrap();
    let sibling = dir.join("consumer");
    fs::create_dir(&sibling).unwrap();
    git(&sibling, &["init", "-b", "main", "--quiet"]);
    registration.target = Target::Local(sibling);
    let project = db
        .change_catalog(3, Change::Attach(project.id, registration))
        .await
        .unwrap()
        .projects
        .remove(0);
    for repo in &project.repositories {
        let Target::Local(root) = &repo.registration.target else {
            unreachable!()
        };
        git(root, &["commit", "--allow-empty", "-m", "base"]);
    }
    let consumer = project.repositories[1].id;
    request.repositories.push(Scope {
        repository: consumer,
        ..request.repositories[0].clone()
    });
    let prefs = Overrides {
        autonomy: Some(Autonomy::FullAutonomous),
        flags: [
            (Flag::AutomaticMerge, true),
            (Flag::IndependentReview, false),
        ]
        .into(),
        ..Default::default()
    };
    let current = db.settings(project.id).await.unwrap();
    db.save_settings(project.id, current.revision, Layer::Project, prefs)
        .await
        .unwrap();
    let settings = db.settings(project.id).await.unwrap().effective().unwrap();
    let g = planner
        .request(&project, request, Model::SolHigh, settings)
        .await
        .unwrap();
    let mut contract = task(&g, "contract", &[]);
    contract.checks[0].command = CONTRACT_CHECK.into();
    let mut dependent = task(&g, "consumer", &["contract"]);
    dependent.scopes = vec![
        Scope {
            repository: consumer,
            ..contract.scopes[0].clone()
        },
        Scope {
            write: vec![],
            ..contract.scopes[0].clone()
        },
    ];
    dependent.checks[0].command = CONTRACT_CHECK.into();
    dependent.checks[0].repository = consumer;
    let approved = propose(&planner, &g, vec![contract, dependent], &[]).await;
    db.enqueue_local(RequestId::new(), &approved, Default::default(), false)
        .await
        .unwrap();
    writer(dir, db, VERSION, true).await;
    writer(dir, db, "filter-v1 consumer", true).await;
    (planner.journal, approved.input.run)
}

#[tokio::test]
async fn a_blocked_first_read_still_records_the_single_publication_request() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let (db, run) = two_repositories(dir.path()).await;
    let release = &db.delivery_candidates(run).await.unwrap()[0];
    let mut forge = Forge::new(dir.path(), release);
    forge.unavailable = true;
    let id = RequestId::new();
    let db = db.with_input(id, axiom_engine::analytics::Input::Publish, false);
    let saved = db
        .publish(release, github(release), id, None, &forge)
        .await
        .unwrap();
    assert_eq!(saved.state, State::Blocked(Block::Unknown));
    assert!(forge.effects.borrow().is_empty());
    let mut audit = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(dir.path().join("clarifications.sqlite3"))
            .read_only(true),
    )
    .await
    .unwrap();
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT command_id FROM run_inputs WHERE run_id=? AND action='Publish'")
            .bind(run.to_string())
            .fetch_all(&mut audit)
            .await
            .unwrap();
    assert_eq!(ids, vec![id.to_string()]);
    audit.close().await.unwrap();
}

#[tokio::test]
async fn lost_receipts_reconcile_once_per_effect_and_preserve_partial_delivery() {
    let dir = tempfile::tempdir().unwrap();
    let (mut db, run) = two_repositories(dir.path()).await;
    let releases = db.delivery_candidates(run).await.unwrap();
    let [first, second] = releases.as_slice() else {
        panic!("expected two changed repositories")
    };
    assert_ne!(first.repository, second.repository);
    assert_ne!(first.head, second.head);
    assert!(
        releases
            .iter()
            .all(|r| r.auto_merge && !r.review_required && r.block.is_none())
    );
    assert!(db.review(run).await.unwrap().is_none());

    let mut delayed = Forge::new(dir.path(), first);
    delayed.lose_receipt = true;
    let other = Forge::new(dir.path(), second);
    let partial = db
        .publish(second, github(second), RequestId::new(), None, &other)
        .await
        .unwrap();
    assert_eq!(partial.state, State::Blocked(Block::Ci));
    assert_eq!(*other.effects.borrow(), [Effect::Push]);

    let mut revision = None;
    for (index, effect) in [Effect::Push, Effect::Create, Effect::Merge]
        .into_iter()
        .enumerate()
    {
        let pending = db
            .publish(first, github(first), RequestId::new(), revision, &delayed)
            .await
            .unwrap();
        assert_eq!(pending.state, State::Pending(effect));
        revision = Some(pending.revision);
        db.close().await;
        db = SqliteJournal::open(dir.path()).await.unwrap();
        let rows = db.publications(run).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.contains(&partial));
        assert!(rows.contains(&pending));
        let catalog = db.catalog().await.unwrap();
        assert!(catalog.busy(catalog.projects[0].id));
        assert!(
            db.publish(first, github(first), RequestId::new(), revision, &delayed)
                .await
                .is_err()
        );
        let unknown = db
            .refresh_publication(run, first.repository, RequestId::new(), revision, &delayed)
            .await
            .unwrap();
        assert_eq!(unknown.state, State::Pending(effect));
        assert_eq!(unknown.operation, pending.operation);
        let expected = delayed.delayed.take().unwrap();
        let mut changed = expected.clone();
        let unexpected_head = second.head.clone();
        if let Some(pull) = &mut changed.pull {
            pull.head = unexpected_head;
        } else {
            changed.branch = Some(unexpected_head);
        }
        delayed.remote.replace(changed);
        let ambiguous = db
            .refresh_publication(run, first.repository, RequestId::new(), revision, &delayed)
            .await
            .unwrap();
        assert_eq!(ambiguous, pending);
        assert_eq!(delayed.effects.borrow().len(), index + 1);
        delayed.remote.replace(expected);
        let observed = db
            .refresh_publication(run, first.repository, RequestId::new(), revision, &delayed)
            .await
            .unwrap();
        revision = Some(observed.revision);
        assert!(!observed.pending());
        assert_eq!(observed.operation, pending.operation);
        assert_eq!(delayed.effects.borrow().len(), index + 1);
        if effect == Effect::Push {
            delayed.remote.borrow_mut().ci = Ci::Passed;
        } else {
            assert_eq!(observed.pr, Some(PR));
        }
        if effect == Effect::Merge {
            assert_eq!(observed.state, State::Merged);
        }
    }
    assert_eq!(
        *delayed.effects.borrow(),
        [Effect::Push, Effect::Create, Effect::Merge]
    );
    assert!(db.publications(run).await.unwrap().contains(&partial));
    assert_eq!(*other.effects.borrow(), [Effect::Push]);

    // Withdraw consent before the second repository gets CI. The earlier
    // release preview cannot authorize a merge, even though its SHA is current.
    let catalog = db.catalog().await.unwrap();
    let project = catalog.projects[0].id;
    assert!(!catalog.busy(project));
    let mut prefs = db.settings(project).await.unwrap();
    prefs.project.flags.insert(Flag::AutomaticMerge, false);
    db.save_settings(project, prefs.revision, Layer::Project, prefs.project)
        .await
        .unwrap();
    other.remote.borrow_mut().ci = Ci::Passed;
    assert!(
        db.publish(
            second,
            github(second),
            RequestId::new(),
            Some(partial.revision),
            &other
        )
        .await
        .is_err()
    );
    let latest = db
        .delivery_candidates(run)
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.repository == second.repository)
        .unwrap();
    assert!(!latest.auto_merge);
    let manual = db
        .publish(
            &latest,
            github(&latest),
            RequestId::new(),
            Some(partial.revision),
            &other,
        )
        .await
        .unwrap();
    assert_eq!(manual.state, State::Blocked(Block::Policy));
    assert_eq!(*other.effects.borrow(), [Effect::Push, Effect::Create]);
}

#[tokio::test]
async fn default_requires_review_and_current_ci_and_never_duplicates_a_pr() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, worker) = ready(dir.path()).await;
    let before = db.delivery_candidates(run).await.unwrap().remove(0);
    assert_eq!(before.block, Some(Block::Review));
    assert!(before.review_required && !before.auto_merge);
    let forge = Forge::new(dir.path(), &before);
    assert_eq!(
        db.publish(&before, github(&before), RequestId::new(), None, &forge)
            .await,
        Err(Error::InvalidCandidate)
    );
    assert_eq!(forge.reads.get(), 0);
    let reviewer = Reviewer::reporting("clean");
    db.start_review(run, &reviewer).await.unwrap().unwrap();
    assert!(db.inspect_review(run, &reviewer).await.unwrap().clear());
    let release = db.delivery_candidates(run).await.unwrap().remove(0);
    assert_eq!(release.head.as_str(), candidate(&worker));
    assert_eq!(release.block, None);
    let waiting = db
        .publish(&release, github(&release), RequestId::new(), None, &forge)
        .await
        .unwrap();
    assert_eq!(waiting.state, State::Blocked(Block::Ci));
    let retargeted =
        delivery::Target::parse("different/repo", &release.base_branch, "Add filters").unwrap();
    assert!(
        db.publish(
            &release,
            retargeted,
            RequestId::new(),
            Some(waiting.revision),
            &forge
        )
        .await
        .is_err()
    );
    forge.remote.borrow_mut().ci = Ci::Passed;
    let mut receipt = db
        .refresh_publication(
            run,
            release.repository,
            RequestId::new(),
            Some(waiting.revision),
            &forge,
        )
        .await
        .unwrap();
    assert_eq!(*forge.effects.borrow(), [Effect::Push]);
    let reads = forge.reads.get();
    assert_eq!(
        db.publish(
            &release,
            github(&release),
            RequestId::new(),
            Some(waiting.revision),
            &forge
        )
        .await,
        Err(Error::Stale)
    );
    assert_eq!(forge.reads.get(), reads);
    for _ in 0..2 {
        let opened = db
            .publish(
                &release,
                github(&release),
                RequestId::new(),
                Some(receipt.revision),
                &forge,
            )
            .await
            .unwrap();
        assert_eq!(opened.pr, Some(PR));
        assert_eq!(opened.state, State::Blocked(Block::Policy));
        receipt = opened;
    }
    // A force-push must not turn a refresh or a new click into another push.
    {
        let mut r = forge.remote.borrow_mut();
        r.branch = Some(release.base.clone());
        r.pull.as_mut().unwrap().head = release.base.clone();
    }
    let refreshed = db
        .refresh_publication(
            run,
            release.repository,
            RequestId::new(),
            Some(receipt.revision),
            &forge,
        )
        .await
        .unwrap();
    assert_eq!(refreshed.state, State::Blocked(Block::Stale));
    let stale = db
        .publish(
            &release,
            github(&release),
            RequestId::new(),
            Some(refreshed.revision),
            &forge,
        )
        .await
        .unwrap();
    assert_eq!(stale.state, State::Blocked(Block::Stale));
    assert_eq!(*forge.effects.borrow(), [Effect::Push, Effect::Create]);
    assert_eq!(db.publications(run).await.unwrap().len(), 1);
}

#[tokio::test]
async fn finding_and_stale_worker_reject_local_consent_before_any_github_read() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, worker) = ready(dir.path()).await;
    let reviewer = Reviewer::reporting(VERSION);
    db.start_review(run, &reviewer).await.unwrap().unwrap();
    assert!(!db.inspect_review(run, &reviewer).await.unwrap().clear());
    let release = db.delivery_candidates(run).await.unwrap().remove(0);
    assert_eq!(release.block, Some(Block::Findings));
    let forge = Forge::new(dir.path(), &release);
    assert_eq!(
        db.publish(&release, github(&release), RequestId::new(), None, &forge)
            .await,
        Err(Error::InvalidCandidate)
    );
    let mut forged = release.clone();
    forged.block = None;
    assert!(
        db.publish(&forged, github(&forged), RequestId::new(), None, &forge)
            .await
            .is_err()
    );
    git(&worker.path, &["commit", "--allow-empty", "-m", "stale"]);
    assert!(db.delivery_candidates(run).await.is_err());
    assert!(
        db.publish(&forged, github(&forged), RequestId::new(), None, &forge)
            .await
            .is_err()
    );
    assert_eq!(forge.reads.get(), 0);
    assert!(forge.effects.borrow().is_empty());
    assert!(db.publications(run).await.unwrap().is_empty());
}

#[tokio::test]
async fn two_windows_observing_the_same_branch_can_create_only_one_pr() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, _) = ready(dir.path()).await;
    let reviewer = Reviewer::reporting("clean");
    db.start_review(run, &reviewer).await.unwrap().unwrap();
    assert!(db.inspect_review(run, &reviewer).await.unwrap().clear());
    let release = db.delivery_candidates(run).await.unwrap().remove(0);
    let mut forge = Forge::new(dir.path(), &release);
    forge.remote.get_mut().branch = Some(release.head.clone());
    forge.remote.get_mut().ci = Ci::Passed;
    forge.simultaneous_reads = Some(tokio::sync::Barrier::new(2));

    let second = SqliteJournal::open(dir.path()).await.unwrap();
    let (one, two) = tokio::join!(
        db.publish(&release, github(&release), RequestId::new(), None, &forge),
        second.publish(&release, github(&release), RequestId::new(), None, &forge),
    );
    let opened = match (one, two) {
        (Ok(p), Err(Error::Stale)) | (Err(Error::Stale), Ok(p)) => p,
        results => panic!("expected one stale publication, got {results:?}"),
    };
    assert_eq!(opened.pr, Some(PR));
    assert_eq!(db.publications(run).await.unwrap(), [opened]);
    assert_eq!(*forge.effects.borrow(), [Effect::Create]);
}

#[tokio::test]
async fn revocation_during_the_final_remote_read_prevents_the_merge_put() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run) = two_repositories(dir.path()).await;
    let release = db.delivery_candidates(run).await.unwrap().remove(0);
    assert!(release.auto_merge);
    let mut forge = Forge::new(dir.path(), &release);
    forge.revoke_during_read = true;
    {
        let mut r = forge.remote.borrow_mut();
        r.branch = Some(release.head.clone());
        r.pull = Some(Pull {
            number: PR,
            head: release.head.clone(),
            state: PullState::Open,
        });
        r.ci = Ci::Passed;
        r.rules_pass = true;
    }
    let record = db
        .publish(&release, github(&release), RequestId::new(), None, &forge)
        .await
        .unwrap();
    assert_eq!(record.state, State::Blocked(Block::Stale));
    assert!(forge.effects.borrow().is_empty());
    assert_eq!(
        forge.remote.borrow().pull.as_ref().unwrap().state,
        PullState::Open
    );
    assert!(
        db.delivery_candidates(run)
            .await
            .unwrap()
            .iter()
            .all(|r| !r.auto_merge)
    );
    assert_eq!(db.publications(run).await.unwrap(), vec![record]);
}

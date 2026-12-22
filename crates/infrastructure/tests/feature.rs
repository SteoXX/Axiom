use axiom_engine::{
    clarification::{Error as ProviderError, Profile, ProjectId, ThreadId, TurnId},
    feature::*,
    implementation::{Request, Stage, inspect_local},
};
use axiom_infrastructure::{Git, SqliteJournal};
use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

struct Repo {
    dir: tempfile::TempDir,
    main: PathBuf,
    root: PathBuf,
}

impl Repo {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("Città di prova");
        let root = dir.path().join("Alberi α");
        fs::create_dir(&main).unwrap();
        fs::create_dir(&root).unwrap();
        git(&main, &["init", "-b", "main"]);
        fs::write(main.join("tracked"), "committed").unwrap();
        fs::write(main.join(".gitignore"), "private").unwrap();
        git(&main, &["add", "."]);
        git(&main, &["commit", "-m", "base"]);
        Self { dir, main, root }
    }

    async fn feature<'a>(&self, threads: &'a Fake) -> Feature<SqliteJournal, Git, &'a Fake> {
        Feature {
            journal: SqliteJournal::open(self.dir.path()).await.unwrap(),
            git: Git,
            threads,
        }
    }
}

#[derive(Default)]
struct Fake {
    fail_preflight: Cell<bool>,
    fail_before_launch: Cell<bool>,
    cancel_before_launch: Cell<Option<SqliteJournal>>,
    cancel_during_lookup: Cell<Option<SqliteJournal>>,
    move_head: Cell<bool>,
    registrations: Cell<usize>,
    launches: Cell<usize>,
    lose_register: Cell<bool>,
    lose_launch: Cell<bool>,
    reject: Cell<bool>,
    empty: Cell<bool>,
    running: Cell<bool>,
    shifted: Cell<bool>,
    claim: Cell<
        Option<(
            axiom_engine::ids::DefectId,
            axiom_engine::defects::WorkerDisposition,
        )>,
    >,
}

fn project() -> ProjectId {
    ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap()
}

impl FeatureThreads for &Fake {
    async fn preflight(&self, run: &Run) -> Result<(), ProviderError> {
        assert_eq!(run.phase, Phase::Prepared);
        if self.fail_preflight.get() {
            return Err(ProviderError::ProjectAmbiguous);
        }
        Ok(())
    }

    async fn register(&self, run: &Run) -> Result<ProjectId, ProviderError> {
        assert_eq!(run.phase, Phase::Registering);
        Git.verify(run).await.unwrap();
        self.registrations.set(self.registrations.get() + 1);
        if self.lose_register.get() {
            return Err(ProviderError::Timeout);
        }
        Ok(project())
    }

    async fn before_launch(&self, run: &Run) -> Result<(), ProviderError> {
        assert_eq!(run.phase, Phase::Registered);
        if self.fail_before_launch.get() {
            return Err(ProviderError::ProjectAmbiguous);
        }
        if self.move_head.get() {
            git(&run.path, &["commit", "--allow-empty", "-m", "other"]);
        }
        if let Some(journal) = self.cancel_before_launch.take() {
            let other = Feature {
                journal,
                git: Git,
                threads: *self,
            };
            other.cancel(run.revision).await.unwrap();
        }
        Ok(())
    }

    async fn launch(&self, run: &Run, brief: &str) -> Result<Binding, LaunchError> {
        if let Some(task) = &run.implementation {
            assert!(brief.contains(&task.request.brief));
            assert!(brief.contains(&task.request.criteria));
            assert!(!brief.contains(&task.request.command));
            fs::write(run.path.join("feature.txt"), "implementation").unwrap();
        } else {
            assert_eq!(brief, "synthetic request");
        }
        assert_eq!(run.phase, Phase::Launching);
        assert_eq!(run.project, Some(project()));
        assert_eq!(git(&run.path, &["rev-parse", "HEAD"]), run.base);
        assert_eq!(git(&run.path, &["branch", "--show-current"]), run.branch);
        self.launches.set(self.launches.get() + 1);
        if self.reject.get() {
            return Err(LaunchError::PossiblySent(ProviderError::ModelUnavailable));
        }
        if self.lose_launch.get() {
            return Err(LaunchError::PossiblySent(ProviderError::Timeout));
        }
        Ok(self
            .find(run)
            .await
            .map_err(LaunchError::PossiblySent)?
            .unwrap())
    }

    async fn find(&self, run: &Run) -> Result<Option<Binding>, ProviderError> {
        if let Some(journal) = self.cancel_during_lookup.take() {
            Feature {
                journal,
                git: Git,
                threads: *self,
            }
            .cancel(run.revision)
            .await
            .unwrap();
        }
        if self.empty.get() {
            return Ok(None);
        }
        Ok(Some(Binding {
            measurement: None,
            project: project(),
            thread: ThreadId::try_from(run.id.to_string()).unwrap(),
            dispositions: self.claim.get().into_iter().collect(),
            turn: TurnId(
                if self.shifted.get() {
                    "different"
                } else {
                    "turn"
                }
                .into(),
            ),
            status: if self.running.get() {
                AgentStatus::Running
            } else {
                AgentStatus::Completed
            },
        }))
    }
}

fn dirty(path: &Path) {
    fs::write(path.join("tracked"), b"staged").unwrap();
    git(path, &["add", "tracked"]);
    fs::write(path.join("tracked"), b"unstaged").unwrap();
    fs::write(path.join("untracked"), [0, 0xff]).unwrap();
}

fn snapshot(path: &Path) -> Vec<Vec<u8>> {
    let admin = git(path, &["rev-parse", "--absolute-git-dir"]);
    ["tracked", "untracked"]
        .map(|file| path.join(file))
        .into_iter()
        .chain(["HEAD", "index"].map(|file| Path::new(&admin).join(file)))
        .map(|file| fs::read(file).unwrap())
        .collect()
}

#[tokio::test]
async fn identical_requests_isolate_committed_base_and_leave_two_dirty_trees_byte_exact() {
    let repo = Repo::new();
    fs::create_dir(repo.dir.path().join(".git")).unwrap();
    let other = repo.dir.path().join("other");
    git(
        &repo.main,
        &["worktree", "add", "-b", "other", other.to_str().unwrap()],
    );
    dirty(&repo.main);
    dirty(&other);
    let initial = [snapshot(&repo.main), snapshot(&other)];
    let base = git(&repo.main, &["rev-parse", "HEAD"]);
    let fake = Fake::default();
    let engine = repo.feature(&fake).await;
    let start = |revision| engine.start(revision, &repo.main, &repo.root, "synthetic request");
    let (a, b) = tokio::join!(start(0), start(0));
    let first = match (a, b) {
        (Ok(run), Err(Error::Stale)) | (Err(Error::Stale), Ok(run)) => run,
        outcome => panic!("unexpected admission: {outcome:?}"),
    };
    let second = start(first.revision).await.unwrap();
    assert_ne!(first.id, second.id);
    assert_ne!(first.path, second.path);
    assert_ne!(first.branch, second.branch);
    for run in [&first, &second] {
        assert_eq!(run.base, base);
        assert_eq!(fs::read(run.path.join("tracked")).unwrap(), b"committed");
        assert!(!run.path.join("untracked").exists());
    }
    let path = second.path.to_str().unwrap();
    git(&repo.main, &["worktree", "lock", path]);
    assert_eq!(engine.cleanup(second.revision).await, Err(Error::Busy));
    assert_eq!(engine.journal.current().await.unwrap().unwrap(), second);
    git(&repo.main, &["worktree", "unlock", path]);
    let removed = engine.cleanup(second.revision).await.unwrap();
    assert_eq!(removed.phase, Phase::Removed);
    assert!(!second.path.exists());
    assert!(first.path.exists());
    assert_eq!(git(&repo.main, &["rev-parse", &second.branch]), base);
    assert_eq!([snapshot(&repo.main), snapshot(&other)], initial);
    assert_eq!(fake.launches.get(), 2);
    engine.journal.close().await;
    let bytes = fs::read(repo.dir.path().join("clarifications.sqlite3")).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("synthetic request"));
}

#[tokio::test]
async fn paused_profile_accepts_only_cancellation_of_the_original_unresolved_launch() {
    let repo = Repo::new();
    let fake = Fake::default();
    fake.lose_launch.set(true);
    let engine = repo.feature(&fake).await;
    assert_eq!(
        engine
            .start(0, &repo.main, &repo.root, "synthetic request")
            .await,
        Err(Error::Provider(ProviderError::Timeout))
    );
    let db = &engine.journal;
    let intent = db.current().await.unwrap().unwrap();
    assert_eq!(intent.phase, Phase::Launching);
    db.pause_engine(0, true).await.unwrap();
    let mut invalid = intent.clone();
    invalid.revision += 1;
    invalid.cancelled = true;
    invalid.branch.push_str("-other");
    assert_eq!(db.append(&invalid).await, Err(Error::Stale));
    let cancelled = engine.cancel(intent.revision).await.unwrap();
    assert!(cancelled.cancelled);
    assert_eq!(cancelled.phase, Phase::Launching);
    assert!(!cancelled.permits_replacement());
    assert_eq!(cancelled.id, intent.id);
    assert_eq!(cancelled.project, intent.project);
    assert_eq!(db.engine_control().await, Ok((1, true)));
    assert_eq!(fake.launches.get(), 1);
    db.clone().close().await;
    let reopened = repo.feature(&fake).await;
    assert_eq!(reopened.journal.current().await.unwrap(), Some(cancelled));
}

#[tokio::test]
async fn cancellation_does_not_stop_a_turn_or_discard_dirty_ignored_or_hidden_changes() {
    let repo = Repo::new();
    let fake = Fake::default();
    fake.running.set(true);
    let engine = repo.feature(&fake).await;
    let run = engine
        .start(0, &repo.main, &repo.root, "synthetic request")
        .await
        .unwrap();
    dirty(&run.path);
    let before = snapshot(&run.path);
    let cancelled = engine.cancel(run.revision).await.unwrap();
    assert!(cancelled.cancelled);
    engine.journal.close().await;
    let engine = repo.feature(&fake).await;
    assert_eq!(engine.reconcile().await.unwrap(), cancelled);
    let cleanup = || engine.cleanup(cancelled.revision);
    assert_eq!(cleanup().await, Err(Error::Busy));
    fake.running.set(false);
    assert_eq!(cleanup().await, Err(Error::Dirty));
    assert_eq!(snapshot(&run.path), before);
    git(
        &run.path,
        &[
            "restore",
            "--source=HEAD",
            "--staged",
            "--worktree",
            "tracked",
        ],
    );
    assert_eq!(cleanup().await, Err(Error::Dirty));
    fs::rename(run.path.join("untracked"), run.path.join("private")).unwrap();
    assert_eq!(cleanup().await, Err(Error::Dirty));
    assert_eq!(fs::read(run.path.join("private")).unwrap(), [0, 0xff]);
    fs::remove_file(run.path.join("private")).unwrap();
    git(
        &run.path,
        &["update-index", "--assume-unchanged", "tracked"],
    );
    fs::write(run.path.join("tracked"), "unseen").unwrap();
    assert_eq!(cleanup().await, Err(Error::Dirty));
    assert_eq!(fs::read(run.path.join("tracked")).unwrap(), b"unseen");
}

#[tokio::test]
async fn restart_after_unknown_registration_or_launch_never_repeats_a_dispatch() {
    for registration in [true, false] {
        let repo = Repo::new();
        let fake = Fake::default();
        fake.lose_register.set(registration);
        fake.lose_launch.set(true);
        let engine = repo.feature(&fake).await;
        assert_eq!(
            engine
                .start(0, &repo.main, &repo.root, "synthetic request")
                .await,
            Err(Error::Provider(ProviderError::Timeout))
        );
        engine.journal.close().await;
        let engine = repo.feature(&fake).await;
        let intent = engine.journal.current().await.unwrap().unwrap();
        assert_eq!(
            engine
                .start(intent.revision, &repo.main, &repo.root, "synthetic request")
                .await,
            Err(Error::Busy)
        );
        assert_eq!(engine.cleanup(intent.revision).await, Err(Error::Uncertain));
        if registration {
            assert_eq!(intent.phase, Phase::Registering);
            assert_eq!(engine.reconcile().await, Err(Error::Uncertain));
        } else {
            assert_eq!(intent.phase, Phase::Launching);
            let run = engine.reconcile().await.unwrap();
            assert_eq!(run.id, intent.id);
            assert_eq!(run.phase, Phase::Bound);
            fake.shifted.set(true);
            assert_eq!(engine.cleanup(run.revision).await, Err(Error::Stale));
        }
        assert!(intent.path.exists());
        assert_eq!(fake.registrations.get(), 1);
        assert_eq!(fake.launches.get(), usize::from(!registration));
    }
}

#[tokio::test]
async fn same_path_and_branch_do_not_prove_ownership_after_replacement() {
    let repo = Repo::new();
    let fake = Fake::default();
    let engine = repo.feature(&fake).await;
    let run = engine
        .start(0, &repo.main, &repo.root, "synthetic request")
        .await
        .unwrap();
    let path = run.path.to_str().unwrap();
    git(&run.path, &["switch", "-c", "user"]);
    assert_eq!(engine.cleanup(run.revision).await, Err(Error::Unowned));
    git(&repo.main, &["worktree", "remove", path]);
    git(&repo.main, &["worktree", "add", path, &run.branch]);
    assert_eq!(engine.cleanup(run.revision).await, Err(Error::Unowned));
    assert_eq!(engine.reconcile().await, Err(Error::Unowned));
    assert!(run.path.exists());
}

// Lose an engine acknowledgement after Git returned success.
struct Interrupted(SqliteJournal, Phase);

impl Journal for Interrupted {
    async fn current(&self) -> Result<Option<Run>, Error> {
        self.0.current().await
    }
    async fn append(&self, run: &Run) -> Result<(), Error> {
        if run.phase == self.1 {
            return Err(Error::Storage);
        }
        self.0.append(run).await
    }
}

#[tokio::test]
async fn recover_creation_and_removal_without_replaying_git_or_starting_a_turn() {
    let repo = Repo::new();
    let fake = Fake::default();
    let engine = Feature {
        journal: Interrupted(repo.feature(&fake).await.journal, Phase::Prepared),
        git: Git,
        threads: &fake,
    };
    assert_eq!(
        engine
            .start(0, &repo.main, &repo.root, "synthetic request")
            .await,
        Err(Error::Storage)
    );
    let intent = engine.journal.current().await.unwrap().unwrap();
    assert_eq!(intent.phase, Phase::Preparing);
    engine.journal.0.close().await;
    let engine = Feature {
        journal: Interrupted(repo.feature(&fake).await.journal, Phase::Removed),
        git: Git,
        threads: &fake,
    };
    let cancelled = engine.cancel(intent.revision).await.unwrap();
    assert_eq!(
        engine
            .start(
                cancelled.revision,
                &repo.main,
                &repo.root,
                "synthetic request"
            )
            .await,
        Err(Error::Busy)
    );
    let restored = engine.reconcile().await.unwrap();
    assert!(restored.cancelled);
    assert_eq!(restored.id, intent.id);
    assert_eq!(restored.phase, Phase::Prepared);
    assert_eq!(engine.cleanup(restored.revision).await, Err(Error::Storage));
    engine.journal.0.close().await;
    let engine = repo.feature(&fake).await;
    let done = engine.reconcile().await.unwrap();
    assert_eq!(done.phase, Phase::Removed);
    assert!(!intent.path.exists());
    assert_eq!(fake.registrations.get(), 0);
    assert_eq!(fake.launches.get(), 0);
}

#[tokio::test]
async fn reject_nested_root_and_collisions_and_never_follow_a_moving_source_head() {
    let repo = Repo::new();
    let fake = Fake::default();
    let engine = repo.feature(&fake).await;
    assert_eq!(
        engine
            .start(0, &repo.main, &repo.main, "synthetic request")
            .await,
        Err(Error::InvalidInput)
    );
    let run = engine
        .start(0, &repo.main, &repo.root, "synthetic request")
        .await
        .unwrap();
    let other = Run {
        path: run.path.with_file_name("collision"),
        ..run.clone()
    };
    fs::create_dir(&other.path).unwrap();
    assert_eq!(Git.create(&other).await, Err(Error::Collision));
    fs::remove_dir(&other.path).unwrap();
    assert_eq!(Git.create(&other).await, Err(Error::Git));
    assert!(!other.path.exists());
    git(&repo.main, &["commit", "--allow-empty", "-m", "moved"]);
    let pinned = Run {
        branch: "axiom/pinned".into(),
        ..other
    };
    Git.create(&pinned).await.unwrap();
    assert_eq!(git(&pinned.path, &["rev-parse", "HEAD"]), run.base);
    Git.verify(&run).await.unwrap();
}

#[tokio::test]
async fn block_preflight_failure_and_changed_head_before_launch() {
    for changed in [true, false] {
        let repo = Repo::new();
        let fake = Fake::default();
        fake.move_head.set(changed);
        fake.fail_preflight.set(!changed);
        let engine = repo.feature(&fake).await;
        let result = engine
            .start(0, &repo.main, &repo.root, "synthetic request")
            .await;
        let current = engine.journal.current().await.unwrap().unwrap();
        if changed {
            assert_eq!(result, Err(Error::Stale));
            assert_eq!(current.phase, Phase::Registered);
        } else {
            assert_eq!(
                result,
                Err(Error::Provider(ProviderError::ProjectAmbiguous))
            );
            assert_eq!(current.phase, Phase::Prepared);
            engine.cleanup(current.revision).await.unwrap();
        }
        assert_eq!(fake.registrations.get(), usize::from(changed));
        assert_eq!(fake.launches.get(), 0);
    }
}

#[tokio::test]
async fn cancellation_or_failed_checks_after_registration_prevent_dispatch_and_allow_cleanup() {
    for cancel in [false, true] {
        let repo = Repo::new();
        let fake = Fake::default();
        let engine = repo.feature(&fake).await;
        if cancel {
            fake.cancel_before_launch
                .set(Some(repo.feature(&fake).await.journal));
        } else {
            fake.fail_before_launch.set(true);
        }
        let result = engine
            .start(0, &repo.main, &repo.root, "synthetic request")
            .await;
        let expected = if cancel {
            Error::Stale
        } else {
            Error::Provider(ProviderError::ProjectAmbiguous)
        };
        assert_eq!(result, Err(expected));
        let current = engine.journal.current().await.unwrap().unwrap();
        assert_eq!(current.phase, Phase::Registered);
        assert_eq!(current.profile, Profile::LocalCodex);
        assert_eq!(current.cancelled, cancel);
        assert_eq!(fake.registrations.get(), 1);
        assert_eq!(fake.launches.get(), 0);
        engine.cleanup(current.revision).await.unwrap();
        assert!(!current.path.exists());
    }
}

#[tokio::test]
async fn model_rejection_needs_an_empty_project_before_replacement() {
    for (empty, cancel) in [(true, false), (true, true), (false, false)] {
        let repo = Repo::new();
        let fake = Fake::default();
        fake.reject.set(true);
        fake.empty.set(empty);
        if cancel {
            fake.cancel_during_lookup
                .set(Some(repo.feature(&fake).await.journal));
        }
        let engine = repo.feature(&fake).await;
        let result = engine
            .start(0, &repo.main, &repo.root, "synthetic request")
            .await;
        let run = engine.journal.current().await.unwrap().unwrap();
        if empty {
            assert_eq!(
                result,
                Err(Error::Provider(ProviderError::ModelUnavailable))
            );
            assert_eq!(run.phase, Phase::Rejected);
            assert_eq!(run.cancelled, cancel);
            assert_eq!(engine.reconcile().await.unwrap(), run);
            assert_eq!(
                engine.cleanup(run.revision).await.unwrap().phase,
                Phase::Removed
            );
        } else {
            assert_eq!(result, Err(Error::Uncertain));
            assert_eq!(run.phase, Phase::Launching);
            assert_eq!(engine.cleanup(run.revision).await, Err(Error::Uncertain));
        }
        assert_eq!(fake.launches.get(), 1);
    }
}

// Simulate a competing directory creation after the durable intent.
struct Occupy(SqliteJournal);

impl Journal for Occupy {
    async fn current(&self) -> Result<Option<Run>, Error> {
        self.0.current().await
    }
    async fn append(&self, run: &Run) -> Result<(), Error> {
        self.0.append(run).await?;
        if run.phase == Phase::Preparing {
            fs::create_dir(&run.path).unwrap();
            fs::write(run.path.join("user"), "keep").unwrap();
        }
        Ok(())
    }
}

#[tokio::test]
async fn collision_before_creation_keeps_foreign_path_and_allows_a_fresh_request() {
    let repo = Repo::new();
    let fake = Fake::default();
    let engine = Feature {
        journal: Occupy(repo.feature(&fake).await.journal),
        git: Git,
        threads: &fake,
    };
    assert_eq!(
        engine
            .start(0, &repo.main, &repo.root, "synthetic request")
            .await,
        Err(Error::Collision)
    );
    let first = engine.reconcile().await.unwrap();
    assert_eq!(first.phase, Phase::Collision);
    assert_eq!(
        engine.cleanup(first.revision).await.unwrap().phase,
        Phase::Collision
    );
    let next = repo
        .feature(&fake)
        .await
        .start(first.revision, &repo.main, &repo.root, "synthetic request")
        .await
        .unwrap();
    assert_ne!(first.id, next.id);
    assert_eq!(fs::read(first.path.join("user")).unwrap(), b"keep");
    assert_eq!(fake.launches.get(), 1);
}

fn request(script: &str) -> Request {
    let python = if cfg!(windows) { "python" } else { "python3" };
    Request {
        brief: "Add a file".into(),
        criteria: "Contains implementation".into(),
        command: format!("{python} -c \"{script}\""),
        repair_defects: vec![],
    }
}

#[tokio::test]
async fn only_current_independent_test_evidence_survives_restart_as_passed() {
    for (script, stage, exit) in [
        ("print('verified')", Stage::Passed, Some(0)),
        ("print('failed'); exit(3)", Stage::Failed, Some(3)),
        (
            "open('feature.txt','w').write('edited')",
            Stage::Stale,
            Some(0),
        ),
        #[cfg(unix)]
        (
            "import os, signal; os.kill(os.getpid(), signal.SIGTERM)",
            Stage::Failed,
            None,
        ),
    ] {
        let repo = Repo::new();
        let fake = Fake::default();
        let engine = repo.feature(&fake).await;
        use axiom_engine::catalog::{Change, Registration, Target};
        let owner = engine
            .journal
            .change_catalog(0, Change::Create("Checks".into(), None))
            .await
            .unwrap()
            .projects[0]
            .id;
        engine
            .journal
            .change_catalog(
                1,
                Change::Attach(
                    owner,
                    Registration {
                        profile: None,
                        target: Target::Local(dunce::canonicalize(&repo.main).unwrap()),
                        base: "main".into(),
                        checks: vec!["cargo test".into()],
                    },
                ),
            )
            .await
            .unwrap();
        let worker = engine
            .implement(0, &repo.main, &repo.root, request(script))
            .await
            .unwrap();
        assert_eq!(worker.implementation.as_ref().unwrap().stage, Stage::Worker);
        let done = engine.verify_candidate(worker.revision).await.unwrap();
        let result = done.implementation.as_ref().unwrap();
        assert_eq!(result.stage, stage);
        assert_eq!(result.evidence.as_ref().unwrap().exit, exit);
        let candidate = result.candidate.as_ref().unwrap();
        assert_eq!(
            candidate.sha.as_str(),
            git(&done.path, &["rev-parse", "HEAD"])
        );
        assert_eq!(candidate.files, ["feature.txt"]);
        assert!(candidate.diff.contains("+implementation"));
        engine.journal.close().await;
        let engine = repo.feature(&fake).await;
        let restored = inspect_local(&engine.journal, &Git).await.unwrap().unwrap();
        assert_eq!(restored, done);
        assert_eq!(
            engine.verify_candidate(done.revision).await,
            Err(Error::Busy)
        );
        if stage == Stage::Passed {
            fs::write(done.path.join("other"), "new").unwrap();
            let changed = inspect_local(&engine.journal, &Git).await.unwrap().unwrap();
            assert_eq!(changed.implementation.unwrap().stage, Stage::Stale);
            fs::remove_file(done.path.join("other")).unwrap();
            let again = inspect_local(&engine.journal, &Git).await.unwrap().unwrap();
            assert_eq!(again.implementation.unwrap().stage, Stage::Stale);
        }
        let totals = engine.journal.analytics(owner).await.unwrap().totals();
        assert_eq!(
            (totals.checks_passed, totals.checks_failed),
            if stage == Stage::Passed {
                (1, 0)
            } else {
                (0, 1)
            }
        );
        assert_eq!(fake.launches.get(), 1);
        assert!(!repo.main.join("feature.txt").exists());
    }
}

#[tokio::test]
async fn missing_command_or_unavailable_executable_cannot_pass() {
    let repo = Repo::new();
    let fake = Fake::default();
    let engine = repo.feature(&fake).await;
    let mut input = request("");
    input.command.clear();
    assert_eq!(
        engine
            .implement(0, &repo.main, &repo.root, input.clone())
            .await,
        Err(Error::InvalidInput)
    );
    assert_eq!(fake.launches.get(), 0);
    input.command = "axiom-missing-executable-9d8db".into();
    let run = engine
        .implement(0, &repo.main, &repo.root, input)
        .await
        .unwrap();
    assert_eq!(
        engine.verify_candidate(run.revision).await,
        Err(Error::TestUnavailable)
    );
    let state = inspect_local(&engine.journal, &Git)
        .await
        .unwrap()
        .unwrap()
        .implementation
        .unwrap();
    assert_eq!(state.stage, Stage::Failed);
    assert!(state.evidence.is_none());
}

struct LostCheck(SqliteJournal, Stage);

impl Journal for LostCheck {
    async fn current(&self) -> Result<Option<Run>, Error> {
        self.0.current().await
    }
    async fn append(&self, run: &Run) -> Result<(), Error> {
        if run
            .implementation
            .as_ref()
            .is_some_and(|task| task.stage == self.1)
        {
            return Err(Error::Storage);
        }
        self.0.append(run).await
    }
}

#[tokio::test]
async fn lost_commit_or_test_ack_never_replays_a_write_on_reopen() {
    for lost in [Stage::Committed, Stage::Passed] {
        let repo = Repo::new();
        let fake = Fake::default();
        let engine = Feature {
            journal: LostCheck(repo.feature(&fake).await.journal, lost),
            git: Git,
            threads: &fake,
        };
        let run = engine
            .implement(
                0,
                &repo.main,
                &repo.root,
                request("open('private','a').write('check')"),
            )
            .await
            .unwrap();
        assert_eq!(
            engine.verify_candidate(run.revision).await,
            Err(Error::Storage)
        );
        let head = git(&run.path, &["rev-parse", "HEAD"]);
        assert_ne!(head, run.base);
        engine.journal.0.close().await;
        let engine = repo.feature(&fake).await;
        let restored = inspect_local(&engine.journal, &Git).await.unwrap().unwrap();
        assert_eq!(restored.binding, run.binding);
        assert_eq!(
            inspect_local(&engine.journal, &Git).await.unwrap(),
            Some(restored.clone())
        );
        let task = restored.implementation.unwrap();
        assert_eq!(task.candidate.unwrap().sha.as_str(), head);
        assert!(task.evidence.is_none());
        if lost == Stage::Committed {
            assert_eq!(task.stage, Stage::Committed);
            assert!(!run.check_path().join("private").exists());
            engine.verify_candidate(restored.revision).await.unwrap();
        } else {
            assert_eq!(task.stage, Stage::Testing);
            assert_eq!(
                engine.verify_candidate(restored.revision).await,
                Err(Error::Busy)
            );
        }
        assert_eq!(
            fs::read(run.check_path().join("private")).unwrap(),
            b"check"
        );
        assert_eq!(fake.launches.get(), 1);
        assert_eq!(git(&run.path, &["rev-parse", "HEAD"]), head);
        if lost == Stage::Passed {
            let abandoned = engine.cancel(restored.revision).await.unwrap();
            assert!(abandoned.cancelled && abandoned.permits_replacement());
            assert_eq!(
                engine.cleanup(abandoned.revision).await,
                Err(Error::Uncertain)
            );
            assert_eq!(
                engine.verify_candidate(abandoned.revision).await,
                Err(Error::Busy)
            );
            let fresh = engine
                .implement(
                    abandoned.revision,
                    &repo.main,
                    &repo.root,
                    request("print(1)"),
                )
                .await
                .unwrap();
            assert_ne!(fresh.path, run.path);
        }
    }
}

#[tokio::test]
async fn cancelled_worker_completion_does_not_authorize_a_commit_or_check() {
    let repo = Repo::new();
    let fake = Fake::default();
    fake.running.set(true);
    let engine = repo.feature(&fake).await;
    let run = engine
        .implement(0, &repo.main, &repo.root, request("print('unreachable')"))
        .await
        .unwrap();
    let cancelled = engine.cancel(run.revision).await.unwrap();
    assert!(!cancelled.permits_replacement());
    fake.running.set(false);
    let observed = engine.reconcile().await.unwrap();
    assert!(observed.cancelled && observed.permits_replacement());
    assert_eq!(
        engine.verify_candidate(observed.revision).await,
        Err(Error::Busy)
    );
    assert_eq!(git(&run.path, &["rev-parse", "HEAD"]), run.base);
    assert!(!run.check_path().exists());
    assert!(run.path.join("feature.txt").exists());
}

mod publication {
    use super::*;
    use axiom_engine::delivery::{
        Delivery, Forge, Remote, State, Target, publish, reconcile, recover_receipt,
    };

    struct Host {
        remote: Cell<Remote>,
        pushes: Cell<usize>,
        creates: Cell<usize>,
        push_visible: Cell<bool>,
        visible: Cell<bool>,
        conflict: Cell<bool>,
        alter_after_push: bool,
    }

    impl Host {
        fn new() -> Self {
            Self {
                remote: Cell::new(Remote::Missing),
                pushes: Cell::default(),
                creates: Cell::default(),
                push_visible: Cell::new(true),
                visible: Cell::new(true),
                conflict: Cell::new(false),
                alter_after_push: false,
            }
        }
        fn counts(&self) -> (usize, usize) {
            (self.pushes.get(), self.creates.get())
        }
    }

    impl Forge for Host {
        async fn inspect(&self, _: &Run, _: &Delivery) -> Result<Remote, Error> {
            if self.conflict.get() && self.creates.get() != 0 {
                return Err(Error::Destination);
            }
            if !self.push_visible.get() {
                return Ok(Remote::Missing);
            }
            if !self.visible.get()
                && self.remote.get() == Remote::Open(std::num::NonZeroU64::new(42).unwrap())
            {
                return Ok(Remote::Pushed);
            }
            Ok(self.remote.get())
        }
        async fn push(&self, run: &Run, delivery: &Delivery) -> Result<(), Error> {
            assert_eq!(delivery.state, State::Pushing);
            assert_eq!(run.delivery.as_ref(), Some(delivery));
            assert_eq!(run.verified_head(), Some(&delivery.head));
            self.pushes.set(self.pushes.get() + 1);
            self.remote.set(Remote::Pushed);
            if self.alter_after_push {
                fs::write(run.path.join("feature.txt"), "edited").unwrap();
            }
            Err(Error::Uncertain)
        }
        async fn create(&self, run: &Run, delivery: &Delivery) -> Result<(), Error> {
            assert_eq!(delivery.state, State::Creating);
            assert_eq!(run.delivery.as_ref(), Some(delivery));
            let body = delivery.body(run)?;
            assert!(
                body.contains(delivery.head.as_str())
                    && body.contains("Contains implementation")
                    && body.contains("exit 0")
            );
            assert!(!body.contains("private") && !body.contains("Add a file"));
            self.creates.set(self.creates.get() + 1);
            self.remote
                .set(Remote::Open(std::num::NonZeroU64::new(42).unwrap()));
            Err(Error::Uncertain)
        }
    }

    #[tokio::test]
    async fn startup_can_confirm_a_push_without_creating_the_follow_on_draft() {
        let repo = Repo::new();
        let (journal, run) = verified(&repo).await;
        let host = Host::new();
        host.push_visible.set(false);
        assert_eq!(
            publish(
                &journal,
                &Git,
                &host,
                run.revision,
                target(),
                run.verified_head().unwrap(),
            )
            .await,
            Err(Error::Uncertain)
        );
        assert_eq!(host.counts(), (1, 0));
        let intent = journal.current().await.unwrap().unwrap();
        assert_eq!(intent.delivery.as_ref().unwrap().state, State::Pushing);
        journal.close().await;
        let journal = SqliteJournal::open(repo.dir.path()).await.unwrap();
        assert_eq!(
            recover_receipt(&journal, &host, intent.revision).await,
            Err(Error::Uncertain)
        );
        host.push_visible.set(true);
        for _ in 0..2 {
            assert_eq!(
                recover_receipt(&journal, &host, intent.revision).await,
                Ok(intent.clone())
            );
            assert_eq!(host.counts(), (1, 0));
        }
        assert!(
            reconcile(&journal, &Git, &host, intent.revision)
                .await
                .unwrap()
                .delivery
                .unwrap()
                .url()
                .is_some()
        );
        assert_eq!(host.counts(), (1, 1));
    }

    fn target() -> Target {
        Target::parse("org/repo", "main", "Add feature").unwrap()
    }

    async fn verified(repo: &Repo) -> (SqliteJournal, Run) {
        let fake = Fake::default();
        let engine = repo.feature(&fake).await;
        let worker = engine
            .implement(0, &repo.main, &repo.root, request("print('private')"))
            .await
            .unwrap();
        let run = engine.verify_candidate(worker.revision).await.unwrap();
        assert!(run.verified_head().is_some());
        (engine.journal, run)
    }

    #[tokio::test]
    async fn lost_receipts_reconcile_one_draft_even_with_delayed_visibility_and_restart() {
        for visible in [true, false] {
            let repo = Repo::new();
            let (journal, run) = verified(&repo).await;
            let host = Host::new();
            host.visible.set(visible);
            let head = run.verified_head().unwrap();
            let result = publish(&journal, &Git, &host, run.revision, target(), head).await;
            assert_eq!(result.is_ok(), visible);
            if !visible {
                assert_eq!(result, Err(Error::Uncertain));
            }
            assert_eq!(host.counts(), (1, 1));
            journal.close().await;
            let journal = SqliteJournal::open(repo.dir.path()).await.unwrap();
            let recovered = journal.current().await.unwrap().unwrap();
            assert_eq!(recovered.permits_replacement(), visible);
            let rev = recovered.revision;
            assert_eq!(
                publish(&journal, &Git, &host, rev, target(), head).await,
                Err(Error::Stale)
            );
            if !visible {
                assert_eq!(
                    reconcile(&journal, &Git, &host, rev).await,
                    Err(Error::Uncertain)
                );
                host.visible.set(true);
            }
            let done = recover_receipt(&journal, &host, rev).await.unwrap();
            assert_eq!(
                done.delivery.as_ref().unwrap().url().unwrap(),
                "https://github.com/org/repo/pull/42"
            );
            assert_eq!(
                reconcile(&journal, &Git, &host, done.revision)
                    .await
                    .unwrap(),
                done
            );
            assert_eq!(host.counts(), (1, 1));
        }
    }

    #[tokio::test]
    async fn changed_remote_head_during_create_never_confirms_or_replays_the_write() {
        let repo = Repo::new();
        let (journal, run) = verified(&repo).await;
        let host = Host::new();
        host.conflict.set(true);
        assert_eq!(
            publish(
                &journal,
                &Git,
                &host,
                run.revision,
                target(),
                run.verified_head().unwrap()
            )
            .await,
            Err(Error::Destination)
        );
        let saved = journal.current().await.unwrap().unwrap();
        assert_eq!(saved.delivery.as_ref().unwrap().state, State::Creating);
        assert!(saved.delivery.as_ref().unwrap().url().is_none());
        assert_eq!(
            reconcile(&journal, &Git, &host, saved.revision).await,
            Err(Error::Destination)
        );
        assert_eq!(host.counts(), (1, 1));
        assert!(serde_json::from_str::<State>(r#"{"Open":0}"#).is_err());
    }

    #[tokio::test]
    async fn changed_target_head_or_files_never_trigger_an_unauthorized_effect() {
        let repo = Repo::new();
        let (journal, run) = verified(&repo).await;
        let mut host = Host::new();
        let head = run.verified_head().unwrap();
        let other = "b".repeat(40).try_into().unwrap();
        assert_eq!(
            publish(&journal, &Git, &host, run.revision, target(), &other).await,
            Err(Error::Stale)
        );
        host.remote.set(Remote::Pushed);
        assert_eq!(
            publish(&journal, &Git, &host, run.revision, target(), head).await,
            Err(Error::Destination)
        );
        assert_eq!(host.counts(), (0, 0));
        host.remote.set(Remote::Missing);
        host.alter_after_push = true;
        assert_eq!(
            publish(&journal, &Git, &host, run.revision, target(), head).await,
            Err(Error::Stale)
        );
        let stale = journal.current().await.unwrap().unwrap();
        assert!(stale.verified_head().is_none());
        assert_eq!(
            reconcile(&journal, &Git, &host, stale.revision).await,
            Err(Error::Stale)
        );
        assert_eq!(host.counts(), (1, 0));
    }
}

#[tokio::test]
async fn unconfirmed_implementation_survives_cancellation_until_the_original_binding_returns() {
    use sqlx::Connection;
    let repo = Repo::new();
    let fake = Fake::default();
    fake.running.set(true);
    let engine = repo.feature(&fake).await;
    let started = engine
        .start(0, &repo.main, &repo.root, "synthetic request")
        .await
        .unwrap();
    fake.empty.set(true);
    assert_eq!(engine.reconcile().await, Err(Error::Uncertain));
    let cancelled = engine.cancel(started.revision).await.unwrap();
    engine.journal.close().await;
    let engine = repo.feature(&fake).await;
    fake.empty.set(false);
    fake.shifted.set(true);
    assert_eq!(engine.reconcile().await, Err(Error::Stale));
    fake.shifted.set(false);
    assert_eq!(engine.reconcile().await.unwrap(), cancelled);
    // A reply to a superseded revision cannot undo the fresh observation.
    engine
        .journal
        .record_inspection(&started, false)
        .await
        .unwrap();
    let mut db = sqlx::SqliteConnection::connect_with(
        &sqlx::sqlite::SqliteConnectOptions::new()
            .filename(repo.dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    let events: Vec<(i64, bool)> =
        sqlx::query_as("SELECT revision,confirmed FROM turn_observations ORDER BY id")
            .fetch_all(&mut db)
            .await
            .unwrap();
    assert_eq!(
        events,
        [(started.revision, false), (cancelled.revision, true)]
    );
    assert_eq!(fake.launches.get(), 1);
}

#[tokio::test]
async fn a_cancel_during_a_failed_read_keeps_the_bound_turn_unconfirmed() {
    use sqlx::Connection;
    for fresh_before_failure in [false, true] {
        let repo = Repo::new();
        let fake = Fake::default();
        fake.running.set(true);
        let engine = repo.feature(&fake).await;
        let started = engine
            .start(0, &repo.main, &repo.root, "synthetic request")
            .await
            .unwrap();
        let other = repo.feature(&fake).await;
        if fresh_before_failure {
            other.cancel(started.revision).await.unwrap();
            other.reconcile().await.unwrap();
            // The original failed read arrives after a newer confirmation.
            engine
                .journal
                .record_inspection(&started, false)
                .await
                .unwrap();
        } else {
            fake.cancel_during_lookup.set(Some(other.journal));
            fake.empty.set(true);
            assert_eq!(engine.reconcile().await, Err(Error::Uncertain));
        }
        let current = engine.journal.current().await.unwrap().unwrap();
        assert!(current.cancelled);
        assert_eq!(current.binding, started.binding);
        assert!(!current.permits_replacement());
        let mut db = sqlx::SqliteConnection::connect_with(
            &sqlx::sqlite::SqliteConnectOptions::new()
                .filename(repo.dir.path().join("clarifications.sqlite3")),
        )
        .await
        .unwrap();
        let observed: bool =
            sqlx::query_scalar("SELECT confirmed FROM turn_observations ORDER BY id DESC LIMIT 1")
                .fetch_one(&mut db)
                .await
                .unwrap();
        assert_eq!(observed, fresh_before_failure);
        assert_eq!(fake.launches.get(), 1);
    }
}

#[tokio::test]
async fn restart_preserves_claims_from_the_first_completed_observation() {
    use axiom_engine::defects::WorkerDisposition::{Addressed, Unresolved};
    let repo = Repo::new();
    let fake = Fake::default();
    let id = axiom_engine::ids::DefectId::new();
    fake.claim.set(Some((id, Unresolved)));
    let engine = repo.feature(&fake).await;
    let original = engine
        .start(0, &repo.main, &repo.root, "synthetic request")
        .await
        .unwrap();
    assert_eq!(
        original.binding.as_ref().unwrap().dispositions[&id],
        Unresolved
    );
    engine.journal.close().await;
    fake.claim.set(Some((id, Addressed)));
    let engine = repo.feature(&fake).await;
    assert_eq!(engine.reconcile().await.unwrap(), original);
    assert_eq!(engine.journal.current().await.unwrap().unwrap(), original);
    assert_eq!(fake.launches.get(), 1);
}

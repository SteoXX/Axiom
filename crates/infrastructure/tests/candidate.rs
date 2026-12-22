use axiom_engine::{
    clarification::{Profile, ProjectId, ThreadId, TurnId},
    feature::{AgentStatus, Binding, Error, Journal, Phase, Run, Worktrees},
    implementation::{CandidateOps, Implementation, Request, Stage, TestCommand, inspect_local},
};
use axiom_infrastructure::{Git, SqliteJournal};
use std::{fs, path::Path, process::Command, time::Duration};
use tokio::time::{advance, pause, resume, sleep, timeout};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args([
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
        "{args:?} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

async fn fixture() -> (tempfile::TempDir, Run) {
    let tmp = tempfile::tempdir().unwrap();
    let main = tmp.path().join("Città di prova");
    fs::create_dir(&main).unwrap();
    git(&main, &["init", "-b", "main"]);
    git(&main, &["config", "user.name", "Test User"]);
    git(&main, &["config", "user.email", "test@example.invalid"]);
    git(&main, &["config", "core.autocrlf", "false"]);
    fs::write(main.join("tracked"), "before\n").unwrap();
    fs::write(main.join(".gitignore"), "build/\n").unwrap();
    git(&main, &["add", "."]);
    git(&main, &["commit", "-m", "base"]);
    fs::write(main.join("tracked"), "private staged").unwrap();
    git(&main, &["add", "tracked"]);
    fs::write(main.join("tracked"), "private unstaged").unwrap();
    let location = Git.resolve(&main, tmp.path()).await.unwrap();
    let project = ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap();
    let run = Run {
        id: "c42b1859-0440-4b13-bfed-91103e9c47d3".parse().unwrap(),
        profile: Profile::LocalCodex,
        revision: 1,
        repository: location.repository,
        base: location.base,
        branch: "axiom/test".into(),
        path: location.root.join("Albero α"),
        phase: Phase::Bound,
        cancelled: false,
        project: Some(project),
        binding: Some(Binding {
            measurement: None,
            project,
            thread: ThreadId::try_from("52222222-2222-4333-a444-555555555555".to_owned()).unwrap(),
            turn: TurnId("turn".into()),
            status: AgentStatus::Completed,
            dispositions: Default::default(),
        }),
        prompt_bytes: None,
        implementation: None,
        delivery: None,
    };
    Git.create(&run).await.unwrap();
    (tmp, run)
}

fn python(script: &str) -> TestCommand {
    TestCommand {
        program: if cfg!(windows) { "python" } else { "python3" }.into(),
        args: vec!["-c".into(), script.into()],
    }
}

fn edit(run: &Run) {
    fs::write(run.path.join("tracked"), "after\n").unwrap();
    fs::write(run.path.join("nuova città"), "new\n").unwrap();
}

#[tokio::test]
async fn recover_commit_from_interrupted_journal_without_rewriting_source_or_candidate() {
    let (tmp, mut run) = fixture().await;
    edit(&run);
    git(&run.path, &["config", "diff.external", "never-invoke-this"]);
    let db = SqliteJournal::open(tmp.path()).await.unwrap();
    run.implementation = Some(Implementation {
        request: Request {
            brief: "change".into(),
            criteria: "new file".into(),
            command: "git status".into(),
            repair_defects: vec![],
        },
        candidate: None,
        evidence: None,
        stage: Stage::Committing,
    });
    db.append(&run).await.unwrap();
    let candidate = Git.commit(&run).await.unwrap();
    db.close().await;

    let db = SqliteJournal::open(tmp.path()).await.unwrap();
    let recovered = inspect_local(&db, &Git).await.unwrap().unwrap();
    let task = recovered.implementation.as_ref().unwrap();
    assert_eq!(task.stage, Stage::Committed);
    assert_eq!(task.candidate.as_ref(), Some(&candidate));
    assert_eq!(inspect_local(&db, &Git).await.unwrap().unwrap(), recovered);
    assert_eq!(Git.commit(&run).await, Err(Error::InvalidCandidate));
    assert_eq!(candidate.files, ["nuova città", "tracked"]);
    assert!(candidate.diff.contains("-before\n+after"));
    assert!(candidate.diff.contains("+new"));
    assert_eq!(
        git(&run.path, &["rev-parse", "HEAD"]),
        candidate.sha.as_str()
    );
    assert_eq!(git(&run.path, &["rev-parse", "HEAD^"]), run.base);
    assert_eq!(git(&run.path, &["log", "-1", "--format=%an"]), "Test User");
    assert!(git(&run.path, &["status", "--porcelain"]).is_empty());
    assert_eq!(git(&run.repository, &["rev-parse", "HEAD"]), run.base);
    assert_eq!(
        git(&run.repository, &["show", ":tracked"]),
        "private staged"
    );
    assert_eq!(
        fs::read(run.repository.join("tracked")).unwrap(),
        b"private unstaged"
    );
}

#[tokio::test]
async fn reject_empty_work_inactive_worker_and_unrelated_commits() {
    let (_tmp, mut run) = fixture().await;
    assert_eq!(Git.commit(&run).await, Err(Error::NoChanges));
    edit(&run);
    run.cancelled = true;
    assert_eq!(Git.commit(&run).await, Err(Error::InvalidCandidate));
    run.cancelled = false;
    git(&run.path, &["add", "."]);
    git(&run.path, &["commit", "-m", "another operation"]);
    assert_eq!(Git.inspect(&run).await, Err(Error::InvalidCandidate));
    assert_eq!(Git.commit(&run).await, Err(Error::InvalidCandidate));
    git(
        &run.path,
        &[
            "commit",
            "--allow-empty",
            "-m",
            &format!("Axiom feature {}", run.id),
        ],
    );
    assert_eq!(Git.inspect(&run).await, Err(Error::InvalidCandidate));
}

#[tokio::test]
async fn reject_hidden_edits_untracked_files_and_dirty_index_before_or_after_checks() {
    let (_tmp, run) = fixture().await;
    edit(&run);
    git(
        &run.path,
        &["update-index", "--assume-unchanged", "tracked"],
    );
    assert_eq!(Git.commit(&run).await, Err(Error::Dirty));
    git(
        &run.path,
        &["update-index", "--no-assume-unchanged", "tracked"],
    );
    let candidate = Git.commit(&run).await.unwrap();
    let check = python("import os; os.mkdir('build'); open('build/cache','w').close()");
    let evidence = Git.test(&run, &check).await.unwrap();
    assert_eq!(evidence.exit, Some(0));
    assert!(!evidence.checkout_changed);
    assert_eq!(evidence.directory, run.check_path());
    assert!(evidence.directory.join("build/cache").is_file());
    assert!(!run.path.join("build/cache").exists());
    assert_eq!(Git.inspect(&run).await.unwrap(), candidate);
    fs::write(run.path.join("extra"), "not committed").unwrap();
    assert_eq!(Git.inspect(&run).await, Err(Error::Dirty));
    assert_eq!(Git.test(&run, &check).await, Err(Error::Dirty));
    fs::remove_file(run.path.join("extra")).unwrap();
    git(&run.path, &["update-index", "--skip-worktree", "tracked"]);
    fs::write(run.path.join("tracked"), "hidden").unwrap();
    assert_eq!(Git.inspect(&run).await, Err(Error::Dirty));
    git(
        &run.path,
        &["update-index", "--no-skip-worktree", "tracked"],
    );
    assert_eq!(Git.inspect(&run).await, Err(Error::Dirty));
    git(&run.path, &["add", "tracked"]);
    assert_eq!(Git.inspect(&run).await, Err(Error::Dirty));
}

#[tokio::test]
async fn capture_nonzero_exit_elapsed_and_both_streams_with_literal_arguments() {
    let (_tmp, run) = fixture().await;
    edit(&run);
    Git.commit(&run).await.unwrap();
    let mut command = python(
        "import sys,time; assert open('tracked').read().strip() == 'after'; print(sys.argv[1]); print('failure',file=sys.stderr); time.sleep(.02); sys.exit(7)",
    );
    command.args.push("$HOME && literal".into());
    let result = Git.test(&run, &command).await.unwrap();
    assert_eq!(result.exit, Some(7));
    assert!(result.duration_ms >= 20);
    assert!(result.output.contains("$HOME && literal"));
    assert!(result.output.contains("failure"));

    let (_tmp, run) = fixture().await;
    edit(&run);
    Git.commit(&run).await.unwrap();
    let verbose = python("import sys; print('o'*100000); print('e'*100000,file=sys.stderr)");
    let result = Git.test(&run, &verbose).await.unwrap();
    assert_eq!(result.exit, Some(0));
    assert_eq!(result.output.matches("[…]").count(), 2);
    assert!(result.output.len() < 66000);
}

#[tokio::test]
async fn reject_missing_program_and_detect_a_successful_check_that_changes_the_checkout() {
    let (_tmp, run) = fixture().await;
    edit(&run);
    let name = "axiom-unavailable-test-program";
    fs::write(run.path.join(name), "fixture").unwrap();
    Git.commit(&run).await.unwrap();
    let missing = TestCommand {
        program: name.into(),
        args: vec![],
    };
    assert_eq!(Git.test(&run, &missing).await, Err(Error::TestUnavailable));
    let (_tmp, run) = fixture().await;
    edit(&run);
    let candidate = Git.commit(&run).await.unwrap();
    let mutate = python("open('tracked','w').write('edited by test')");
    let evidence = Git.test(&run, &mutate).await.unwrap();
    assert_eq!(evidence.exit, Some(0));
    assert!(evidence.checkout_changed);
    assert_eq!(
        Git.check_copy(&run, &candidate.sha).await,
        Err(Error::Dirty)
    );
    assert_eq!(Git.inspect(&run).await.unwrap(), candidate);
}

#[tokio::test]
async fn timeout_and_dropped_future_stop_a_check_and_its_helpers() {
    for cancel in [false, true] {
        let (_tmp, run) = fixture().await;
        edit(&run);
        Git.commit(&run).await.unwrap();
        let script = "import sys,subprocess; print('starting',flush=True); subprocess.run([sys.executable,'-c',\"import time; open('started','w').close(); time.sleep(1); open('leaked','w').close()\"])";
        let dir = run.check_path();
        let task = tokio::spawn(async move { Git.test(&run, &python(script)).await });
        timeout(Duration::from_secs(15), async {
            while !dir.join("started").exists() {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("test helper must start");
        if cancel {
            task.abort();
            assert!(task.await.unwrap_err().is_cancelled());
        } else {
            pause();
            advance(Duration::from_secs(301)).await;
            resume();
            let evidence = task.await.unwrap().unwrap();
            assert_eq!(evidence.exit, None);
            assert!(evidence.duration_ms >= 300_000);
            assert!(evidence.output.contains("starting"));
        }
        sleep(Duration::from_millis(1200)).await;
        assert!(!dir.join("leaked").exists());
    }
}

#[tokio::test]
async fn ignored_worker_input_cannot_supply_a_missing_dependency_in_the_check_copy() {
    let (_tmp, run) = fixture().await;
    edit(&run);
    fs::create_dir(run.path.join("build")).unwrap();
    fs::write(run.path.join("build/fixture"), "worker only").unwrap();
    let candidate = Git.commit(&run).await.unwrap();
    let trees = git(&run.repository, &["worktree", "list", "--porcelain"]);
    let command = python("print(open('build/fixture').read())");
    let result = Git.test(&run, &command).await.unwrap();
    assert_ne!(result.exit, Some(0));
    assert!(!result.checkout_changed);
    assert!(result.output.contains("FileNotFoundError"));
    assert_eq!(
        git(&result.directory, &["rev-parse", "HEAD"]),
        candidate.sha.as_str()
    );
    assert!(git(&result.directory, &["remote"]).is_empty());
    assert_eq!(
        git(
            &result.directory,
            &["for-each-ref", "--format=%(refname:short)", "refs/heads"]
        ),
        run.branch
    );
    assert_eq!(
        git(&run.repository, &["worktree", "list", "--porcelain"]),
        trees
    );
    assert_eq!(
        fs::read(run.path.join("build/fixture")).unwrap(),
        b"worker only"
    );
    assert_eq!(Git.test(&run, &command).await, Err(Error::Collision));
    git(&result.directory, &["switch", &run.branch]);
    assert_eq!(
        Git.check_copy(&run, &candidate.sha).await,
        Err(Error::InvalidCandidate)
    );
}

#[tokio::test]
async fn refuse_a_preexisting_check_path_without_touching_it() {
    let (_tmp, run) = fixture().await;
    edit(&run);
    Git.commit(&run).await.unwrap();
    let dir = run.check_path();
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("user"), "untouched").unwrap();
    assert_eq!(
        Git.test(&run, &python("print(1)")).await,
        Err(Error::Collision)
    );
    assert_eq!(fs::read(dir.join("user")).unwrap(), b"untouched");
    assert!(!dir.join(".git").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn executable_bit_changes_in_both_checkouts_override_false_filemode_config() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, run) = fixture().await;
    edit(&run);
    let candidate = Git.commit(&run).await.unwrap();
    let result = Git.test(&run, &python("print(1)")).await.unwrap();
    assert!(!result.checkout_changed);
    for path in [&run.path, &result.directory] {
        git(path, &["config", "core.fileMode", "false"]);
        fs::set_permissions(path.join("tracked"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert_eq!(
        Git.check_copy(&run, &candidate.sha).await,
        Err(Error::Dirty)
    );
    assert_eq!(Git.inspect(&run).await, Err(Error::Dirty));
}

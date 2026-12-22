use axiom_engine::{
    catalog::{Registration, Repository, Target},
    clarification::{ProjectId, ThreadId, TurnId},
    feature::{AgentStatus, Binding, Error, Phase, Run, Worktrees},
    ids::RepositoryId,
    implementation::{CandidateOps, CommitId, TestCommand},
    parallel::{Contribution, Failure, Pin, Pins, Resources, Suite},
    planning::Check,
};
use axiom_infrastructure::{
    Git,
    parallel::{WriterGit, check_next, compose, current, materialize, pin},
};
use std::{fs, path::Path, process::Command};

async fn test(suite: &mut Suite, pins: &Pins, items: &[Contribution]) -> Result<(), Failure> {
    if suite.commands.is_empty() {
        return Err(Error::InvalidInput.into());
    }
    materialize(suite, pins, items).await?;
    while suite.evidence.len() < suite.commands.len() {
        check_next(suite, pins, items).await?;
    }
    Ok(())
}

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

fn python() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

async fn fixture(root: &Path, name: &str) -> Pin {
    let path = root.join(name);
    fs::create_dir(&path).unwrap();
    git(&path, &["init", "-b", "main"]);
    git(&path, &["config", "user.name", "Test User"]);
    git(&path, &["config", "user.email", "test@example.invalid"]);
    fs::write(path.join("contract"), "v1").unwrap();
    fs::write(path.join(".gitignore"), "private-cache").unwrap();
    fs::write(
        path.join("check.py"),
        r#"from pathlib import Path
import os, sys
assert Path("contract").read_text() == "v2"
assert Path("backend").read_text() == Path("ui").read_text() == "v2"
if len(sys.argv)>1:
    path = Path(os.environ["AXIOM_REPO_"+sys.argv[1]])
    assert (path/"external").read_text()=="artifact-7"
assert int(os.environ["AXIOM_TEST_PORT"]) in (24003, 24004)
db = Path(os.environ["AXIOM_TEST_DB"])
db.touch(exist_ok=False)
Path(os.environ["CARGO_TARGET_DIR"]).mkdir()
print("suite verified")
"#,
    )
    .unwrap();
    git(&path, &["add", "."]);
    git(&path, &["commit", "-m", "base"]);
    git(&path, &["switch", "-c", "other"]);
    fs::write(path.join("other"), "other branch").unwrap();
    git(&path, &["add", "."]);
    git(&path, &["commit", "-m", "not the registered branch"]);
    fs::write(path.join("contract"), "staged").unwrap();
    git(&path, &["add", "contract"]);
    fs::write(path.join("contract"), "unstaged").unwrap();
    fs::write(path.join("secret"), "untracked").unwrap();
    let repo = Repository {
        id: RepositoryId::new(),
        registration: Registration {
            profile: None,
            base: "main".into(),
            target: Target::Local(path),
            checks: vec![format!("{} -B check.py", python())],
        },
    };
    pin(&repo).await.unwrap()
}
async fn writer(root: &Path, pin: &Pin, base: &CommitId) -> Run {
    let mut run = pin.writer(root, base.clone()).unwrap();
    Git.create(&run).await.unwrap();
    Git.verify(&run).await.unwrap();
    assert_eq!(git(&run.path, &["rev-parse", "HEAD"]), base.as_str());
    assert!(!run.path.join("other").exists() && !run.path.join("secret").exists());
    let project = ProjectId::parse(&run.id.to_string()).unwrap();
    run.phase = Phase::Bound;
    run.project = Some(project);
    run.binding = Some(Binding {
        measurement: None,
        project,
        thread: ThreadId::try_from(run.id.to_string()).unwrap(),
        turn: TurnId("turn".into()),
        status: AgentStatus::Completed,
        dispositions: Default::default(),
    });
    run
}
async fn change(run: Run, pin: &Pin, task: &str, file: &str, value: &str) -> Contribution {
    fs::write(run.path.join(file), value).unwrap();
    let candidate = Git.commit(&run).await.unwrap();
    Contribution {
        task: task.to_owned().try_into().unwrap(),
        repository: pin.repository.id,
        session: run.binding.clone().unwrap(),
        run,
        candidate,
    }
}
fn check(pin: &Pin) -> Check {
    Check {
        criterion: 1.try_into().unwrap(),
        repository: pin.repository.id,
        command: pin.repository.registration.checks[0].clone(),
    }
}

#[tokio::test]
async fn diamond_with_cross_repository_artifact_and_fresh_suite_after_change() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &dunce::canonicalize(tmp.path()).unwrap();
    let mut main = fixture(root, "Città di prova").await;
    let other = fixture(root, "Artéfacts").await;
    let id = main.repository.id;
    let foreign = other.repository.id;
    main.repository.registration.checks[0]
        .push_str(&format!(" {}", foreign.to_string().replace('-', "_")));
    let pins = Pins::from([(id, main.clone()), (foreign, other.clone())]);
    let initial = writer(root, &main, &main.base).await;
    let a = change(initial, &main, "A", "contract", "v2").await;
    let base = compose(&pins, std::slice::from_ref(&a)).await.unwrap();
    let (b, c) = tokio::join!(
        writer(root, &main, &base[&id]),
        writer(root, &main, &base[&id])
    );
    assert_ne!(b.path, c.path);
    let b_resources = Resources::for_run(&b, Some(24001.try_into().unwrap()));
    let c_resources = Resources::for_run(&c, Some(24002.try_into().unwrap()));
    assert_ne!(b_resources.output, c_resources.output);
    assert_ne!(b_resources.port, c_resources.port);
    assert_ne!(b.check_path(), c.check_path());
    assert_ne!(b.branch, c.branch);
    for worker in [&b, &c] {
        assert_eq!(fs::read(worker.path.join("contract")).unwrap(), b"v2");
    }
    let (b, c) = tokio::join!(
        change(b, &main, "B", "backend", "v2"),
        change(c, &main, "C", "ui", "v2")
    );
    let ext = change(
        writer(root, &other, &other.base).await,
        &other,
        "E",
        "external",
        "artifact-7",
    )
    .await;
    let mut items = vec![c.clone(), ext.clone(), b.clone()];
    let vector = compose(&pins, &items).await.unwrap();
    items.reverse();
    assert_eq!(vector, compose(&pins, &items).await.unwrap());
    assert_eq!(vector[&foreign], ext.candidate.sha);
    assert_eq!(
        git(
            main.path().unwrap(),
            &["log", "-1", "--format=%P", vector[&id].as_str()]
        ),
        format!("{} {}", b.candidate.sha, c.candidate.sha)
    );
    let mut d = Suite::prepare(
        root,
        &pins,
        vector,
        &items,
        vec![check(&main)],
        Some(24003.try_into().unwrap()),
    )
    .unwrap();
    // Schema 12 persisted the original feature UUID as "operation".
    let source = &d.sources[&id][&b.task];
    let receipt = serde_json::json!({
        "operation": b.run.id, "session": b.session, "candidate": b.candidate.sha,
    });
    assert_eq!(serde_json::to_value(source).unwrap(), receipt);
    assert_eq!(
        serde_json::from_value::<axiom_engine::parallel::Source>(receipt).unwrap(),
        *source
    );
    test(&mut d, &pins, &items).await.unwrap();
    assert_eq!(d.evidence[0].exit, Some(0), "{:?}", d.evidence[0]);
    assert!(d.evidence[0].output.contains("suite verified"));
    assert!(d.passed());
    let mut d: Suite = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    assert_eq!(
        test(&mut d, &pins, &items).await,
        Err(Failure::Invalid(Error::Stale))
    );
    assert!(current(&mut d, &pins, &items).await);
    let revised = writer(root, &main, &c.candidate.sha).await;
    let c2 = change(revised, &main, "C", "additional", "next revision").await;
    items[2] = c2;
    assert!(!current(&mut d, &pins, &items).await);
    assert!(d.stale);
    assert!(!d.passed());
    let new_tip = compose(&pins, &items).await.unwrap();
    let mut fresh = Suite::prepare(
        root,
        &pins,
        new_tip,
        &items,
        vec![check(&main)],
        Some(24004.try_into().unwrap()),
    )
    .unwrap();
    assert_ne!(fresh.vector, d.vector);
    assert_ne!(fresh.resources.output, d.resources.output);
    test(&mut fresh, &pins, &items).await.unwrap();
    assert_eq!(fresh.evidence[0].exit, Some(0));
    let copy = &fresh.copies[&foreign].check_path();
    fs::write(copy.join("intruder"), "bad").unwrap();
    let mut changed_copy = fresh.clone();
    assert!(!current(&mut changed_copy, &pins, &items).await);
    fs::remove_file(copy.join("intruder")).unwrap();
    assert!(!current(&mut changed_copy, &pins, &items).await);
    assert!(current(&mut fresh, &pins, &items).await);
    git(main.path().unwrap(), &["branch", "-f", "main", "other"]);
    assert!(!current(&mut fresh, &pins, &items).await);
    let path = main.path().unwrap();
    assert_eq!(git(path, &["show", ":contract"]), "staged");
    assert_eq!(fs::read(path.join("contract")).unwrap(), b"unstaged");
    assert_eq!(fs::read(path.join("secret")).unwrap(), b"untracked");
}

#[tokio::test]
async fn conflict_only_prevents_affected_join_and_keeps_both_tips() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &dunce::canonicalize(tmp.path()).unwrap();
    let p = fixture(root, "Repo α").await;
    let pins = Pins::from([(p.repository.id, p.clone())]);
    let mut edits = vec![];
    for (task, data) in [("B", "left"), ("C", "right")] {
        edits.push(change(writer(root, &p, &p.base).await, &p, task, "contract", data).await);
    }
    let failed = compose(&pins, &edits).await;
    assert_eq!(
        failed,
        Err(Failure::Conflict {
            repository: p.repository.id,
            left: edits[0].candidate.sha.clone(),
            right: edits[1].candidate.sha.clone()
        })
    );
    for edit in &edits {
        assert_eq!(Git.inspect(&edit.run).await.unwrap(), edit.candidate);
    }
    let unaffected = change(writer(root, &p, &p.base).await, &p, "X", "extra", "ok").await;
    assert_eq!(
        compose(&pins, std::slice::from_ref(&unaffected))
            .await
            .unwrap()[&p.repository.id],
        unaffected.candidate.sha
    );
}

#[tokio::test]
async fn late_conflict_retains_the_intermediate_merge_and_never_replaces_a_ref() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &dunce::canonicalize(tmp.path()).unwrap();
    let p = fixture(root, "Late conflict").await;
    let dir = p.path().unwrap();
    let pins = Pins::from([(p.repository.id, p.clone())]);
    let mut edits = Vec::new();
    for (task, file, value) in [
        ("B", "contract", "left"),
        ("C", "extra", "ok"),
        ("E", "contract", "right"),
    ] {
        edits.push(change(writer(root, &p, &p.base).await, &p, task, file, value).await);
    }
    let left = compose(&pins, &edits[..2]).await.unwrap()[&p.repository.id].clone();
    assert!(edits.iter().all(|edit| edit.candidate.sha != left));
    let right = edits[2].candidate.sha.clone();
    let expected = Failure::Conflict {
        repository: p.repository.id,
        left: left.clone(),
        right: right.clone(),
    };
    for _ in 0..2 {
        assert_eq!(compose(&pins, &edits).await.unwrap_err(), expected);
        for tip in [&left, &right] {
            let name = format!("refs/axiom/conflicts/{tip}");
            assert_eq!(
                git(dir, &["show-ref", "--hash", "--verify", &name]),
                tip.as_str()
            );
        }
    }
    // Only prune this test's private repository, with all writers stopped.
    git(dir, &["prune", "--expire=now"]);
    for tip in [&left, &right] {
        assert_eq!(git(dir, &["cat-file", "-t", tip.as_str()]), "commit");
    }
    let name = format!("refs/axiom/conflicts/{left}");
    git(dir, &["update-ref", &name, p.base.as_str(), left.as_str()]);
    assert_eq!(
        compose(&pins, &edits).await,
        Err(Failure::Invalid(Error::Git))
    );
    assert_eq!(git(dir, &["rev-parse", &name]), p.base.as_str());
    // Exercise both an existing target and a dangling symbolic reference.
    // Git 2.43 would replace the latter on a create-only update.
    for target in ["refs/heads/main", "refs/heads/missing"] {
        git(dir, &["symbolic-ref", &name, target]);
        assert_eq!(
            compose(&pins, &edits).await,
            Err(Failure::Invalid(Error::Git))
        );
        assert_eq!(git(dir, &["symbolic-ref", "--no-recurse", &name]), target);
    }
    assert_eq!(git(dir, &["rev-parse", "refs/heads/main"]), p.base.as_str());
    assert!(git(dir, &["for-each-ref", "refs/heads/missing"]).is_empty());
    for edit in &edits {
        assert_eq!(Git.inspect(&edit.run).await.unwrap(), edit.candidate);
    }
}

#[tokio::test]
async fn interrupted_checkout_cannot_be_recreated_or_launder_untracked_files_or_wrong_session() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &dunce::canonicalize(tmp.path()).unwrap();
    let p = fixture(root, "Progetto").await;
    let pins = Pins::from([(p.repository.id, p.clone())]);
    let mut run = writer(root, &p, &p.base).await;
    let saved = serde_json::to_string(&run).unwrap();
    run = serde_json::from_str(&saved).unwrap();
    assert_eq!(Git.create(&run).await, Err(Error::Collision));
    Git.verify(&run).await.unwrap();
    let mut edit = change(run, &p, "A", "contract", "v2").await;
    for _ in 0..2 {
        assert_eq!(Git.inspect(&edit.run).await.unwrap(), edit.candidate);
    }
    fs::write(edit.run.path.join("unsaved"), "private").unwrap();
    assert_eq!(Git.clean(&edit.run).await, Err(Error::Dirty));
    assert_eq!(
        compose(&pins, std::slice::from_ref(&edit)).await,
        Err(Failure::Invalid(Error::Dirty))
    );
    fs::remove_file(edit.run.path.join("unsaved")).unwrap();
    edit.session.turn = TurnId("other".into());
    assert_eq!(
        compose(&pins, std::slice::from_ref(&edit)).await,
        Err(Failure::Invalid(Error::InvalidCandidate))
    );
    let mut foreign = edit.run.clone();
    foreign.id = "12345678-2222-4333-a444-555555555555".parse().unwrap();
    assert_eq!(Git.verify(&foreign).await, Err(Error::Unowned));
    assert!(edit.run.path.exists());
}

#[tokio::test]
async fn one_intent_runs_one_command_and_a_changed_copy_blocks_follow_up() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &dunce::canonicalize(tmp.path()).unwrap();
    let mut repo = fixture(root, "Commands").await;
    let id = repo.repository.id;
    let program = python();
    let commands = [
        format!(
            r#"{program} -c "import os,pathlib; assert 'AXIOM_TEST_PORT' not in os.environ; pathlib.Path(os.environ['AXIOM_TEST_DB']).touch(exist_ok=False)""#
        ),
        format!(
            r#"{program} -c "import os,pathlib; p=pathlib.Path(os.environ['AXIOM_TEST_DB']); assert p.exists(); p.write_text('done')""#
        ),
        format!(r#"{program} -c "open('contract', 'w').write('dirty')""#),
    ];
    repo.repository.registration.checks = commands.to_vec();
    let pins = Pins::from([(id, repo.clone())]);
    let vector = compose(&pins, &[]).await.unwrap();
    let checks = commands
        .into_iter()
        .map(|command| Check {
            command,
            ..check(&repo)
        })
        .collect();
    let mut suite = Suite::prepare(root, &pins, vector, &[], checks, None).unwrap();
    let db = suite.resources.output.join("test.sqlite3");
    materialize(&suite, &pins, &[]).await.unwrap();
    assert!(!db.exists());
    assert_eq!(
        materialize(&suite, &pins, &[]).await,
        Err(Failure::Invalid(Error::Collision))
    );
    check_next(&mut suite, &pins, &[]).await.unwrap();
    assert_eq!(suite.evidence.len(), 1);
    assert_eq!(suite.evidence[0].exit, Some(0), "{:?}", suite.evidence[0]);
    assert_eq!(fs::read(&db).unwrap(), b"");
    let mut suite: Suite = serde_json::from_str(&serde_json::to_string(&suite).unwrap()).unwrap();
    check_next(&mut suite, &pins, &[]).await.unwrap();
    assert_eq!(suite.evidence.len(), 2);
    assert_eq!(fs::read(&db).unwrap(), b"done");
    assert!(!suite.passed());
    assert_eq!(
        check_next(&mut suite, &pins, &[]).await,
        Err(Failure::Invalid(Error::Stale))
    );
    assert!(suite.stale && suite.evidence[2].checkout_changed);
    assert_eq!(
        check_next(&mut suite, &pins, &[]).await,
        Err(Failure::Invalid(Error::Stale))
    );
    assert_eq!(suite.evidence.len(), 3);
    assert_eq!(
        fs::read(repo.path().unwrap().join("contract")).unwrap(),
        b"unstaged"
    );
}

#[tokio::test]
async fn writer_sees_only_scoped_inputs_and_private_outputs_at_the_composed_base() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &dunce::canonicalize(tmp.path()).unwrap();
    let main = fixture(root, "Backend").await;
    let other = fixture(root, "Contract").await;
    let id = main.repository.id;
    let foreign = other.repository.id;
    let pins = Pins::from([(id, main.clone()), (foreign, other.clone())]);
    let inputs = [
        change(
            writer(root, &main, &main.base).await,
            &main,
            "A",
            "contract",
            "v2",
        )
        .await,
        change(
            writer(root, &other, &other.base).await,
            &other,
            "C",
            "contract",
            "v3",
        )
        .await,
    ];
    let vector = compose(&pins, &inputs).await.unwrap();
    let port = Some(24005.try_into().unwrap());
    let mut suite = Suite::prepare(root, &pins, vector, &inputs, vec![], port).unwrap();
    materialize(&suite, &pins, &inputs).await.unwrap();
    assert!(current(&mut suite, &pins, &inputs).await);
    let adapter = WriterGit(&suite, id);
    assert!(matches!(
        adapter.resolve(other.path().unwrap(), root).await,
        Err(Error::Destination)
    ));
    let loc = adapter.resolve(main.path().unwrap(), root).await.unwrap();
    assert_eq!(loc.base, inputs[0].candidate.sha.as_str());
    let run = writer(root, &main, &suite.vector[&id]).await;
    fs::write(run.path.join("backend"), "v2").unwrap();
    adapter.commit(&run).await.unwrap();
    let script = r#"
from pathlib import Path
import tempfile, os, sys
assert Path('contract').read_text() == Path('backend').read_text() == 'v2'
assert {key.upper() for key in os.environ if key.startswith("AXIOM_REPO_")} == {k.upper() for k in sys.argv[1:]}
assert Path(os.environ[sys.argv[1]]) == Path.cwd()
assert (Path(os.environ[sys.argv[2]]) / 'contract').read_text() == 'v3'
assert int(os.environ['AXIOM_TEST_PORT']) == 24005
db = Path(os.environ['AXIOM_TEST_DB'])
db.touch(exist_ok=False)
assert Path(tempfile.gettempdir()) == db.parent / 'tmp'
assert Path(os.environ["CARGO_TARGET_DIR"]) == db.parent / 'target'
"#;
    let key = |id: RepositoryId| format!("AXIOM_REPO_{}", id.to_string().replace('-', "_"));
    let command = TestCommand {
        program: python().into(),
        args: vec!["-c".into(), script.into(), key(id), key(foreign)],
    };
    let evidence = adapter.test(&run, &command).await.unwrap();
    assert_eq!(evidence.exit, Some(0), "{evidence:?}");
    assert!(!evidence.checkout_changed);
    assert!(
        Resources::for_run(&run, port)
            .output
            .join("test.sqlite3")
            .is_file()
    );
    assert!(!suite.resources.output.join("test.sqlite3").exists());
    assert!(current(&mut suite, &pins, &inputs).await);
    fs::write(
        suite.copies[&foreign].check_path().join("private-cache"),
        "unversioned",
    )
    .unwrap();
    assert!(!current(&mut suite, &pins, &inputs).await);
}

#[tokio::test]
async fn superseded_edits_do_not_create_spurious_conflicts() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &dunce::canonicalize(tmp.path()).unwrap();
    let p = fixture(root, "History").await;
    let pins = Pins::from([(p.repository.id, p.clone())]);
    let first = change(writer(root, &p, &p.base).await, &p, "A", "contract", "v2").await;
    let second = change(writer(root, &p, &p.base).await, &p, "B", "contract", "v3").await;
    let final_edit = change(
        writer(root, &p, &first.candidate.sha).await,
        &p,
        "Z",
        "contract",
        "v3",
    )
    .await;
    let items = [first, second, final_edit];
    let all = compose(&pins, &items).await.unwrap();
    assert_eq!(all, compose(&pins, &items[1..]).await.unwrap());
    assert_eq!(
        git(
            p.path().unwrap(),
            &["show", &format!("{}:contract", all[&p.repository.id])]
        ),
        "v3"
    );
}

#[tokio::test]
async fn registered_branch_remains_usable_with_an_unborn_source_head() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &dunce::canonicalize(tmp.path()).unwrap();
    let repo = fixture(root, "Unborn HEAD").await;
    let source = repo.path().unwrap();
    // Preserve the dirty index and working tree while moving HEAD to an
    // unrelated branch with no commits.
    git(source, &["symbolic-ref", "HEAD", "refs/heads/scratch"]);
    let id = repo.repository.id;
    let pins = Pins::from([(id, pin(&repo.repository).await.unwrap())]);
    let vector = compose(&pins, &[]).await.unwrap();
    let suite = Suite::prepare(root, &pins, vector, &[], vec![], None).unwrap();
    materialize(&suite, &pins, &[]).await.unwrap();
    let adapter = WriterGit(&suite, id);
    let location = adapter.resolve(source, root).await.unwrap();
    assert_eq!(location.base, repo.base.as_str());
    assert!(matches!(
        adapter.resolve(source, source).await,
        Err(Error::InvalidInput)
    ));
    let run = repo
        .writer(&location.root, location.base.try_into().unwrap())
        .unwrap();
    adapter.create(&run).await.unwrap();
    adapter.verify(&run).await.unwrap();
    assert_eq!(fs::read(run.path.join("contract")).unwrap(), b"v1");
    assert_eq!(git(source, &["symbolic-ref", "HEAD"]), "refs/heads/scratch");
    assert_eq!(git(source, &["show", ":contract"]), "staged");
    assert_eq!(fs::read(source.join("contract")).unwrap(), b"unstaged");
    assert!(matches!(Git.resolve(source, root).await, Err(Error::Git)));
}

#[cfg(unix)]
#[tokio::test]
async fn successful_leader_with_a_live_helper_cannot_confirm_a_check() {
    use tokio::time::{Duration, sleep, timeout};
    let tmp = tempfile::tempdir().unwrap();
    let root = &dunce::canonicalize(tmp.path()).unwrap();
    let mut repo = fixture(root, "Helper").await;
    repo.repository.registration.checks = vec!["python3 -B helper.py".into()];
    let script = r#"
from pathlib import Path
import os, time
if os.fork():
    os._exit(0)
out = Path(os.environ["TMPDIR"])
(out/"started").touch()
os.close(1)
os.close(2)
for _ in range(500):
    if (out/"release").exists():
        break
    time.sleep(.01)
(out/"finished").touch()
os._exit(0)
"#;
    let items = [change(
        writer(root, &repo, &repo.base).await,
        &repo,
        "A",
        "helper.py",
        script,
    )
    .await];
    let pins = Pins::from([(repo.repository.id, repo.clone())]);
    let vector = compose(&pins, &items).await.unwrap();
    let mut suite = Suite::prepare(root, &pins, vector, &items, vec![check(&repo)], None).unwrap();
    materialize(&suite, &pins, &items).await.unwrap();
    let result = check_next(&mut suite, &pins, &items).await;
    let dir = suite.resources.output.join("tmp");
    assert!(dir.join("started").exists() && !dir.join("finished").exists());
    fs::write(dir.join("release"), "").unwrap();
    timeout(Duration::from_secs(5), async {
        while !dir.join("finished").exists() {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(result, Err(Failure::Invalid(Error::Uncertain)));
    assert!(suite.evidence.is_empty() && !suite.passed());
}

//! Installed engine protocol with a synthetic CLI. No provider or network.
#![cfg(target_os = "linux")]
mod common;

use axiom_background::{
    Client,
    setup::{Action, Diagnostics, Service, ServiceFailure as Failure, WorkerPaths},
    workflows::{Command, Reply},
};
use axiom_engine::{ids::RequestId, provider::DiscoveryError};
use common::{Host, connect};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command as Process,
};

fn script(path: &Path, content: &str) {
    fs::write(path, format!("#!/bin/sh\nset -eu\n{content}")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn tools(root: &Path) -> WorkerPaths {
    let t3 = root.join("test t3");
    let codex = root.join("codex");
    let home = root.join("Profilo dedicato è");
    script(
        &t3,
        r#"
case "$*" in
 --version) echo 't3 v0.1.16';;
 --help) printf 'SUBCOMMANDS\n  thread\n';;
 'thread --help') printf 'SUBCOMMANDS\n  start\n  list\n  send\n  show\n';;
 'thread '*" --help") printf 't3 thread %s [flags]\nFLAGS\n  --json\n  --project\n' "$2";;
 'thread list --project 00000000-0000-0000-0000-000000000000 --json')
    if test -f "$T3CODE_HOME/live"; then echo '[]'; else
        echo 'No running T3 Code server uses test. Start T3 Code, then retry.' >&2; exit 1
    fi;;
 'project add --help') printf 't3 project add [flags]\nFLAGS\n  --title\n';;
 'project add '*)
    test "$3" = "$HOME/Axiom/planning-${5#Axiom-}" && test "$4" = "--title" || exit 2
    test -d "$3" && test -z "$(ls -A "$3")" || exit 2
    echo "$5" >> "$HOME/registrations"
    test ! -f "$HOME/lose-receipt" || exit 1
    echo "Added project 00000000-0000-0000-0000-000000000033 ($5) at $3.";;
 'policy show')
    if test -f "$T3CODE_HOME/live"; then
        echo "No managed policy on this machine. Every setting belongs to the user. The running server (pid $(cat "$T3CODE_HOME/live"), started today) runs without a policy, as installed."
    else echo 'No T3 Code server is running'; fi;;
 'serve --host 127.0.0.1')
    mkdir -p "$T3CODE_HOME/userdata"
    trap 'rm "$T3CODE_HOME/live"; exit 0' TERM
    echo "$$" > "$T3CODE_HOME/live"
    echo x >> "$T3CODE_HOME/count"
    while :; do sleep .05; done;;
 *) echo "unexpected" >> "$HOME/unexpected"; exit 2;;
esac"#,
    );
    script(
        &root.join("codex.js"),
        r#"
case "$*" in
 --version) echo 'codex-cli 0.178.0';;
 'login status')
    test -z "${OPENAI_API_KEY:-}" && test -z "${CODEX_API_KEY:-}" || exit 1
    test -f "$HOME/sign-in" || exit 1
    if (echo altered > "$HOME/.codex/auth.json") 2>/dev/null; then exit 1; fi
    echo 'Logged in using ChatGPT' >&2;;
 *) echo "unexpected" >> "$HOME/unexpected"; exit 2;;
esac"#,
    );
    symlink("codex.js", &codex).unwrap();
    WorkerPaths { home, t3, codex }
}

fn host(profile: &Path) -> Process {
    let mut cmd = Process::new(env!("CARGO_BIN_EXE_axiom-background"));
    cmd.arg("--axiom-engine")
        .arg(profile)
        .env_clear()
        .env("OPENAI_API_KEY", "fixture")
        .env("CODEX_API_KEY", "fixture")
        .env("HOME", profile.parent().unwrap())
        .env("PATH", "/usr/bin:/bin");
    cmd
}

async fn inspect(client: &Client) -> Diagnostics {
    let Reply::Discovery(_, checks) = client.workflow(Command::Discover).await.unwrap() else {
        panic!("missing discovery")
    };
    checks
}

async fn run(client: &Client, revision: RequestId, action: Action) -> Result<(), Failure> {
    let Reply::Service(result) = client
        .workflow(Command::Service(revision, action))
        .await
        .unwrap()
    else {
        panic!("missing receipt")
    };
    result
}

async fn quit(client: Client, mut owner: Host) {
    client.quit(&client.status().await.unwrap()).await.unwrap();
    client.wait_for_shutdown().await.unwrap();
    assert!(owner.0.wait().unwrap().success());
}

struct Setup {
    root: tempfile::TempDir,
    profile: PathBuf,
    owner: Host,
    client: Client,
    paths: WorkerPaths,
}

async fn fixture() -> Setup {
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let profile = root.path().join("Axiom");
    let paths = tools(root.path());
    let owner = Host(host(&profile).spawn().unwrap());
    let client = connect(&profile).await;
    Setup {
        root,
        profile,
        owner,
        client,
        paths,
    }
}

#[tokio::test]
async fn first_save_is_private_single_use_and_reopens_without_overrides() {
    let Setup {
        root,
        profile,
        owner,
        client,
        paths,
    } = fixture().await;
    let checks = inspect(&client).await;
    assert_eq!(checks.service, Service::NeedProfile);
    assert_eq!(
        checks.configuration.paths.home,
        root.path().join("Axiom-workers")
    );
    assert!(!checks.configuration.paths.home.exists());
    assert!(!paths.home.exists());
    let other = connect(&profile).await;
    let action = Action::Save(paths.clone());
    let (a, b) = tokio::join!(
        run(&client, checks.revision, action.clone()),
        run(&other, checks.revision, action)
    );
    assert!(matches!(
        (a, b),
        (Ok(()), Err(Failure::Stale | Failure::Busy))
            | (Err(Failure::Stale | Failure::Busy), Ok(()))
    ));
    let file = profile.join("worker-v1.json");
    let saved = fs::read(&file).unwrap();
    for (path, mode) in [(&file, 0o600), (&paths.home, 0o700)] {
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            mode
        );
    }
    assert_eq!(
        run(&client, checks.revision, Action::Start).await,
        Err(Failure::Stale)
    );
    assert_eq!(
        run(
            &client,
            inspect(&client).await.revision,
            Action::Save(paths.clone())
        )
        .await,
        Err(Failure::Configuration)
    );
    assert_eq!(fs::read(&file).unwrap(), saved);
    quit(client, owner).await;

    let owner = Host(host(&profile).spawn().unwrap());
    let client = connect(&profile).await;
    let checks = inspect(&client).await;
    assert!(checks.configuration.saved);
    assert_eq!(checks.configuration.paths, paths);
    assert_eq!(checks.configuration.tools.codex.as_deref(), Some("0.178.0"));
    assert!(!paths.home.join("userdata").exists());
    quit(client, owner).await;

    let owner = Host(
        host(&profile)
            .env("AXIOM_T3_PATH", root.path().join("bad"))
            .spawn()
            .unwrap(),
    );
    let client = connect(&profile).await;
    assert!(matches!(
        client.workflow(Command::Discover).await.unwrap(),
        Reply::Discovery(Err(DiscoveryError::InvalidPath), _)
    ));
    assert_eq!(fs::read(file).unwrap(), saved);
    quit(client, owner).await;
}

#[tokio::test]
async fn unsafe_or_occupied_folders_and_existing_configuration_survive_untouched() {
    let Setup {
        root,
        profile,
        owner,
        client,
        paths,
    } = fixture().await;
    let shared = root.path().join("shared");
    fs::create_dir(&shared).unwrap();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o755)).unwrap();
    let occupied = root.path().join("occupied");
    fs::create_dir(&occupied).unwrap();
    fs::set_permissions(&occupied, fs::Permissions::from_mode(0o700)).unwrap();
    let data = occupied.join("settings.json");
    fs::write(&data, "private").unwrap();
    let link = root.path().join("alias");
    symlink(&occupied, &link).unwrap();
    for (home, problem) in [
        (link, Failure::Permissions),
        (occupied, Failure::Occupied),
        (shared, Failure::Permissions),
        (root.path().join(".codex"), Failure::InvalidHome),
        (root.path().join(".t3"), Failure::InvalidHome),
        (profile.join("nested"), Failure::InvalidHome),
        (PathBuf::from("relative"), Failure::InvalidHome),
    ] {
        let config = WorkerPaths {
            home,
            ..paths.clone()
        };
        assert_eq!(
            run(
                &client,
                inspect(&client).await.revision,
                Action::Save(config)
            )
            .await,
            Err(problem)
        );
    }
    assert_eq!(fs::read_to_string(data).unwrap(), "private");
    let file = profile.join("worker-v1.json");
    fs::write(&file, "existing").unwrap();
    assert_eq!(
        run(
            &client,
            inspect(&client).await.revision,
            Action::Save(paths.clone())
        )
        .await,
        Err(Failure::Configuration)
    );
    assert!(!paths.home.exists());
    assert_eq!(fs::read_to_string(file).unwrap(), "existing");
    quit(client, owner).await;
}

#[tokio::test]
#[ignore = "requires Linux Bubblewrap temporary overlays and no system Codex policy"]
async fn isolated_service_refuses_missing_login_then_reconnects_and_stops_once() {
    let Setup {
        root,
        profile,
        owner,
        client,
        paths,
    } = fixture().await;
    run(
        &client,
        inspect(&client).await.revision,
        Action::Save(paths.clone()),
    )
    .await
    .unwrap();
    let check = inspect(&client).await;
    assert_eq!(check.service, Service::CanStart);
    assert_eq!(
        run(&client, check.revision, Action::Start).await,
        Err(Failure::Login)
    );
    assert!(!paths.home.join("count").exists());
    fs::write(root.path().join("sign-in"), "fixture").unwrap();
    let account = root.path().join(".codex");
    fs::create_dir(&account).unwrap();
    let auth = root.path().join("external fixture");
    symlink(&auth, account.join("auth.json")).unwrap();
    assert_eq!(
        run(&client, inspect(&client).await.revision, Action::Start).await,
        Err(Failure::Login)
    );
    assert!(!auth.exists());
    fs::write(&auth, "preserved").unwrap();
    let revision = inspect(&client).await.revision;
    run(&client, revision, Action::Start).await.unwrap();
    drop(client);
    let client = connect(&profile).await;
    let owned = inspect(&client).await;
    assert_eq!(owned.service, Service::Owned);
    assert_eq!(owned.worker_slots, Some(5));
    assert_eq!(
        run(&client, revision, Action::Stop).await,
        Err(Failure::Stale)
    );
    run(&client, owned.revision, Action::Stop).await.unwrap();
    assert_eq!(
        run(&client, owned.revision, Action::Stop).await,
        Err(Failure::Stale)
    );
    assert!(!paths.home.join("live").exists());
    assert_eq!(inspect(&client).await.service, Service::CanStart);
    assert_eq!(fs::read_to_string(paths.home.join("count")).unwrap(), "x\n");
    assert_eq!(fs::read_to_string(auth).unwrap(), "preserved");
    assert!(!root.path().join("unexpected").exists());
    quit(client, owner).await;
}

#[tokio::test]
async fn planning_registration_is_scoped_and_never_repeated_on_a_lost_receipt() {
    use axiom_background::workflows::BindingError;
    use axiom_engine::catalog::{Change, Registration, Target};
    use axiom_infrastructure::SqliteJournal;
    for lose in [false, true] {
        let Setup {
            root,
            profile,
            owner,
            client,
            paths,
        } = fixture().await;
        let dir = root.path();
        let db = SqliteJournal::open(&profile).await.unwrap();
        let checkout = dir.join("original checkout");
        assert!(
            Process::new("git")
                .args(["init", "-q", "-b", "main"])
                .arg(&checkout)
                .status()
                .unwrap()
                .success()
        );
        fs::write(checkout.join("private"), "unchanged").unwrap();
        let project = db
            .change_catalog(0, Change::Create("Sample".into(), None))
            .await
            .unwrap()
            .projects[0]
            .id;
        let catalog = db
            .change_catalog(
                1,
                Change::Attach(
                    project,
                    Registration {
                        profile: None,
                        target: Target::Local(checkout.clone()),
                        base: "main".into(),
                        checks: vec!["git status".into()],
                    },
                ),
            )
            .await
            .unwrap();
        let revision = catalog.revision;
        // A registered checkout remains protected while Git metadata is missing.
        fs::rename(checkout.join(".git"), checkout.join("other")).unwrap();
        let forbidden = WorkerPaths {
            home: checkout.join("workers"),
            ..paths.clone()
        };
        assert_eq!(
            run(
                &client,
                inspect(&client).await.revision,
                Action::Save(forbidden.clone())
            )
            .await,
            Err(Failure::InvalidHome)
        );
        assert!(!forbidden.home.exists());
        fs::rename(checkout.join("other"), checkout.join(".git")).unwrap();
        let bind = async |rev| {
            let Reply::Binding(result) = client
                .workflow(Command::BindPlanning(rev, project))
                .await
                .unwrap()
            else {
                panic!("missing binding response")
            };
            result
        };
        run(
            &client,
            inspect(&client).await.revision,
            Action::Save(paths.clone()),
        )
        .await
        .unwrap();
        let marker = profile.join(format!("planning-{project}"));
        assert_eq!(bind(revision).await, Err(BindingError::Unavailable));
        assert!(!marker.exists());
        fs::create_dir(paths.home.join("userdata")).unwrap();
        fs::write(paths.home.join("live"), "561").unwrap();
        fs::write(paths.home.join("axiom-worker-policy"),
            "axiom-single-worker-v2\n1\nNo managed policy on this machine. Every setting belongs to the user. The running server (pid 561, started today) runs without a policy, as installed.\n").unwrap();
        assert_eq!(bind(revision - 1).await, Err(BindingError::Changed));
        assert!(!marker.exists());
        if lose {
            fs::write(dir.join("lose-receipt"), "").unwrap();
        }
        let expected = if lose {
            Err(BindingError::Unconfirmed)
        } else {
            Ok(())
        };
        assert_eq!(bind(revision).await, expected);
        assert!(marker.is_dir());
        let next = db.catalog().await.unwrap();
        assert_eq!(
            next.projects[0].repositories,
            catalog.projects[0].repositories
        );
        assert_eq!(next.projects[0].name, "Sample");
        assert_eq!(next.projects[0].local_t3.is_some(), !lose);
        assert_eq!(
            bind(next.revision).await,
            Err(if lose {
                BindingError::Unconfirmed
            } else {
                BindingError::Changed
            })
        );
        assert_eq!(
            fs::read_to_string(dir.join("registrations")).unwrap(),
            format!("Axiom-{project}\n")
        );
        assert!(!dir.join("unexpected").exists());
        assert_eq!(
            fs::read_to_string(checkout.join("private")).unwrap(),
            "unchanged"
        );
        db.close().await;
        quit(client, owner).await;
    }
}

#[tokio::test]
async fn worker_home_rejects_git_ancestors_aliases_and_later_repository_changes() {
    let Setup {
        root,
        profile,
        owner,
        client,
        mut paths,
    } = fixture().await;
    let checkout = root.path().join("checkout");
    fs::create_dir(&checkout).unwrap();
    fs::set_permissions(&checkout, fs::Permissions::from_mode(0o700)).unwrap();
    let alias = root.path().join("alias");
    symlink(&checkout, &alias).unwrap();
    fs::write(checkout.join(".git"), "gitdir: elsewhere").unwrap();
    for parent in [&checkout, &alias] {
        paths.home = parent.join("workers");
        assert_eq!(
            run(
                &client,
                inspect(&client).await.revision,
                Action::Save(paths.clone())
            )
            .await,
            Err(Failure::InvalidHome)
        );
        assert!(!paths.home.exists());
    }
    fs::remove_file(checkout.join(".git")).unwrap();
    paths.home = checkout.join("workers");
    run(
        &client,
        inspect(&client).await.revision,
        Action::Save(paths.clone()),
    )
    .await
    .unwrap();
    fs::create_dir(checkout.join(".git")).unwrap();
    assert_eq!(
        run(&client, inspect(&client).await.revision, Action::Start).await,
        Err(Failure::InvalidHome)
    );
    assert!(!paths.home.join("userdata").exists());
    assert!(profile.join("worker-v1.json").exists());
    quit(client, owner).await;
}

#[tokio::test]
async fn default_recovery_does_not_initialize_missing_homes_or_probe_a_malformed_save() {
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("Axiom");
    let paths = tools(root.path());
    let start = || {
        Host(
            host(&profile)
                .env("AXIOM_T3_PATH", &paths.t3)
                .spawn()
                .unwrap(),
        )
    };
    let owner = start();
    let client = connect(&profile).await;
    let Reply::Discovery(Ok((result, false)), _) =
        client.workflow(Command::Discover).await.unwrap()
    else {
        panic!("unexpected eligibility")
    };
    assert_eq!(result.server, axiom_engine::provider::Readiness::Unverified);
    assert!(!root.path().join(".t3").exists());
    quit(client, owner).await;
    script(&paths.t3, r#"echo probe > "$HOME/probed"; exit 1"#);
    let file = profile.join("worker-v1.json");
    fs::write(&file, b"invalid").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let owner = start();
    let client = connect(&profile).await;
    assert_eq!(
        inspect(&client).await.configuration.problem,
        Some(Failure::Configuration)
    );
    assert!(!root.path().join("probed").exists());
    quit(client, owner).await;
}

#[tokio::test]
#[ignore = "requires Linux Bubblewrap mounts"]
async fn initialized_default_service_is_visible_only_for_read_only_recovery() {
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("Axiom");
    let paths = tools(root.path());
    let home = root.path().join(".t3");
    fs::create_dir_all(home.join("userdata")).unwrap();
    fs::write(home.join("userdata/environment-id"), "fixture").unwrap();
    fs::write(home.join("live"), "561").unwrap();
    let script = fs::read_to_string(&paths.t3).unwrap().replace(
        "if test -f \"$T3CODE_HOME/live\"; then echo '[]';",
        r#"if test -f "$T3CODE_HOME/live"; then
        if (echo changed > "$T3CODE_HOME/live") 2>/dev/null; then exit 2; fi
        echo '[]';"#,
    );
    fs::write(&paths.t3, script).unwrap();
    let owner = Host(
        host(&profile)
            .env("AXIOM_T3_PATH", &paths.t3)
            .spawn()
            .unwrap(),
    );
    let client = connect(&profile).await;
    let Reply::Discovery(Ok((result, false)), diagnostics) =
        client.workflow(Command::Discover).await.unwrap()
    else {
        panic!("unexpected eligibility")
    };
    assert_eq!(result.server, axiom_engine::provider::Readiness::Ready);
    assert_eq!(diagnostics.service, Service::NeedProfile);
    assert_eq!(diagnostics.worker_slots, None);
    assert_eq!(fs::read_to_string(home.join("live")).unwrap(), "561");
    quit(client, owner).await;
}

#[tokio::test]
async fn moved_launchers_use_effective_overrides_without_changing_the_saved_home() {
    let Setup {
        root,
        profile,
        owner,
        client,
        paths,
    } = fixture().await;
    run(
        &client,
        inspect(&client).await.revision,
        Action::Save(paths.clone()),
    )
    .await
    .unwrap();
    quit(client, owner).await;
    let file = profile.join("worker-v1.json");
    let original = fs::read(&file).unwrap();
    let marker = paths.home.join(".axiom-worker-home");
    let identity = fs::read(&marker).unwrap();
    let moved = root.path().join("new installation");
    fs::create_dir(&moved).unwrap();
    let t3 = moved.join("t3");
    let codex = moved.join("codex");
    fs::rename(&paths.t3, &t3).unwrap();
    fs::rename(&paths.codex, &codex).unwrap();
    fs::rename(root.path().join("codex.js"), moved.join("codex.js")).unwrap();

    let owner = Host(host(&profile).spawn().unwrap());
    let client = connect(&profile).await;
    let Reply::Discovery(Err(DiscoveryError::InvalidPath), checks) =
        client.workflow(Command::Discover).await.unwrap()
    else {
        panic!("missing launcher must not fall back")
    };
    assert!(checks.configuration.saved);
    assert_eq!(checks.configuration.paths, paths);
    assert_eq!(checks.configuration.tools.codex, None);
    quit(client, owner).await;

    let owner = Host(
        host(&profile)
            .env("AXIOM_T3_PATH", &t3)
            .env("AXIOM_CODEX_PATH", &codex)
            .spawn()
            .unwrap(),
    );
    let client = connect(&profile).await;
    let Reply::Discovery(Ok((report, false)), checks) =
        client.workflow(Command::Discover).await.unwrap()
    else {
        panic!("expected replacement launchers")
    };
    assert_eq!(report.version, "0.1.16");
    assert!(checks.configuration.saved);
    assert_eq!(checks.configuration.problem, None);
    assert_eq!(checks.configuration.tools.codex.as_deref(), Some("0.178.0"));
    assert_eq!(
        checks.configuration.paths,
        WorkerPaths {
            home: paths.home,
            t3,
            codex
        }
    );
    quit(client, owner).await;
    assert_eq!(fs::read(file).unwrap(), original);
    assert_eq!(fs::read(marker).unwrap(), identity);
}

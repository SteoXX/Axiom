use axiom_engine::{
    catalog::{Change::*, Error, Registration, Target, Work},
    clarification::{self, Profile, ProjectId},
    feature,
    ids::RunId,
};
use axiom_infrastructure::{
    SqliteJournal,
    catalog::{CheckoutIssue, checkout_status, inspect_checkout},
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn git(root: &Path, args: &[&str]) -> Vec<u8> {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn repo(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.join("sub dir")).unwrap();
    git(&path, &["init", "-b", "main"]);
    git(
        &path,
        &["remote", "add", "origin", "https://example.invalid/repo"],
    );
    fs::write(path.join("draft"), "staged").unwrap();
    git(&path, &["add", "draft"]);
    fs::write(path.join("draft"), "unfinished").unwrap();
    fs::write(path.join("untracked"), "private").unwrap();
    path
}

fn local(root: &Path) -> Registration {
    Registration {
        profile: None,
        target: Target::Local(root.to_owned()),
        base: "main".into(),
        checks: vec!["cargo test --locked".into(), "cargo fmt --check".into()],
    }
}

fn saved(root: &Path) -> Vec<Vec<u8>> {
    vec![
        fs::read(root.join(".git/index")).unwrap(),
        fs::read(root.join(".git/config")).unwrap(),
        fs::read(root.join(".git/HEAD")).unwrap(),
        fs::read(root.join("draft")).unwrap(),
        fs::read(root.join("untracked")).unwrap(),
    ]
}

#[tokio::test]
async fn aliases_across_projects_repair_and_removal_preserve_user_work() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let source = repo(dir, "Città di prova α");
    let other = repo(dir, "Altra");
    let before = saved(&source);
    let db = SqliteJournal::open(dir).await.unwrap();
    let a = db
        .change_catalog(0, Create("A".into(), None))
        .await
        .unwrap()
        .projects[0]
        .id;
    let b = db
        .change_catalog(1, Create("B".into(), None))
        .await
        .unwrap()
        .projects[1]
        .id;
    let catalog = db
        .change_catalog(2, Attach(a, local(&source.join("sub dir"))))
        .await
        .unwrap();
    let first = &catalog.projects[0].repositories[0];
    assert_eq!(
        first.registration,
        local(&dunce::canonicalize(&source).unwrap())
    );
    let status = inspect_checkout(&first.registration.target).await.unwrap();
    assert!(status.dirty);
    assert_eq!(status.branch.as_deref(), Some("main"));
    let mut aliases = vec![source.join("sub dir").join(".."), source.clone()];
    #[cfg(unix)]
    {
        let link = dir.join("alias");
        std::os::unix::fs::symlink(&source, &link).unwrap();
        aliases.push(link);
    }
    #[cfg(windows)]
    {
        let link = dir.join("alias");
        if std::os::windows::fs::symlink_dir(&source, &link).is_ok() {
            aliases.push(link);
        }
    }
    let folded = dir.join("CITTÀ DI PROVA Α");
    if same_file::is_same_file(&folded, &source).unwrap_or_default() {
        aliases.push(folded);
    }
    for alias in aliases {
        assert_eq!(
            db.change_catalog(3, Attach(b, local(&alias))).await,
            Err(Error::Duplicate)
        );
    }
    assert_eq!(db.change_catalog(2, Remove(a)).await, Err(Error::Stale));
    assert_eq!(
        db.change_catalog(3, Attach(b, local(dir))).await,
        Err(Error::Checkout)
    );
    let catalog = db
        .change_catalog(3, Attach(a, local(&other)))
        .await
        .unwrap();
    let second = catalog.projects[0].repositories[1].id;
    db.change_catalog(4, Archive(a)).await.unwrap();
    assert_eq!(
        db.change_catalog(5, Attach(b, local(&source))).await,
        Err(Error::Duplicate)
    );
    db.change_catalog(5, Restore(a)).await.unwrap();
    assert_eq!(
        db.change_catalog(6, Update(a, first.id, local(&other)))
            .await,
        Err(Error::Duplicate)
    );
    let moved = dir.join("Spostato β");
    fs::rename(&source, &moved).unwrap();
    assert_eq!(
        inspect_checkout(&first.registration.target).await,
        Err(Error::Checkout)
    );
    let mut repaired = local(&moved);
    repaired.base = "release/1".into();
    repaired.checks = vec!["cargo test -p tool".into()];
    db.change_catalog(6, Update(a, first.id, repaired.clone()))
        .await
        .unwrap();
    db.change_catalog(7, Detach(a, second)).await.unwrap();
    db.close().await;
    let db = SqliteJournal::open(dir).await.unwrap();
    let catalog = db.catalog().await.unwrap();
    let repos = &catalog.project(a).unwrap().repositories;
    assert_eq!(repos.len(), 1);
    assert_eq!(repos[0].id, first.id);
    repaired.target = Target::Local(dunce::canonicalize(&moved).unwrap());
    assert_eq!(repos[0].registration, repaired);
    db.change_catalog(8, Remove(a)).await.unwrap();
    assert_eq!(saved(&moved), before);
    assert!(other.join(".git").exists());
    let catalog = db
        .change_catalog(9, Attach(b, local(&moved)))
        .await
        .unwrap();
    assert_eq!(catalog.projects.len(), 1);
    assert_ne!(catalog.project(b).unwrap().repositories[0].id, first.id);
}

#[tokio::test]
async fn linked_reference_is_opaque_and_never_opens_a_local_checkout() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let source = repo(dir, "local");
    let db = SqliteJournal::open(dir).await.unwrap();
    let a = db
        .change_catalog(0, Create("A".into(), None))
        .await
        .unwrap()
        .projects[0]
        .id;
    let linked = Registration {
        profile: None,
        target: Target::T3(source.to_str().unwrap().into()),
        ..local(&source)
    };
    let catalog = db
        .change_catalog(1, Attach(a, linked.clone()))
        .await
        .unwrap();
    let repo = &catalog.project(a).unwrap().repositories[0];
    assert_eq!(repo.registration, linked);
    assert_eq!(
        inspect_checkout(&repo.registration.target).await,
        Err(Error::Reference)
    );
    assert_eq!(
        db.change_catalog(2, Update(a, repo.id, local(&source)))
            .await,
        Err(Error::Reference)
    );
    assert_eq!(
        db.change_catalog(2, Attach(a, linked)).await,
        Err(Error::Duplicate)
    );
    db.change_catalog(2, Attach(a, local(&source)))
        .await
        .unwrap();
}

#[tokio::test]
async fn existing_active_work_survives_v4_migration_restart_and_missing_source() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let source = repo(dir, "active");
    let db = SqliteJournal::open(dir).await.unwrap();
    let t3 = ProjectId::parse(&RunId::new().to_string()).unwrap();
    let id = RunId::new();
    let mut feature = feature::Run {
        id: id.to_string().parse().unwrap(),
        profile: Profile::LocalCodex,
        revision: 1,
        repository: dunce::canonicalize(&source).unwrap(),
        base: "abc".into(),
        branch: "fixture".into(),
        path: dir.join("isolated"),
        phase: feature::Phase::Preparing,
        cancelled: false,
        project: None,
        binding: None,
        prompt_bytes: None,
        implementation: None,
        delivery: None,
    };
    let mut clarification = clarification::Run {
        id: RunId::new().to_string().parse().unwrap(),
        profile: Profile::LocalCodex,
        revision: 1,
        project: t3,
        thread: None,
        first: None,
        second: None,
        first_measurement: None,
        second_measurement: None,
        answer_key: None,
        phase: clarification::Phase::Launching,
    };
    feature::Journal::append(&db, &feature).await.unwrap();
    clarification::Journal::append(&db, &clarification)
        .await
        .unwrap();
    db.close().await;
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::raw_sql(include_str!("fixtures/before_v7.sql"))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql("DROP TABLE catalog; DROP TABLE planning; PRAGMA user_version=4")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    let db = SqliteJournal::open(dir).await.unwrap();
    let a = db
        .change_catalog(0, Create("A".into(), Some(t3)))
        .await
        .unwrap()
        .projects[0]
        .id;
    let catalog = db
        .change_catalog(1, Attach(a, local(&source)))
        .await
        .unwrap();
    let repo = catalog.project(a).unwrap().repositories[0].id;
    db.close().await;
    fs::rename(&source, dir.join("moved")).unwrap();
    let db = SqliteJournal::open(dir).await.unwrap();
    let catalog = db.catalog().await.unwrap();
    assert_eq!(catalog.active.len(), 2);
    assert!(
        catalog
            .active
            .iter()
            .any(|a| a.work == Work::Implementation(repo) && a.run == id)
    );
    assert_eq!(
        feature::Journal::current(&db).await.unwrap(),
        Some(feature.clone())
    );
    assert_eq!(
        clarification::Journal::current(&db).await.unwrap(),
        Some(clarification.clone())
    );
    for change in [
        Remove(a),
        Archive(a),
        Edit(a, "Rename".into(), None),
        Detach(a, repo),
        Update(a, repo, local(&dir.join("moved"))),
    ] {
        assert_eq!(db.change_catalog(2, change).await, Err(Error::Busy));
    }
    db.change_catalog(2, Edit(a, "Rename".into(), Some(t3)))
        .await
        .unwrap();
    feature.phase = feature::Phase::Collision;
    feature.revision += 1;
    feature::Journal::append(&db, &feature).await.unwrap();
    assert_eq!(db.change_catalog(3, Remove(a)).await, Err(Error::Busy));
    clarification.phase = clarification::Phase::Rejected;
    clarification.revision += 1;
    clarification::Journal::append(&db, &clarification)
        .await
        .unwrap();
    db.change_catalog(3, Remove(a)).await.unwrap();
    assert_eq!(feature::Journal::current(&db).await.unwrap(), Some(feature));
    assert_eq!(
        clarification::Journal::current(&db).await.unwrap(),
        Some(clarification)
    );
}

#[tokio::test]
async fn v5_plans_survive_upgrade_and_active_planning_blocks_only_its_project() {
    use axiom_engine::planning::{Generation, Input, Journal, Model, PlanId, Revision, State};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let db = SqliteJournal::open(dir).await.unwrap();
    let mut input: Input =
        serde_json::from_str(include_str!("../examples/planning/simple.json")).unwrap();
    let mut plan = Generation {
        id: PlanId::new(),
        revision: Revision::FIRST,
        sequence: 1,
        t3_project: ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap(),
        input: input.clone(),
        model: Model::SolMedium,
        protocol: Default::default(),
        workspace: None,
        binding: None,
        state: State::Launching,
    };
    db.append(&plan).await.unwrap();
    db.close().await;
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::raw_sql(include_str!("fixtures/before_v7.sql"))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql("DROP TABLE catalog; PRAGMA user_version=5")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    let db = SqliteJournal::open(dir).await.unwrap();
    assert_eq!(db.generation(input.run).await.unwrap(), Some(plan.clone()));
    let original = input.project;
    let pending = db.catalog().await.unwrap();
    assert!(pending.active.is_empty());
    assert_eq!(pending.unassigned[0].run, input.run);
    let restored = db
        .change_catalog(0, Recover(original, "A".into()))
        .await
        .unwrap();
    assert_eq!(restored.active[0].run, input.run);
    assert!(restored.unassigned.is_empty());
    assert_eq!(
        db.change_catalog(1, Remove(original)).await,
        Err(Error::Busy)
    );
    plan.sequence += 1;
    plan.state = State::Interrupted;
    db.append(&plan).await.unwrap();
    plan.sequence = 1;
    plan.state = State::Launching;
    let a = original;
    let b = db
        .change_catalog(1, Create("B".into(), None))
        .await
        .unwrap()
        .projects[1]
        .id;
    input.run = RunId::new();
    input.project = a;
    input.repositories[0].project = a;
    plan.id = PlanId::new();
    plan.input = input;
    db.append(&plan).await.unwrap();
    db.close().await;
    let db = SqliteJournal::open(dir).await.unwrap();
    let catalog = db.catalog().await.unwrap();
    assert_eq!(catalog.active.len(), 1);
    assert_eq!(catalog.active[0].work, Work::Planning);
    assert_eq!(catalog.active[0].run, plan.input.run);
    assert_eq!(db.change_catalog(2, Remove(a)).await, Err(Error::Busy));
    db.change_catalog(2, Remove(b)).await.unwrap();
    plan.state = State::Interrupted;
    plan.sequence += 1;
    db.append(&plan).await.unwrap();
    db.change_catalog(3, Remove(a)).await.unwrap();
    assert_eq!(db.generation(plan.input.run).await.unwrap(), Some(plan));
}

#[tokio::test]
async fn local_changes_remain_visible_when_git_hides_untracked_files() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-b", "main"]);
    git(dir.path(), &["config", "status.showUntrackedFiles", "no"]);
    let target = Target::Local(dunce::canonicalize(dir.path()).unwrap());
    assert!(!inspect_checkout(&target).await.unwrap().dirty);
    fs::write(dir.path().join("notes"), "unsaved work").unwrap();
    assert!(inspect_checkout(&target).await.unwrap().dirty);
}

#[cfg(unix)]
async fn check_denied_metadata(target: &Target, path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    let metadata = fs::metadata(path).unwrap();
    let permissions = metadata.permissions();
    assert!(checkout_status(target).await.is_ok());
    fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
    let access = if metadata.is_dir() {
        fs::read_dir(path).map(drop)
    } else {
        fs::File::open(path).map(drop)
    };
    let status = checkout_status(target).await;
    fs::set_permissions(path, permissions).unwrap();
    // Privileged users can still read mode-000 metadata.
    if access.is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied) {
        assert_eq!(status, Err(CheckoutIssue::Permission));
    }
    assert!(checkout_status(target).await.is_ok());
}

#[cfg(unix)]
#[tokio::test]
async fn readable_checkout_with_inaccessible_git_metadata_reports_permission() {
    let tmp = tempfile::tempdir().unwrap();
    let path = dunce::canonicalize(repo(tmp.path(), "accessible")).unwrap();
    let marker = path.join(".git");
    let target = Target::Local(path);
    check_denied_metadata(&target, &marker).await;
    check_denied_metadata(&target, &marker.join("HEAD")).await;
}

#[tokio::test]
async fn status_supports_a_git_worktree_file_marker() {
    let tmp = tempfile::tempdir().unwrap();
    let path = repo(tmp.path(), "source");
    git(
        &path,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-m",
            "seed",
        ],
    );
    let sibling = tmp.path().join("sibling");
    git(
        &path,
        &[
            "worktree",
            "add",
            "--detach",
            sibling.to_str().unwrap(),
            "HEAD",
        ],
    );
    assert!(sibling.join(".git").is_file());
    let target = Target::Local(dunce::canonicalize(&sibling).unwrap());
    let checkout = checkout_status(&target).await.unwrap();
    assert!(checkout.branch.is_none());
    assert!(!checkout.dirty);
    #[cfg(unix)]
    {
        let marker = sibling.join(".git");
        let metadata = dunce::canonicalize(path.join(".git/worktrees/sibling")).unwrap();
        for pointer in [
            metadata.clone(),
            PathBuf::from("../source/.git/worktrees/sibling"),
        ] {
            fs::write(&marker, format!("gitdir: {}\n", pointer.display())).unwrap();
            check_denied_metadata(&target, &marker).await;
            check_denied_metadata(&target, &metadata).await;
            check_denied_metadata(&target, &metadata.join("HEAD")).await;
        }
    }
}

#[tokio::test]
async fn reject_oversized_and_multiline_git_markers_before_status() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let target = Target::Local(root.to_owned());
    for bytes in [
        "gitdir: missing\nsecond line".to_owned(),
        "gitdir: ".to_owned() + &"x".repeat(256 * 1024),
    ] {
        fs::write(root.join(".git"), bytes).unwrap();
        assert_eq!(
            checkout_status(&target).await,
            Err(CheckoutIssue::Unavailable)
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn reject_special_files_in_place_of_git_marker_or_head() {
    use std::os::unix::net::UnixListener;

    let tmp = tempfile::tempdir().unwrap();
    for path in [".git", ".git/HEAD"] {
        let root = tmp
            .path()
            .join(if path == ".git" { "marker" } else { "head" });
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let _listener = UnixListener::bind(file).unwrap();
        assert_eq!(
            checkout_status(&Target::Local(root)).await,
            Err(CheckoutIssue::Unavailable)
        );
    }
}

#[tokio::test]
async fn verification_profile_survives_restart_but_changed_inputs_need_consent() {
    use axiom_engine::checks::{Availability, CheckId, Definition, Kind};
    use axiom_infrastructure::{check_profiles, discovery};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let source = repo(dir, "Profile è");
    let script = source.join("sub dir/check.py");
    fs::write(&script, "print('a')").unwrap();
    let mut profile = discovery::scan(&source, &false.into()).unwrap();
    let mut registration = local(&source);
    let mut check = Definition {
        id: CheckId("custom".into()),
        name: "Custom".into(),
        origin: "operator".into(),
        command: "python3 -B check.py".into(),
        cwd: "sub dir".into(),
        paths: vec![],
        prerequisites: vec![],
        platforms: vec![],
        kind: Kind::Custom,
        dependencies: vec![],
        timeout_secs: 5,
        approved: false,
        required: true,
        availability: Availability::Suggested,
    };
    profile.checks = vec![check.clone()];
    assert!(!profile.valid());
    check.approved = true;
    profile.checks = vec![check.clone()];
    assert!(profile.valid());
    check.id = CheckId("second".into());
    check.command = "python3  -B check.py".into();
    profile.checks.push(check);
    assert!(!profile.valid());
    profile.checks.pop();
    registration.checks = profile.commands();
    registration.profile = Some(profile);
    let db = SqliteJournal::open(dir).await.unwrap();
    let id = db
        .change_catalog(0, Create("Profiles".into(), None))
        .await
        .unwrap()
        .projects[0]
        .id;
    let saved = db
        .change_catalog(1, Attach(id, registration))
        .await
        .unwrap();
    let repository = &saved.projects[0].repositories[0];
    let approved = repository.registration.profile.as_ref().unwrap();
    assert_eq!(approved.revision, 2);
    assert!(approved.inputs.contains_key("sub dir/check.py"));
    db.close().await;
    let db = SqliteJournal::open(dir).await.unwrap();
    assert_eq!(db.catalog().await.unwrap(), saved);
    check_profiles::current(&source, approved).await.unwrap();
    fs::write(&script, "print('b')").unwrap();
    assert!(check_profiles::current(&source, approved).await.is_err());
    let update = || Update(id, repository.id, repository.registration.clone());
    assert_eq!(db.change_catalog(2, update()).await, Err(Error::Stale));
    fs::write(&script, "print('a')").unwrap();
    let replacement = db.change_catalog(2, update()).await.unwrap();
    assert_ne!(&replacement.projects[0].repositories[0], repository);
    fs::write(source.join("package.json"), "{}").unwrap();
    assert!(check_profiles::current(&source, approved).await.is_err());
}

#[tokio::test]
async fn a_disappearing_dependency_directory_invalidates_saved_readiness() {
    use axiom_engine::checks::Availability;
    use axiom_infrastructure::{check_profiles, discovery};
    let temp = tempfile::tempdir().unwrap();
    let source = repo(temp.path(), "components");
    fs::write(
        source.join("package.json"),
        r#"{"scripts":{"test":"vitest"},"dependencies":{"vitest":"1"}}"#,
    )
    .unwrap();
    fs::create_dir(source.join("node_modules")).unwrap();
    let mut profile = discovery::scan(&source, &false.into()).unwrap();
    let check = profile
        .checks
        .iter_mut()
        .find(|c| c.command == "npm run test")
        .unwrap();
    check.approved = true;
    // Simulate prior availability even on a host without npm.
    check.availability = Availability::Available;
    fs::remove_dir(source.join("node_modules")).unwrap();
    let mut alias = profile.clone();
    alias.checks[0].command = "npm test".into();
    assert_eq!(
        check_profiles::current(&source, &alias).await,
        Err(feature::Error::TestUnavailable)
    );
    assert_eq!(
        check_profiles::current(&source, &profile).await,
        Err(feature::Error::TestUnavailable)
    );
}

#[tokio::test]
async fn custom_package_commands_check_dependencies_even_without_discovered_scripts() {
    use axiom_engine::checks::{Availability, CheckId, Definition, Kind};
    use axiom_infrastructure::{check_profiles, discovery};
    let temp = tempfile::tempdir().unwrap();
    let source = repo(temp.path(), "custom");
    fs::write(
        source.join("package.json"),
        r#"{"scripts":{"validate":"vitest"},"dependencies":{"vitest":"1"}}"#,
    )
    .unwrap();
    fs::create_dir(source.join("node_modules")).unwrap();
    let mut profile = discovery::scan(&source, &false.into()).unwrap();
    assert!(profile.checks.is_empty());
    profile.checks.push(Definition {
        id: CheckId("custom".into()),
        name: "validation".into(),
        origin: "operator".into(),
        command: "npm run validate".into(),
        cwd: ".".into(),
        paths: vec![],
        prerequisites: vec![],
        platforms: vec![],
        kind: Kind::Custom,
        dependencies: vec![],
        timeout_secs: 5,
        approved: true,
        required: true,
        availability: Availability::Suggested,
    });
    check_profiles::current(&source, &profile).await.unwrap();
    fs::remove_dir(source.join("node_modules")).unwrap();
    assert_eq!(
        check_profiles::current(&source, &profile).await,
        Err(feature::Error::TestUnavailable)
    );
    profile.checks[0].command = "npm --version".into();
    check_profiles::current(&source, &profile).await.unwrap();
}

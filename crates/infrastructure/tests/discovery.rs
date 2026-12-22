use axiom_engine::{
    checks::{Availability, Kind},
    implementation::TestCommand,
};
use axiom_infrastructure::discovery::{Error, bind, scan};
use std::{fs, path::Path, sync::atomic::AtomicBool, time::Instant};

fn put(root: &Path, path: &str, content: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

#[test]
fn scans_a_mixed_repository_and_preserves_distinct_working_directories() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    for (path, content) in [
        (
            "Cargo.toml",
            "[workspace]\nmembers = ['app', 'modules/*']\n",
        ),
        ("Cargo.lock", "# available lockfile"),
        (
            "app/Cargo.toml",
            "[package]\nname = 'webview'\n[dependencies]\nwry = '0.53'\ncore = { path = '../modules/core' }",
        ),
        ("modules/core/Cargo.toml", "[package]\nname = 'core'"),
        ("app/src/view.js", "const value = 'embedded';"),
        (
            "backend/Server.slnx",
            "<Solution><Project Path=\"Api/Api.csproj\"/><Project Path=\"Api.Tests/Api.Tests.csproj\"/></Solution>",
        ),
        (
            "backend/Api/Api.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk.Web\" />",
        ),
        (
            "backend/Api.Tests/Api.Tests.csproj",
            "<Project><ItemGroup><PackageReference Include=\"xunit\"/><ProjectReference Include=\"..\\Api\\Api.csproj\"/></ItemGroup></Project>",
        ),
        (
            "gui/package.json",
            r#"{"packageManager":"pnpm@10","workspaces":["widgets"],"dependencies":{"react":"^19"},"scripts":{"test":"vitest run","test:a11y":"playwright test"}}"#,
        ),
        ("gui/pnpm-lock.yaml", "lockfileVersion: 9.0"),
        ("gui/tsconfig.json", "{}"),
        ("gui/app.tsx", "export const App = () => <div />;"),
        (
            "gui/widgets/package.json",
            r#"{"scripts":{"test":"node --test"}}"#,
        ),
        (
            "testsuite/pyproject.toml",
            "[tool.pytest.ini_options]\ntestpaths = ['tests']",
        ),
        (
            "testsuite/tests/test_demo.py",
            "def test_fixture():\n    assert True",
        ),
        (
            "node_modules/vendor/package.json",
            r#"{"scripts":{"test":"touch sentinel"}}"#,
        ),
        ("other/.git", "gitdir: ../external"),
        ("other/Cargo.toml", "[workspace]"),
    ] {
        put(root, path, content);
    }
    let time = Instant::now();
    let profile = scan(root, &AtomicBool::new(false)).unwrap();
    eprintln!(
        "mixed fixture: {} proposals in {:?}; {} components",
        profile.checks.len(),
        time.elapsed(),
        profile.components.len()
    );
    for name in [
        ".NET",
        "Monorepo",
        "Rust",
        "Cargo workspace",
        "Rust desktop",
        "Python",
        "TypeScript",
        "pnpm",
    ] {
        assert!(profile.technologies.contains(&name.to_owned()), "{name}");
    }
    assert_eq!(profile.components["app"], ["modules/core"]);
    assert_eq!(profile.components["backend/Api.Tests"], ["backend/Api"]);
    assert!(!profile.components.contains_key("other"));
    assert!(profile.inputs.contains_key("Cargo.lock"));
    assert!(profile.inputs.contains_key("testsuite/pyproject.toml"));
    assert!(!profile.inputs.contains_key("app/src/view.js"));
    assert!(
        profile
            .checks
            .iter()
            .all(|check| !check.approved && !check.required)
    );
    assert!(
        profile
            .checks
            .iter()
            .any(|check| check.kind == Kind::Unit && check.cwd == "backend")
    );
    assert!(profile.checks.iter().any(|check| check.command == "pytest"));
    assert!(profile.checks.iter().any(|check| check.kind == Kind::Ui));
    let js: Vec<_> = profile
        .checks
        .iter()
        .filter(|check| {
            TestCommand::parse(&check.command).unwrap().program == "pnpm"
                && TestCommand::parse(&check.command).unwrap().args == ["run", "test"]
        })
        .collect();
    assert_eq!(js.len(), 2);
    assert_ne!(js[0].command, js[1].command);
    assert_ne!(js[0].id, js[1].id);
    assert!(js.iter().any(|check| matches!(&check.availability, Availability::Missing(missing) if missing.iter().any(|m| m == "package dependencies"))));
    assert_eq!(profile, scan(root, &AtomicBool::new(false)).unwrap());
    assert!(!root.join("sentinel").exists());
}

#[test]
fn recognizes_package_managers_and_missing_tools_without_executing_them() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    for (manager, lockfile) in [
        ("npm", "package-lock.json"),
        ("pnpm", "pnpm-lock.yaml"),
        ("yarn", "yarn.lock"),
        ("bun", "bun.lockb"),
    ] {
        put(root, &format!("{manager}/{lockfile}"), "fixture");
        put(
            root,
            &format!("{manager}/package.json"),
            r#"{"scripts":{"lint":"touch should-not-exist"}}"#,
        );
    }
    let profile = scan(root, &AtomicBool::new(false)).unwrap();
    for manager in ["npm", "pnpm", "yarn", "bun"] {
        assert!(profile.checks.iter().any(|check| check.cwd == manager && check.command == format!("{manager} run lint")));
        assert!(!root.join(manager).join("should-not-exist").exists());
    }
}

#[test]
fn only_extracts_static_local_steps_and_binds_an_explicit_script() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    put(
        root,
        "docs folder/check_docs.py",
        "raise RuntimeError('executed during scan')",
    );
    put(
        root,
        ".github/workflows/checks.yml",
        r#"
name: Checks
jobs:
  docs:
    runs-on: ubuntu-latest
    defaults:
      run:
        working-directory: docs folder
    steps:
      - run: python3 check_docs.py
      - run: cargo install new-tool
      - run: |
          echo hello
          cargo test
      - run: python3 check_docs.py && exit 0
      - run: python3 ${{ matrix.file }}
      - uses: vendor/wrapper@main
        with:
          run: cargo test
  matrix:
    runs-on: ${{ matrix.os }}
    strategy:
      matrix:
        os: [ubuntu-latest, macos-latest]
    steps:
      - run: cargo fmt --all -- --check
  other:
    steps:
      - run: cargo fmt
"#,
    );
    let cancel = AtomicBool::new(false);
    let mut profile = scan(root, &cancel).unwrap();
    assert_eq!(profile.checks.len(), 2, "{:?}", profile.checks);
    assert!(!profile.partial.is_empty());
    let check = profile
        .checks
        .iter_mut()
        .find(|check| check.kind == Kind::Documentation)
        .unwrap();
    assert_eq!(check.cwd, "docs folder");
    assert_eq!(check.platforms, ["linux"]);
    check.approved = true;
    bind(root, &mut profile).unwrap();
    let first = profile.inputs["docs folder/check_docs.py"].clone();
    put(root, "docs folder/check_docs.py", "pass");
    bind(root, &mut profile).unwrap();
    assert_ne!(profile.inputs["docs folder/check_docs.py"], first);
    fs::remove_file(root.join("docs folder/check_docs.py")).unwrap();
    assert_eq!(
        bind(root, &mut profile),
        Err(Error::Input("docs folder/check_docs.py".into()))
    );
}

#[test]
fn uses_matrix_literals_only_for_the_referenced_platform_field() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let host = format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH);
    let runner = match std::env::consts::OS {
        "linux" => "ubuntu-latest",
        "windows" => "windows-latest",
        "macos" => "macos-latest",
        _ => return,
    };
    put(root, "smoke.py", "pass");
    put(root, "Cargo.toml", "[package]\nname = 'my-app'");
    put(root, "src/main.rs", "fn main() {}");
    let variable = if cfg!(windows) {
        "$env:SMOKE_PLATFORM"
    } else {
        "$SMOKE_PLATFORM"
    };
    let executable = if cfg!(windows) {
        "my-app.exe"
    } else {
        "my-app"
    };
    let workflow = |field| {
        format!(
            "jobs:\n  desktop:\n    runs-on: {runner}\n    strategy:\n      matrix:\n        include:\n          - {field}: {host}\n    env:\n      SMOKE_PLATFORM: ${{{{ matrix.platform }}}}\n    steps:\n      - run: python3 smoke.py target/debug/{executable} \"{variable}\"\n"
        )
    };
    let path = ".github/workflows/test.yml";
    let cancel = AtomicBool::new(false);
    put(root, path, &workflow("unrelated"));
    let incomplete = scan(root, &cancel).unwrap();
    assert!(
        incomplete
            .checks
            .iter()
            .all(|check| check.kind != Kind::NativeSmoke)
    );
    assert!(!incomplete.partial.is_empty());
    put(root, path, &workflow("platform"));
    let supported = scan(root, &cancel).unwrap();
    let smoke = supported
        .checks
        .iter()
        .find(|check| check.kind == Kind::NativeSmoke)
        .unwrap();
    assert!(smoke.command.contains(&host));
    assert_eq!(smoke.dependencies.len(), 1);
    let extra_environment = workflow("platform").replace(
        "    env:\n",
        r#"    env:
      EXTRA: ${{ matrix.other }}
"#,
    );
    put(root, path, &extra_environment);
    let additional = scan(root, &cancel).unwrap();
    assert!(additional.checks.iter().any(|check| {
        check.kind == Kind::NativeSmoke && check.availability != Availability::Available
    }));
    if !cfg!(windows) {
        put(
            root,
            path,
            &workflow("platform").replace("target/debug/my-app", "target/debug/my-app.exe"),
        );
        let wrong_suffix = scan(root, &cancel).unwrap();
        assert!(
            wrong_suffix
                .checks
                .iter()
                .all(|check| check.kind != Kind::NativeSmoke)
        );
    }

    put(root, path, &workflow("platform"));
    put(
        root,
        "Cargo.toml",
        "[package]\nname='my-app'\n[[bin]]\nname='my-app'\npath='missing.rs'",
    );
    assert!(
        !scan(root, &cancel)
            .unwrap()
            .checks
            .iter()
            .any(|c| c.kind == Kind::NativeSmoke)
    );
    put(root, "Cargo.toml", "[package]\nname='another'");
    put(root, "src/bin/my-app.rs", "fn main() {}");
    assert!(
        scan(root, &cancel)
            .unwrap()
            .checks
            .iter()
            .any(|c| c.kind == Kind::NativeSmoke)
    );
    fs::remove_file(root.join("src/bin/my-app.rs")).unwrap();
    fs::remove_file(root.join("src/main.rs")).unwrap();
    let workflow = workflow("platform").replace(
        "    steps:\n",
        "    steps:\n      - run: cargo build --bin my-app\n",
    );
    put(root, path, &workflow);
    let mismatched = scan(root, &cancel).unwrap();
    assert!(
        mismatched
            .checks
            .iter()
            .all(|check| check.kind != Kind::NativeSmoke)
    );
}

#[test]
fn workflow_proposals_cannot_erase_missing_dependencies_or_claim_dynamic_environment() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    put(
        root,
        "package.json",
        r#"{"packageManager":"npm@11","dependencies":{"react":"^19"},"scripts":{"test":"vitest run"}}"#,
    );
    put(
        root,
        ".github/workflows/test.yml",
        r#"
env:
  CI_SETTING: ${{ vars.CI_SETTING }}
jobs:
  checks:
    env:
      TEST_MODE: hosted
    steps:
      - run: npm run test
      - run: npm test
      - run: pnpm run test
      - run: pytest -q
"#,
    );
    let profile = scan(root, &AtomicBool::new(false)).unwrap();
    let check = |command| {
        profile
            .checks
            .iter()
            .find(|check| check.command == command)
            .unwrap()
    };
    for command in ["npm run test", "npm test", "pnpm run test"] {
        assert!(matches!(&check(command).availability,
            Availability::Missing(missing) if missing.iter().any(|value| value == "package dependencies")));
    }
    assert_ne!(check("pytest -q").availability, Availability::Available);
    assert!(!profile.partial.is_empty());
}

#[test]
fn binds_scripts_within_the_same_budget_as_manifests_and_workflows() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut workflow = String::from("jobs:\n  docs:\n    steps:\n");
    for index in 0..24 {
        let path = format!("scripts/check_docs_{index:02}.py");
        put(root, &path, &"#".repeat(380 * 1024));
        workflow.push_str(&format!("      - run: python3 {path}\n"));
    }
    put(root, ".github/workflows/docs.yml", &workflow);
    let profile = scan(root, &AtomicBool::new(false)).unwrap();
    assert_eq!(profile.checks.len(), 24);
    assert!(profile.incomplete);
    assert!(profile.inputs.len() < 24);
}

#[test]
fn rejects_verification_script_inputs_in_excluded_or_excessively_deep_directories() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let too_deep = format!("{}/check.js", vec!["depth"; 17].join("/"));
    put(root, &too_deep, "process.exit(0)");
    put(root, "dist/check.js", "process.exit(0)");
    put(root, "vendor/check.js", "process.exit(0)");
    let manifest = serde_json::json!({"scripts": {
        "test:dist": "node dist/check.js",
        "test:vendor": "node vendor/check.js",
        "test:depth": format!("node {too_deep}")
    }});
    put(root, "package.json", &manifest.to_string());
    let mut profile = scan(root, &AtomicBool::new(false)).unwrap();
    assert!(profile.incomplete);
    for excluded in ["dist/check.js", "vendor/check.js", &too_deep] {
        assert!(!profile.inputs.contains_key(excluded));
        let name = match excluded {
            "dist/check.js" => "test:dist",
            "vendor/check.js" => "test:vendor",
            _ => "test:depth",
        };
        let check = profile
            .checks
            .iter_mut()
            .find(|check| check.name == name)
            .unwrap();
        assert!(
            matches!(&check.availability, Availability::Missing(details) if details.iter().any(|value| value.starts_with(excluded)))
        );
        check.approved = true;
        assert_eq!(
            bind(root, &mut profile),
            Err(Error::Input(excluded.to_owned()))
        );
        profile
            .checks
            .iter_mut()
            .for_each(|check| check.approved = false);
    }
}

#[test]
fn suggests_a_test_runner_for_a_bare_python_test_directory() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    put(
        root,
        "tests/test_example.py",
        "def test_fixture():\n    assert True",
    );
    let profile = scan(root, &AtomicBool::new(false)).unwrap();
    assert!(
        profile
            .checks
            .iter()
            .any(|check| check.command == "pytest" && check.cwd == ".")
    );
}

#[test]
fn package_script_input_changes_are_visible_even_when_manifest_is_equal() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    put(
        root,
        "package.json",
        r#"{"packageManager":"npm@11","scripts":{"test":"node tests.js"}}"#,
    );
    put(root, "tests.js", "process.exit(0)");
    let cancel = AtomicBool::new(false);
    let original = scan(root, &cancel).unwrap();
    put(root, "tests.js", "process.exit(1)");
    let changed = scan(root, &cancel).unwrap();
    assert_eq!(
        original.inputs["package.json"],
        changed.inputs["package.json"]
    );
    assert_ne!(original.inputs["tests.js"], changed.inputs["tests.js"]);
    assert_eq!(original.checks, changed.checks);
}

#[test]
fn unknown_oversized_and_uninterpretable_repositories_are_explicit() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    put(root, "README.md", "# Unknown project");
    let empty = scan(root, &AtomicBool::new(false)).unwrap();
    assert!(empty.technologies.is_empty() && empty.checks.is_empty());
    assert!(
        empty
            .partial
            .iter()
            .any(|note| note.contains("no local checks identified"))
    );
    put(root, "nested/package.json", "{ broken");
    put(root, "Cargo.toml", &"a".repeat(400 * 1024));
    let partial = scan(root, &AtomicBool::new(false)).unwrap();
    assert!(partial.checks.is_empty());
    assert!(
        partial
            .partial
            .iter()
            .any(|message| message.starts_with("Cargo.toml:"))
    );
    assert!(
        partial
            .partial
            .iter()
            .any(|message| message.contains("invalid package manifest"))
    );
    assert_eq!(scan(root, &AtomicBool::new(true)), Err(Error::Cancelled));
}

#[cfg(unix)]
#[test]
fn refuses_symlink_files_directories_and_explicit_aliases() {
    use std::os::unix::fs::symlink;
    let directory = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = directory.path();
    put(
        outside.path(),
        "package.json",
        r#"{"scripts":{"test":"exit 0"}}"#,
    );
    put(outside.path(), "check.py", "");
    symlink(outside.path(), root.join("alias")).unwrap();
    symlink(
        outside.path().join("package.json"),
        root.join("package.json"),
    )
    .unwrap();
    symlink(outside.path().join("check.py"), root.join("check.py")).unwrap();
    put(
        root,
        ".github/workflows/test.yml",
        "jobs:\n  tests:\n    steps:\n      - run: python3 check.py",
    );
    let profile = scan(root, &AtomicBool::new(false)).unwrap();
    assert!(profile.checks.is_empty());
    assert!(!profile.inputs.contains_key("package.json"));
    assert!(
        profile
            .partial
            .iter()
            .any(|message| message.starts_with("alias:"))
    );
}

#[test]
fn recognizes_this_repositories_checks_without_private_paths_or_fixture_execution() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let time = Instant::now();
    let profile = scan(&root, &AtomicBool::new(false)).unwrap();
    eprintln!(
        "Axiom discovery: {} proposals in {:?}; {} components and {} partial notes",
        profile.checks.len(),
        time.elapsed(),
        profile.components.len(),
        profile.partial.len()
    );
    let kind = |needle: &str, kind: Kind| {
        profile
            .checks
            .iter()
            .any(|check| check.command.contains(needle) && check.kind == kind)
    };
    assert!(kind("cargo test --workspace --locked", Kind::Unit));
    assert!(kind("scripts/check_docs.py", Kind::Documentation));
    assert!(kind(
        "node --check ./apps/desktop/src/smoke.js",
        Kind::StaticAnalysis
    ));
    let smoke = profile
        .checks
        .iter()
        .find(|check| {
            check.kind == Kind::NativeSmoke && check.command.contains("scripts/smoke_desktop.py")
        })
        .unwrap_or_else(|| panic!("{:?}", profile.partial));
    assert!(smoke.command.contains("${CARGO_TARGET_DIR}/debug/"));
    assert_eq!(smoke.platforms, [std::env::consts::OS]);
    assert!(smoke.dependencies.iter().any(|dep| {
        profile
            .checks
            .iter()
            .any(|check| check.id == *dep && check.kind == Kind::Compilation)
    }));
}

#[test]
fn distinguishes_excluded_packages_and_nested_python_tests() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "tools/checks/test_api.py", "def test_api(): pass");
    put(
        root,
        "package.json",
        r#"{"workspaces":["apps/*","!apps/standalone"]}"#,
    );
    put(root, "node_modules/placeholder", "");
    put(root, "src/app.csproj", "<Project/>");
    put(root, "src/bin/Debug/generated.js", "throw Error();");
    for app in ["standalone", "member"] {
        put(
            root,
            &format!("apps/{app}/package.json"),
            r#"{"dependencies":{"dep":"1"},"scripts":{"test":"vitest"}}"#,
        );
    }
    let report = scan(root, &false.into()).unwrap();
    assert!(
        report
            .checks
            .iter()
            .all(|c| !c.command.contains("generated.js"))
    );
    assert!(
        report
            .checks
            .iter()
            .any(|c| c.cwd == "tools/checks" && c.command == "pytest")
    );
    for app in ["standalone", "member"] {
        let c = report
            .checks
            .iter()
            .find(|c| c.cwd == format!("apps/{app}"))
            .unwrap();
        assert_eq!(
            c.prerequisites.iter().any(|p| p == "package dependencies"),
            app == "standalone"
        );
    }
}

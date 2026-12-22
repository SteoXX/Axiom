use super::*;
use serde_json::Value as Json;

pub(super) fn inspect(builder: &mut Builder<'_>) -> Result<(), Error> {
    let inventory = builder.inventory;
    let mut cargo = BTreeMap::new();
    let mut dotnet = Vec::new();
    let mut solutions = Vec::new();
    let mut packages = BTreeMap::new();
    let mut python = BTreeSet::new();
    for path in &inventory.files {
        cancellation(builder.cancelled)?;
        let cwd = parent(path);
        let text = inventory.configs.get(path);
        match filename(path) {
            "Cargo.toml" => {
                builder.technology(cwd, "Rust");
                builder.signal(path, "Cargo manifest");
                if let Some(value) = text.and_then(|text| text.parse::<toml::Value>().ok()) {
                    if value.get("workspace").is_some() {
                        builder.technology(cwd, "Cargo workspace");
                    }
                    cargo.insert(cwd, (path.as_str(), value));
                } else {
                    builder.partial(path, "invalid Cargo manifest");
                }
            }
            "package.json" => {
                builder.technology(cwd, "JavaScript");
                builder.signal(path, "package manifest");
                if let Some(value @ Json::Object(_)) =
                    text.and_then(|text| serde_json::from_str(text).ok())
                {
                    packages.insert(cwd, (path.as_str(), value));
                } else {
                    builder.partial(path, "invalid package manifest");
                }
            }
            "pyproject.toml" | "setup.cfg" | "setup.py" | "requirements.txt" | "pytest.ini"
            | "tox.ini" | "Pipfile" => {
                builder.technology(cwd, "Python");
                python.insert(cwd);
                if path.ends_with(".toml")
                    && text.is_some_and(|text| text.parse::<toml::Value>().is_err())
                {
                    builder.partial(path, "invalid Python manifest");
                }
            }
            _ if project(path) => {
                builder.technology(cwd, ".NET");
                builder.signal(path, ".NET project");
                dotnet.push(path.as_str());
            }
            _ if path.ends_with(".sln") || path.ends_with(".slnx") => {
                builder.technology(cwd, ".NET");
                builder.signal(path, ".NET solution");
                solutions.push(path.as_str());
            }
            "Cargo.lock"
            | "package-lock.json"
            | "npm-shrinkwrap.json"
            | "pnpm-lock.yaml"
            | "yarn.lock"
            | "bun.lock"
            | "bun.lockb"
            | "uv.lock"
            | "poetry.lock"
            | "packages.lock.json" => {
                builder.signal(path, "lockfile");
            }
            "tsconfig.json" => builder.technology(cwd, "TypeScript"),
            _ if python_test(path) => {
                let root =
                    std::iter::successors(Some(cwd), |path| (*path != ".").then(|| parent(path)))
                        .find(|path| matches!(filename(path), "tests" | "test"))
                        .map(parent)
                        .unwrap_or(cwd);
                builder.technology(root, "Python");
                python.insert(root);
            }
            _ => {}
        }
    }

    cargo_checks(builder, &cargo);
    dotnet_checks(builder, &dotnet, &solutions);
    package_checks(builder, &packages);
    python_checks(builder, &python);
    source_signals(builder)?;
    for directory in &inventory.directories {
        if matches!(
            filename(directory),
            "test" | "tests" | "__tests__" | "e2e" | "spec" | "integration-tests"
        ) {
            builder.signal(directory, "test directory");
        }
    }
    if builder.profile.components.len() > 1 {
        builder.profile.technologies.push("Monorepo".into());
    }
    Ok(())
}

fn cargo_checks(builder: &mut Builder<'_>, manifests: &BTreeMap<&str, (&str, toml::Value)>) {
    let mut workspaces = BTreeMap::new();
    for (&cwd, &(origin, ref config)) in manifests {
        let Some(workspace) = config.get("workspace") else {
            continue;
        };
        let members = pattern_list(builder, origin, workspace.get("members"));
        let excludes = pattern_list(builder, origin, workspace.get("exclude"));
        workspaces.insert(cwd, (members, excludes));
    }
    for (&cwd, &(origin, ref config)) in manifests {
        let workspace = workspaces
            .iter()
            .rev()
            .find_map(|(&root, (members, excludes))| {
                let relative = if root == "." {
                    cwd
                } else {
                    cwd.strip_prefix(root)?.strip_prefix('/')?
                };
                let options = glob::MatchOptions {
                    require_literal_separator: true,
                    ..Default::default()
                };
                (members
                    .iter()
                    .any(|pattern| pattern.matches_with(relative, options))
                    && !excludes
                        .iter()
                        .any(|pattern| pattern.matches_with(relative, options)))
                .then_some(root)
            });
        let mut deps = BTreeSet::new();
        for table in std::iter::once(config).chain(
            config
                .get("target")
                .and_then(toml::Value::as_table)
                .into_iter()
                .flat_map(|table| table.values()),
        ) {
            for group in ["dependencies", "dev-dependencies", "build-dependencies"] {
                let Some(values) = table.get(group).and_then(toml::Value::as_table) else {
                    continue;
                };
                for (name, value) in values {
                    if matches!(
                        name.as_str(),
                        "dioxus-desktop" | "wry" | "tauri" | "iced" | "eframe" | "gtk4" | "egui"
                    ) {
                        builder.technology(cwd, "Rust desktop");
                        builder.signal(origin, "desktop application");
                    }
                    if matches!(name.as_str(), "axum" | "actix-web" | "rocket") {
                        builder.signal(origin, "backend component");
                    }
                    if let Some(path) = value.get("path").and_then(toml::Value::as_str) {
                        local_dependency(builder, origin, cwd, path, &mut deps);
                    } else if value.get("workspace").and_then(toml::Value::as_bool) == Some(true) {
                        match workspace.or_else(|| workspaces.contains_key(cwd).then_some(cwd)) {
                            Some(root) => {
                                if let Some(path) = manifests[root]
                                    .1
                                    .get("workspace")
                                    .and_then(|workspace| workspace.get("dependencies"))
                                    .and_then(|dependencies| dependencies.get(name))
                                    .and_then(|dependency| dependency.get("path"))
                                    .and_then(toml::Value::as_str)
                                {
                                    local_dependency(builder, origin, root, path, &mut deps);
                                }
                            }
                            None => builder.partial(origin, "unresolved inherited dependency"),
                        }
                    }
                }
            }
        }
        builder
            .profile
            .components
            .entry(cwd.into())
            .or_default()
            .extend(deps);
        if workspace.is_some() && !workspaces.contains_key(cwd) {
            // The workspace commands also verify these packages.
            continue;
        }
        let workspace = workspaces.contains_key(cwd);
        let format = if workspace {
            &["cargo", "fmt", "--all", "--", "--check"][..]
        } else {
            &["cargo", "fmt", "--", "--check"][..]
        };
        let lint = if workspace {
            &[
                "cargo",
                "clippy",
                "--workspace",
                "--all-targets",
                "--locked",
                "--",
                "-D",
                "warnings",
            ][..]
        } else {
            &["cargo", "clippy", "--all-targets", "--", "-D", "warnings"][..]
        };
        let tests = if workspace {
            &["cargo", "test", "--workspace", "--locked"][..]
        } else {
            &["cargo", "test"][..]
        };
        let build = if workspace {
            &["cargo", "build", "--workspace", "--locked"][..]
        } else {
            &["cargo", "build"][..]
        };
        for (name, kind, args) in [
            ("Cargo format", Kind::Formatting, format),
            ("Cargo Clippy", Kind::Lint, lint),
            ("Cargo tests", Kind::Unit, tests),
            ("Cargo build", Kind::Compilation, build),
        ] {
            let mut proposal = Proposal::new(name, origin, cwd, kind, args);
            proposal.configured = builder.inventory.has(cwd, "Cargo.lock");
            builder.propose(proposal);
        }
    }
}

fn pattern_list(
    builder: &mut Builder<'_>,
    origin: &str,
    value: Option<&toml::Value>,
) -> Vec<glob::Pattern> {
    let Some(value) = value else { return vec![] };
    let Some(entries) = value.as_array() else {
        builder.partial(origin, "unsupported workspace membership");
        return vec![];
    };
    entries
        .iter()
        .filter_map(|entry| {
            let result = entry
                .as_str()
                .and_then(|entry| glob::Pattern::new(entry).ok());
            if result.is_none() {
                builder.partial(origin, "unsupported workspace member pattern");
            }
            result
        })
        .collect()
}

fn local_dependency(
    builder: &mut Builder<'_>,
    origin: &str,
    cwd: &str,
    path: &str,
    deps: &mut BTreeSet<String>,
) {
    match resolve(cwd, path) {
        Some(path) if path == "." || builder.inventory.directories.contains(&path) => {
            deps.insert(path);
        }
        _ => builder.partial(origin, "unresolved local dependency"),
    }
}

fn project(path: &str) -> bool {
    [".csproj", ".fsproj", ".vbproj"]
        .iter()
        .any(|suffix| path.ends_with(suffix))
}

fn dotnet_checks(builder: &mut Builder<'_>, projects: &[&str], solutions: &[&str]) {
    let inventory = builder.inventory;
    let mut test_projects = BTreeSet::new();
    for &path in projects {
        let Some(text) = inventory.configs.get(path) else {
            continue;
        };
        let cwd = parent(path);
        let mut deps = BTreeSet::new();
        for event in xml::reader::EventReader::from_str(text) {
            match event {
                Ok(xml::reader::XmlEvent::StartElement {
                    name, attributes, ..
                }) => {
                    let include = attributes
                        .iter()
                        .find(|attr| attr.name.local_name == "Include");
                    match (
                        name.local_name.as_str(),
                        include.map(|attr| attr.value.as_str()),
                    ) {
                        ("ProjectReference", Some(reference))
                            if !reference.contains(['$', '*', ';']) =>
                        {
                            local_dependency(
                                builder,
                                path,
                                cwd,
                                parent(&reference.replace('\\', "/")),
                                &mut deps,
                            );
                        }
                        ("ProjectReference", _) | ("Import", _) => {
                            builder.partial(path, "MSBuild dependencies may be dynamic")
                        }
                        (
                            "PackageReference",
                            Some(
                                "Microsoft.NET.Test.Sdk"
                                | "MSTest.TestFramework"
                                | "xunit"
                                | "NUnit",
                            ),
                        ) => {
                            test_projects.insert(path);
                        }
                        ("IsTestProject", _) => {
                            test_projects.insert(path);
                        }
                        ("PackageReference", Some("Avalonia" | "Microsoft.Maui.Controls"))
                        | ("UseWPF" | "UseWindowsForms", _) => {
                            builder.signal(path, "desktop application");
                            builder.technology(cwd, ".NET desktop");
                        }
                        _ => {}
                    }
                }
                Ok(_) => {}
                Err(_) => {
                    builder.partial(path, "invalid MSBuild project");
                    break;
                }
            }
        }
        builder
            .profile
            .components
            .entry(cwd.into())
            .or_default()
            .extend(deps);
    }
    let mut owned = BTreeSet::new();
    for &solution in solutions {
        let cwd = parent(solution);
        let Some(text) = inventory.configs.get(solution) else {
            continue;
        };
        let members: Vec<String> = if solution.ends_with(".slnx") {
            let mut members = vec![];
            for event in xml::reader::EventReader::from_str(text) {
                match event {
                    Ok(xml::reader::XmlEvent::StartElement {
                        name, attributes, ..
                    }) if name.local_name == "Project" => {
                        if let Some(path) = attributes
                            .iter()
                            .find(|attr| attr.name.local_name == "Path")
                        {
                            members.push(path.value.replace('\\', "/"));
                        }
                    }
                    Err(_) => {
                        builder.partial(solution, "invalid XML solution");
                        break;
                    }
                    _ => {}
                }
            }
            members
        } else {
            text.lines()
                .filter(|line| line.trim_start().starts_with("Project("))
                .filter_map(|line| line.split('"').find(|value| project(value)))
                .map(|path| path.replace('\\', "/"))
                .collect()
        };
        let resolved: BTreeSet<_> = members
            .iter()
            .filter_map(|path| resolve(cwd, path))
            .filter(|path| inventory.files.contains(path))
            .collect();
        if resolved.len() < members.len() || resolved.is_empty() {
            builder.partial(solution, "unresolved solution projects");
        }
        let paths = resolved
            .iter()
            .map(|path| parent(path).to_owned())
            .chain(std::iter::once(solution.into()))
            .collect();
        dotnet_proposals(
            builder,
            solution,
            resolved
                .iter()
                .any(|path| test_projects.contains(path.as_str())),
            paths,
        );
        owned.extend(resolved);
    }
    for &path in projects {
        if !owned.contains(path) {
            dotnet_proposals(
                builder,
                path,
                test_projects.contains(path),
                vec![parent(path).into()],
            );
        }
    }
}

fn dotnet_proposals(builder: &mut Builder<'_>, path: &str, tests: bool, paths: Vec<String>) {
    let cwd = parent(path);
    for (name, kind, action, option) in [
        (".NET build", Kind::Compilation, "build", "--no-restore"),
        (".NET tests", Kind::Unit, "test", "--no-restore"),
        (
            ".NET format",
            Kind::Formatting,
            "format",
            "--verify-no-changes",
        ),
    ] {
        if kind == Kind::Unit && !tests {
            continue;
        }
        let args = ["dotnet", action, filename(path), option];
        let mut proposal = Proposal::new(name, path, cwd, kind, &args);
        proposal.paths = paths.clone();
        builder.propose(proposal);
    }
}

fn package_checks(builder: &mut Builder<'_>, packages: &BTreeMap<&str, (&str, Json)>) {
    let inventory = builder.inventory;
    let package_names: BTreeMap<_, _> = packages
        .iter()
        .filter_map(|(&cwd, (_, value))| Some((value.get("name")?.as_str()?, cwd)))
        .collect();
    for (&cwd, &(origin, ref value)) in packages {
        let ancestors: Vec<_> =
            std::iter::successors(Some(cwd), |path| (*path != ".").then(|| parent(path))).collect();
        let package_manager = ancestors.iter().find_map(|path| {
            if let Some(explicit) = packages
                .get(path)
                .and_then(|(_, value)| value.get("packageManager"))
                .and_then(Json::as_str)
            {
                return explicit
                    .split('@')
                    .next()
                    .filter(|tool| matches!(*tool, "npm" | "pnpm" | "yarn" | "bun"))
                    .map(|tool| (tool, *path));
            }
            [
                ("pnpm", "pnpm-lock.yaml"),
                ("pnpm", "pnpm-workspace.yaml"),
                ("yarn", "yarn.lock"),
                ("bun", "bun.lock"),
                ("bun", "bun.lockb"),
                ("npm", "package-lock.json"),
                ("npm", "npm-shrinkwrap.json"),
            ]
            .iter()
            .find(|(_, lock)| inventory.has(path, lock))
            .map(|(manager, _)| (*manager, *path))
        });
        let (manager, _) = package_manager.unwrap_or(("npm", cwd));
        builder.technology(cwd, manager);
        if value.get("workspaces").is_some() || inventory.has(cwd, "pnpm-workspace.yaml") {
            builder.signal(origin, "JavaScript workspace");
        }
        let deps: Vec<_> = PACKAGE_DEPENDENCIES
            .iter()
            .flat_map(|key| {
                value
                    .get(key)
                    .and_then(Json::as_object)
                    .into_iter()
                    .flat_map(|deps| deps.iter())
            })
            .collect();
        let mut local = BTreeSet::new();
        for (name, version) in &deps {
            match name.as_str() {
                "typescript" => builder.technology(cwd, "TypeScript"),
                "vue" | "react" | "next" | "svelte" | "@angular/core" => {
                    builder.signal(origin, "frontend component");
                    builder.profile.technologies.push(name.to_string());
                }
                "express" | "fastify" | "@nestjs/core" | "koa" => {
                    builder.signal(origin, "backend component")
                }
                "electron" | "@tauri-apps/api" => builder.signal(origin, "desktop application"),
                _ => {}
            }
            if let Some(path) = version.as_str().and_then(|value| {
                value
                    .strip_prefix("file:")
                    .or_else(|| value.strip_prefix("link:"))
            }) {
                local_dependency(builder, origin, cwd, path, &mut local);
            } else if let Some(component) = package_names
                .get(name.as_str())
                .filter(|component| **component != cwd)
            {
                local.insert((*component).to_string());
            } else if version
                .as_str()
                .is_some_and(|value| value.starts_with("workspace:"))
            {
                builder.partial(origin, "unresolved workspace dependency");
            }
        }
        builder
            .profile
            .components
            .entry(cwd.into())
            .or_default()
            .extend(local);
        let Some(scripts) = value.get("scripts").and_then(Json::as_object) else {
            continue;
        };
        for (name, body) in scripts {
            let Some(script) = body.as_str() else {
                continue;
            };
            if name.len() > 120
                || name.starts_with('-')
                || name.chars().any(|ch| ch.is_control() || ch.is_whitespace())
            {
                builder.partial(origin, "unsupported package script name");
                continue;
            }
            builder.signal(origin, &format!("script {name}"));
            let Some(kind) = script_kind(name) else {
                continue;
            };
            if script.is_empty() || script.contains("Error: no test specified") {
                builder.partial(origin, "placeholder verification script");
                continue;
            }
            let args = [manager, "run", name];
            let mut proposal = Proposal::new(name, origin, cwd, kind, &args);
            proposal.configured = package_manager.is_some();
            if needs_package_dependencies(inventory, cwd, manager, value) {
                proposal.prerequisites.push("package dependencies".into());
            }
            builder.propose(proposal);
        }
    }
}

const PACKAGE_DEPENDENCIES: [&str; 4] = [
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "optionalDependencies",
];

fn workspace_member(manifest: &Json, root: &str, cwd: &str) -> bool {
    let Some(workspace) = manifest.get("workspaces") else {
        return false;
    };
    let Some(patterns) = workspace.get("packages").unwrap_or(workspace).as_array() else {
        return false;
    };
    let relative = if root == "." {
        cwd
    } else {
        let Some(path) = cwd.strip_prefix(root).and_then(|p| p.strip_prefix('/')) else {
            return false;
        };
        path
    };
    let mut matched = false;
    for pattern in patterns {
        let Some(text) = pattern.as_str() else {
            return false;
        };
        let Ok(glob) = glob::Pattern::new(text.trim_start_matches('!')) else {
            return false;
        };
        if glob.matches_with(
            relative,
            glob::MatchOptions {
                require_literal_separator: true,
                ..Default::default()
            },
        ) {
            if text.starts_with('!') {
                return false;
            }
            matched = true;
        }
    }
    matched
}

pub(super) fn needs_package_dependencies(
    inventory: &Inventory,
    cwd: &str,
    manager: &str,
    manifest: &Json,
) -> bool {
    let declared = PACKAGE_DEPENDENCIES.iter().any(|key| {
        manifest
            .get(key)
            .and_then(Json::as_object)
            .is_some_and(|group| !group.is_empty())
    });
    declared
        && !std::iter::successors(Some(cwd), |path| (*path != ".").then(|| parent(path))).any(
            |path| {
                let workspace = path == cwd
                    || manager != "pnpm"
                        && inventory
                            .configs
                            .get(&path_join(path, "package.json"))
                            .and_then(|text| serde_json::from_str::<Json>(text).ok())
                            .is_some_and(|manifest| workspace_member(&manifest, path, cwd));
                workspace
                    && (inventory.has(path, "node_modules")
                        || manager == "yarn" && inventory.has(path, ".pnp.cjs"))
            },
        )
}

fn python_test(path: &str) -> bool {
    path.ends_with(".py")
        && (filename(path).starts_with("test_") || filename(path).ends_with("_test.py"))
}

pub(super) fn script_kind(name: &str) -> Option<Kind> {
    let name = name.to_ascii_lowercase();
    let has = |parts: &[&str]| {
        name.split([':', '-', '_', '.'])
            .any(|part| parts.contains(&part))
    };
    Some(
        if has(&["smoke"]) && has(&["desktop", "native", "webview"]) {
            Kind::NativeSmoke
        } else if has(&[
            "a11y",
            "accessibility",
            "layout",
            "i18n",
            "l10n",
            "ui",
            "interaction",
            "visual",
        ]) {
            Kind::Ui
        } else if has(&["e2e", "functional", "smoke", "acceptance", "regression"]) {
            Kind::Functional
        } else if has(&["integration"]) {
            Kind::Integration
        } else if has(&["docs", "doc", "documentation"]) {
            Kind::Documentation
        } else if has(&["typecheck", "syntax", "types"]) {
            Kind::StaticAnalysis
        } else if has(&["format", "fmt"]) {
            Kind::Formatting
        } else if has(&["lint"]) {
            Kind::Lint
        } else if has(&["build", "compile"]) {
            Kind::Compilation
        } else if has(&["test", "tests", "unit"]) {
            Kind::Unit
        } else if name == "check" {
            Kind::Custom
        } else {
            return None;
        },
    )
}

fn python_checks(builder: &mut Builder<'_>, roots: &BTreeSet<&str>) {
    let inventory = builder.inventory;
    for &cwd in roots {
        let pyproject = path_join(cwd, "pyproject.toml");
        let pytest = [
            ("pytest.ini", ""),
            ("pyproject.toml", "[tool.pytest"),
            ("setup.cfg", "[tool:pytest]"),
            ("tox.ini", "[pytest]"),
        ]
        .iter()
        .find(|(file, marker)| {
            inventory
                .configs
                .get(&path_join(cwd, file))
                .is_some_and(|text| text.contains(marker))
        });
        let test_file = inventory.files.iter().find(|file| {
            (cwd == "."
                || file
                    .strip_prefix(cwd)
                    .is_some_and(|suffix| suffix.starts_with('/')))
                && python_test(file)
        });
        if let Some((file, _)) = pytest {
            let origin = path_join(cwd, file);
            let mut proposal = Proposal::new("pytest", &origin, cwd, Kind::Unit, &["pytest"]);
            proposal.configured = true;
            builder.propose(proposal);
        } else if let Some(origin) = test_file
            && !builder.profile.checks.iter().any(|check| {
                check.command == "pytest"
                    && check.cwd != cwd
                    && (check.cwd == "."
                        || cwd
                            .strip_prefix(&check.cwd)
                            .is_some_and(|suffix| suffix.starts_with('/')))
            })
        {
            builder.propose(Proposal::new(
                "pytest",
                origin,
                cwd,
                Kind::Unit,
                &["pytest"],
            ));
        }
        if inventory
            .configs
            .get(&pyproject)
            .is_some_and(|text| text.contains("[tool.ruff"))
        {
            builder.propose(Proposal::new(
                "Ruff",
                &pyproject,
                cwd,
                Kind::Lint,
                &["ruff", "check", "."],
            ));
        }
    }
}

fn source_signals(builder: &mut Builder<'_>) -> Result<(), Error> {
    let inventory = builder.inventory;
    for path in &inventory.files {
        cancellation(builder.cancelled)?;
        let extension = path.rsplit_once('.').map_or("", |(_, extension)| extension);
        let technology = match extension {
            "js" | "mjs" | "cjs" | "jsx" => "JavaScript",
            "ts" | "mts" | "cts" | "tsx" => "TypeScript",
            "py" => "Python",
            _ => continue,
        };
        let component = builder
            .profile
            .components
            .keys()
            .filter(|component| {
                component.as_str() == "."
                    || path
                        .strip_prefix(component.as_str())
                        .is_some_and(|suffix| suffix.starts_with('/'))
            })
            .max_by_key(|component| component.len())
            .cloned()
            .unwrap_or_else(|| ".".into());
        builder.technology(&component, technology);
        if matches!(extension, "js" | "mjs" | "cjs" | "ts" | "mts" | "cts")
            && !filename(path).contains(".min.")
            && !filename(path).ends_with(".d.ts")
            && !config(path)
        {
            let argument = format!("./{path}");
            let args = ["node", "--check", &argument];
            let mut proposal = Proposal::new(
                "JavaScript or TypeScript syntax",
                path,
                ".",
                Kind::StaticAnalysis,
                &args,
            );
            proposal.paths = vec![path.clone()];
            proposal.configured = matches!(extension, "js" | "mjs" | "cjs");
            builder.propose(proposal);
        }
        if matches!(extension, "tsx" | "jsx") {
            builder.signal(path, "frontend component");
        }
    }
    Ok(())
}

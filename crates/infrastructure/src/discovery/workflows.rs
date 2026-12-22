//! Recognize the indented GitHub Actions job/step subset. Unknown execution
//! context is surfaced as partial discovery. No YAML aliases, action inputs,
//! matrix expansion, worktree setup or shell expressions are evaluated.
use super::*;

pub(super) fn inspect(builder: &mut Builder<'_>) -> Result<(), Error> {
    let inventory = builder.inventory;
    for (path, text) in &inventory.configs {
        cancellation(builder.cancelled)?;
        if path.starts_with(".github/workflows/") {
            builder.signal(path, "GitHub Actions workflow");
            inspect_workflow(builder, path, text);
        }
    }

    Ok(())
}

#[derive(Default)]
struct Job<'a> {
    steps: Vec<Step<'a>>,
    runner: &'a str,
    cwd: &'a str,
    matrix: BTreeMap<&'a str, BTreeSet<String>>,
    variables: BTreeMap<&'a str, &'a str>,
    dynamic: bool,
    opaque_environment: bool,
}

#[derive(Default)]
struct Step<'a> {
    run: &'a str,
    name: &'a str,
    cwd: &'a str,
    guard: &'a str,
    opaque: bool,
}

fn uncomment(line: &str) -> &str {
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' && quote == Some('"') {
            escaped = true;
        } else if quote == Some(ch) {
            quote = None;
        } else if quote.is_none() && matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else if quote.is_none()
            && ch == '#'
            && (index == 0 || line.as_bytes()[index - 1].is_ascii_whitespace())
        {
            return line[..index].trim_end();
        }
    }
    line.trim_end()
}

fn key_value(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once(':')?;
    if !value.starts_with(' ') && !value.is_empty() {
        return None;
    }
    Some((key.trim(), value.trim()))
}

fn scalar(value: &str) -> Option<String> {
    if value.starts_with('"') {
        return serde_json::from_str::<String>(value).ok();
    }
    if value.starts_with('\'') {
        return value
            .strip_prefix('\'')?
            .strip_suffix('\'')
            .map(|value| value.replace("''", "'"));
    }
    (!value.starts_with(['[', '{', '&', '*', '!', '>', '|', '@', '`'])).then(|| value.into())
}

fn inspect_workflow(builder: &mut Builder<'_>, path: &str, text: &str) {
    let mut jobs = Vec::<Job<'_>>::new();
    let mut top = "";
    let mut job_indent = 0;
    let mut field_indent = 0;
    let mut field = "";
    let mut step_indent = 0;
    let mut defaults = "";
    let mut global_environment = false;
    let mut partial = false;
    let mut may_be_block = None;

    for raw in text.lines() {
        if builder.cancelled.load(Ordering::Relaxed) {
            return;
        }
        let line = uncomment(raw);
        let item = line.trim_start();
        if item.is_empty() {
            continue;
        }
        let indent = line.len() - item.len();
        if line[..indent].contains('\t') {
            partial = true;
            continue;
        }
        if may_be_block.is_some_and(|block| indent > block) {
            continue;
        }
        may_be_block = None;
        let item_value = item.strip_prefix("- ").unwrap_or(item);
        let Some((key, value)) = key_value(item_value) else {
            continue;
        };
        if value.starts_with(['|', '>']) {
            may_be_block = Some(indent + usize::from(item.starts_with("- ")) * 2);
        }
        if indent == 0 {
            top = key;
            global_environment |= key == "env";
            if key == "jobs" && !value.is_empty() {
                partial = true;
            }
            continue;
        }
        if top == "defaults" && key == "working-directory" {
            defaults = value;
        }
        if top != "jobs" {
            continue;
        }
        if job_indent == 0 {
            job_indent = indent;
        }
        if indent == job_indent {
            if !value.is_empty() {
                partial = true;
            }
            jobs.push(Job::default());
            field = "";
            field_indent = 0;
            step_indent = 0;
            continue;
        }
        let Some(job) = jobs.last_mut() else { continue };
        if field_indent == 0 {
            field_indent = indent;
        }
        if indent == field_indent {
            field = key;
            match key {
                "runs-on" => {
                    job.runner = value;
                    job.dynamic |= value.starts_with(['[', '{', '$']);
                }
                "env" if !value.is_empty() => job.opaque_environment = true,
                "strategy" | "uses" | "container" | "services" | "if" | "with" => {
                    job.dynamic = true
                }
                "steps" => {
                    step_indent = 0;
                    partial |= !value.is_empty();
                }
                _ => {}
            }
            continue;
        }
        match field {
            "strategy" if key != "matrix" => {
                if let Some(value) = scalar(value).filter(|value| !value.is_empty()) {
                    job.matrix.entry(key).or_default().insert(value);
                }
            }
            "env" if value.starts_with("${{ matrix.") && value.ends_with("}}") => {
                job.variables.insert(
                    key,
                    value
                        .trim_start_matches("${{ matrix.")
                        .trim_end_matches("}}")
                        .trim(),
                );
            }
            "env"
                if !matches!(
                    (key, value),
                    ("CARGO_INCREMENTAL", "0" | "1")
                        | ("CARGO_TERM_COLOR", "auto" | "always" | "never")
                ) =>
            {
                job.opaque_environment = true;
            }
            "defaults" if key == "working-directory" => job.cwd = value,
            "steps" => {
                if step_indent == 0 && item.starts_with("- ") {
                    step_indent = indent;
                }
                let starts_step = indent == step_indent && item.starts_with("- ");
                if starts_step {
                    job.steps.push(Step::default());
                }
                if !starts_step && indent != step_indent + 2 {
                    continue;
                }
                let Some(step) = job.steps.last_mut() else {
                    continue;
                };
                match key {
                    "name" => step.name = value,
                    "run" => {
                        step.opaque |= !step.run.is_empty();
                        step.run = value;
                    }
                    "working-directory" => step.cwd = value,
                    "if" => step.guard = value,
                    "uses" | "env" | "with" => step.opaque = true,
                    "shell" if !matches!(value, "bash" | "sh" | "pwsh" | "powershell") => {
                        step.opaque = true
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    for job in &jobs {
        partial |= job.dynamic
            || global_environment
            || job.opaque_environment
            || !job.variables.is_empty();
        if job.steps.is_empty() {
            partial = true;
        }
        for step in &job.steps {
            partial |= !inspect_step(builder, path, defaults, job, step, global_environment);
        }
    }
    if partial || jobs.is_empty() {
        builder.partial(path, "dynamic or unsupported workflow steps");
    }
}

fn inspect_step(
    builder: &mut Builder<'_>,
    path: &str,
    defaults: &str,
    job: &Job<'_>,
    step: &Step<'_>,
    global_environment: bool,
) -> bool {
    if step.opaque {
        return false;
    }
    if step.run.is_empty() {
        return true;
    }
    let Some(run) = scalar(step.run) else {
        return false;
    };
    let Some(mut args) = shlex::split(&run) else {
        return false;
    };
    let cwd = [step.cwd, job.cwd, defaults, "."]
        .into_iter()
        .find(|value| !value.is_empty())
        .unwrap_or(".");
    let Some(cwd) = scalar(cwd).and_then(|cwd| resolve(".", &cwd)) else {
        return false;
    };
    if cwd != "." && !builder.inventory.directories.contains(&cwd) {
        return false;
    }
    let mut platforms = Vec::new();
    for (needle, runner, platform) in [
        ("runner.os == 'Linux'", "ubuntu", "linux"),
        ("runner.os == 'macOS'", "macos", "macos"),
        ("runner.os == 'Windows'", "windows", "windows"),
    ] {
        if step.guard.contains(needle) || job.runner.starts_with(runner) {
            platforms.push(platform.to_owned());
        }
    }

    let extra_matrix_environment = job
        .variables
        .keys()
        .any(|variable| args.last().and_then(|value| platform_operand(value)) != Some(*variable));
    let native = native_smoke(builder, &cwd, job, &mut args, &platforms);
    let known_environment =
        !global_environment && !job.opaque_environment && !extra_matrix_environment;
    let native_detected = native.is_some();
    if !native_detected
        && (run.contains(['$', '`', ';', '|', '>', '<', '&', '\n', '\r', '%'])
            || args
                .iter()
                .any(|arg| arg.contains(['*', '?', '[', ']']) && !arg.starts_with('-')))
    {
        return false;
    }
    let word = |index: usize| args.get(index).map(String::as_str).unwrap_or_default();
    let fallback;
    let kind = if native_detected {
        Kind::NativeSmoke
    } else {
        fallback = match (word(0), word(1)) {
            ("cargo", "fmt") if args.iter().any(|arg| arg == "--check") => Some(Kind::Formatting),
            ("cargo", "clippy") => Some(Kind::Lint),
            ("cargo", "check") => Some(Kind::StaticAnalysis),
            ("cargo", "build") | ("dotnet", "build") => Some(Kind::Compilation),
            ("cargo", "test") | ("dotnet", "test") => Some(Kind::Unit),
            ("dotnet", "format") if args.iter().any(|arg| arg == "--verify-no-changes") => {
                Some(Kind::Formatting)
            }
            ("npm" | "pnpm" | "yarn" | "bun", "run") => ecosystems::script_kind(word(2)),
            ("npm" | "pnpm" | "yarn" | "bun", "test") | ("pytest", _) => Some(Kind::Unit),
            ("ruff", "check") => Some(Kind::Lint),
            ("node", "--check") | ("tsc", "--noEmit") => Some(Kind::StaticAnalysis),
            ("python" | "python3", "-m") if word(2) == "pytest" || word(2) == "unittest" => {
                Some(Kind::Unit)
            }
            ("python" | "python3", _) => {
                let script = args
                    .iter()
                    .skip(1)
                    .find(|arg| !arg.starts_with('-') && arg.ends_with(".py"));
                script
                    .filter(|script| {
                        resolve(&cwd, script)
                            .is_some_and(|path| builder.inventory.files.contains(&path))
                    })
                    .and_then(|script| ecosystems::script_kind(filename(script)))
            }
            _ => None,
        };
        let Some(kind) = fallback else { return false };
        kind
    };
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let name = scalar(step.name)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| format!("{:?}", kind));
    let mut proposal = Proposal::new(&name, path, &cwd, kind, &args);
    // A literal command in a dynamic job is useful as a proposal. It does
    // not inherit the remote job's setup, variables or runtime.
    proposal.configured = known_environment
        && (native_detected || !job.dynamic && job.variables.is_empty() && step.guard.is_empty());
    proposal.platforms = platforms;
    proposal.dependencies.extend(native);
    if matches!(args.first().copied(), Some("npm" | "pnpm" | "yarn" | "bun"))
        && let Some(manifest) = builder
            .inventory
            .configs
            .get(&path_join(&cwd, "package.json"))
        && let Ok(manifest) = serde_json::from_str(manifest)
        && ecosystems::needs_package_dependencies(builder.inventory, &cwd, args[0], &manifest)
    {
        proposal.prerequisites.push("package dependencies".into());
    }
    builder.propose(proposal);
    true
}

fn platform_operand(value: &str) -> Option<&str> {
    value
        .strip_prefix("$env:")
        .or_else(|| value.strip_prefix('$'))
}

fn native_smoke(
    builder: &Builder<'_>,
    cwd: &str,
    job: &Job<'_>,
    args: &mut [String],
    platforms: &[String],
) -> Option<CheckId> {
    let host = std::env::consts::OS;
    if platforms.is_empty() || !platforms.iter().any(|platform| platform == host) {
        return None;
    }
    let script = if args.first().is_some_and(|arg| arg == "xvfb-run") {
        if args.get(1).is_none_or(|arg| arg != "-a") {
            return None;
        }
        3
    } else {
        1
    };
    if args.len() != script + 3 || !matches!(args[script - 1].as_str(), "python" | "python3") {
        return None;
    }
    let script_path = &args[script];
    if !filename(script_path)
        .trim_end_matches(".py")
        .split(['-', '_'])
        .any(|part| part == "smoke")
        || !script_path.ends_with(".py")
        || !resolve(cwd, script_path).is_some_and(|path| builder.inventory.files.contains(&path))
    {
        return None;
    }
    let executable = args[script + 1].strip_prefix("target/debug/")?;
    if executable.is_empty()
        || !executable
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        || matches!(executable, "." | "..")
    {
        return None;
    }
    let platform = format!("{host}/{}", std::env::consts::ARCH);
    let supplied = &args[script + 2];
    let direct = supplied == &platform;
    let matrix_platform = platform_operand(supplied)
        .and_then(|var| job.variables.get(var))
        .and_then(|field| job.matrix.get(field))
        .is_some_and(|values| values.contains(&platform));
    if !direct && !matrix_platform {
        return None;
    }
    let binary = if host == "windows" {
        executable.strip_suffix(".exe")?
    } else {
        executable
    };
    let build = builder.profile.checks.iter().find(|check| {
        if check.cwd != cwd || check.kind != Kind::Compilation {
            return false;
        }
        let Ok(cmd) = TestCommand::parse(&check.command) else {
            return false;
        };
        if cmd.program != "cargo" || cmd.args.first().is_none_or(|arg| arg != "build") {
            return false;
        }
        let mut flags = cmd.args[1..].iter();
        let mut workspace = false;
        while let Some(flag) = flags.next() {
            match flag.as_str() {
                "--bin" if flags.next().is_some_and(|bin| bin == binary) => {}
                "--workspace" => workspace = true,
                "--locked" | "--offline" | "--frozen" => {}
                _ => return false,
            }
        }
        has_cargo_binary_source(builder.inventory, cwd, binary, workspace)
    })?;
    args[script + 1] = format!("${{CARGO_TARGET_DIR}}/debug/{executable}");
    args[script + 2] = platform;
    Some(build.id.clone())
}

fn has_cargo_binary_source(
    inventory: &Inventory,
    cwd: &str,
    binary: &str,
    workspace: bool,
) -> bool {
    let workspace_manifest = workspace
        .then(|| inventory.configs.get(&path_join(cwd, "Cargo.toml")))
        .flatten()
        .and_then(|text| text.parse::<toml::Value>().ok());
    let workspace = workspace_manifest
        .as_ref()
        .and_then(|manifest| manifest.get("workspace"));
    inventory.configs.iter().any(|(path, text)| {
        let member = parent(path);
        if filename(path) != "Cargo.toml"
            || !(member == cwd
                || workspace.is_some_and(|workspace| {
                    let relative = if cwd == "." {
                        Some(member)
                    } else {
                        member
                            .strip_prefix(cwd)
                            .and_then(|suffix| suffix.strip_prefix('/'))
                    };
                    relative.is_some_and(|path| {
                        let matches = |key| {
                            workspace
                                .get(key)
                                .and_then(toml::Value::as_array)
                                .is_some_and(|patterns| {
                                    patterns
                                        .iter()
                                        .filter_map(toml::Value::as_str)
                                        .filter_map(|pattern| glob::Pattern::new(pattern).ok())
                                        .any(|pattern| {
                                            pattern.matches_with(
                                                path,
                                                glob::MatchOptions {
                                                    require_literal_separator: true,
                                                    ..Default::default()
                                                },
                                            )
                                        })
                                })
                        };
                        matches("members") && !matches("exclude")
                    })
                }))
        {
            return false;
        }
        let Ok(manifest) = text.parse::<toml::Value>() else {
            return false;
        };
        let Some(package) = manifest.get("package") else {
            return false;
        };
        let explicit = manifest
            .get("bin")
            .and_then(toml::Value::as_array)
            .and_then(|bins| {
                bins.iter()
                    .find(|target| target.get("name").and_then(toml::Value::as_str) == Some(binary))
            });
        if let Some(path) = explicit.and_then(|target| target.get("path")) {
            return path
                .as_str()
                .and_then(|path| resolve(member, path))
                .is_some_and(|path| inventory.files.contains(&path));
        }
        if explicit.is_none()
            && package.get("autobins").and_then(toml::Value::as_bool) == Some(false)
        {
            return false;
        }
        (package.get("name").and_then(toml::Value::as_str) == Some(binary)
            && inventory.has(member, "src/main.rs"))
            || inventory.has(member, &format!("src/bin/{binary}.rs"))
            || inventory.has(member, &format!("src/bin/{binary}/main.rs"))
    })
}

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

    let builds: BTreeMap<_, _> = builder
        .profile
        .checks
        .iter()
        .filter(|check| check.kind == Kind::Compilation)
        .filter_map(|check| {
            let cmd = TestCommand::parse(&check.command).ok()?;
            (cmd.program == "cargo"
                && cmd.args.first().is_some_and(|arg| arg == "build")
                && !cmd.args.iter().any(|arg| arg == "--release"))
            .then_some((check.cwd.clone(), check.id.clone()))
        })
        .collect();
    for check in &mut builder.profile.checks {
        if check.kind == Kind::NativeSmoke
            && check.command.contains("${CARGO_TARGET_DIR}")
            && let Some(id) = builds.get(&check.cwd)
        {
            check.dependencies.push(id.clone());
        }
    }
    Ok(())
}

#[derive(Default)]
struct Job<'a> {
    steps: Vec<Step<'a>>,
    runner: &'a str,
    cwd: &'a str,
    matrix: BTreeSet<&'a str>,
    variables: BTreeMap<&'a str, &'a str>,
    dynamic: bool,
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
                "runs-on" => job.runner = value,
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
                job.matrix.insert(value);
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
        partial |= job.dynamic;
        if job.steps.is_empty() {
            partial = true;
        }
        for step in &job.steps {
            partial |= !inspect_step(builder, path, defaults, job, step);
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

    let native = native_smoke(builder, &cwd, job, &mut args, &platforms);
    if !native
        && (run.contains(['$', '`', ';', '|', '>', '<', '&', '\n', '\r', '%'])
            || args
                .iter()
                .any(|arg| arg.contains(['*', '?', '[', ']']) && !arg.starts_with('-')))
    {
        return false;
    }
    let word = |index: usize| args.get(index).map(String::as_str).unwrap_or_default();
    let fallback;
    let kind = if native {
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
    proposal.configured = !job.dynamic && step.guard.is_empty() || native;
    proposal.platforms = platforms;
    builder.propose(proposal);
    true
}

fn native_smoke(
    builder: &Builder<'_>,
    cwd: &str,
    job: &Job<'_>,
    args: &mut [String],
    platforms: &[String],
) -> bool {
    let host = std::env::consts::OS;
    if platforms.is_empty() || !platforms.iter().any(|platform| platform == host) {
        return false;
    }
    let script = if args.first().is_some_and(|arg| arg == "xvfb-run") {
        if args.get(1).is_none_or(|arg| arg != "-a") {
            return false;
        }
        3
    } else {
        1
    };
    if args.len() != script + 3 || !matches!(args[script - 1].as_str(), "python" | "python3") {
        return false;
    }
    let script_path = &args[script];
    if !filename(script_path)
        .split(['-', '_'])
        .any(|part| part == "smoke")
        || !script_path.ends_with(".py")
        || !resolve(cwd, script_path).is_some_and(|path| builder.inventory.files.contains(&path))
    {
        return false;
    }
    let Some(executable) = args[script + 1].strip_prefix("target/debug/") else {
        return false;
    };
    if executable.is_empty()
        || !executable
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        || matches!(executable, "." | "..")
    {
        return false;
    }
    let platform = format!("{host}/{}", std::env::consts::ARCH);
    let supplied = &args[script + 2];
    let direct = supplied == &platform;
    let matrix_variable = supplied
        .strip_prefix('$')
        .and_then(|var| job.variables.get(var));
    if !direct && !(matrix_variable.is_some() && job.matrix.contains(platform.as_str())) {
        return false;
    }
    args[script + 1] = format!("${{CARGO_TARGET_DIR}}/debug/{executable}");
    args[script + 2] = platform;
    true
}

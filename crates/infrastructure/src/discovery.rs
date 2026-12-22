//! Bounded local repository inventory. This module never starts a subprocess.
mod ecosystems;
mod files;
mod workflows;

use axiom_engine::{
    checks::{Availability, CheckId, Definition, Kind, Profile},
    implementation::TestCommand,
};
use files::Directory;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::{Component, Path},
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_ENTRIES: usize = 12_000;
const MAX_PATH: usize = 1024;
const MAX_DEPTH: usize = 16;
const MAX_FILE_BYTES: usize = 384 * 1024;
const MAX_TOTAL_BYTES: usize = 8 * 1024 * 1024;
const MAX_PROPOSALS: usize = 180;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    Root,
    Cancelled,
    Input(String),
}

#[derive(Default)]
struct Inventory {
    files: BTreeSet<String>,
    directories: BTreeSet<String>,
    configs: BTreeMap<String, String>,
    inputs: BTreeMap<String, String>,
    partial: BTreeSet<String>,
    visited: usize,
    budget: ReadBudget,
    incomplete: bool,
}

fn path_join(parent: &str, name: &str) -> String {
    if parent == "." {
        name.into()
    } else {
        format!("{parent}/{name}")
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or(".", |(parent, _)| parent)
}

fn filename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn skip_directory(name: &str) -> bool {
    matches!(
        name,
        "target"
            | "node_modules"
            | "vendor"
            | "vendors"
            | "dist"
            | "build"
            | "_build"
            | "out"
            | "bin"
            | "obj"
            | "coverage"
            | "TestResults"
            | "__pycache__"
            | ".venv"
            | "venv"
            | ".tox"
            | ".nox"
            | ".pytest_cache"
            | ".ruff_cache"
            | ".next"
            | ".nuxt"
            | ".svelte-kit"
            | ".turbo"
            | ".cache"
            | ".git"
            | ".hg"
            | ".svn"
    )
}

fn config(path: &str) -> bool {
    let name = filename(path);
    matches!(
        name,
        "Cargo.toml"
            | "Cargo.lock"
            | "build.rs"
            | "rust-toolchain"
            | "rust-toolchain.toml"
            | ".rustfmt.toml"
            | "rustfmt.toml"
            | ".clippy.toml"
            | "clippy.toml"
            | "package.json"
            | "package-lock.json"
            | "npm-shrinkwrap.json"
            | "yarn.lock"
            | "pnpm-lock.yaml"
            | "pnpm-workspace.yaml"
            | "bun.lock"
            | "bun.lockb"
            | "bunfig.toml"
            | ".npmrc"
            | ".yarnrc"
            | ".yarnrc.yml"
            | ".pnp.cjs"
            | "tsconfig.json"
            | "jsconfig.json"
            | "turbo.json"
            | "nx.json"
            | "lerna.json"
            | "pyproject.toml"
            | "setup.cfg"
            | "setup.py"
            | "pytest.ini"
            | "tox.ini"
            | "uv.lock"
            | "poetry.lock"
            | "Pipfile"
            | "Pipfile.lock"
            | ".python-version"
            | "global.json"
            | "NuGet.Config"
            | "nuget.config"
            | "packages.lock.json"
            | "Directory.Build.props"
            | "Directory.Build.targets"
            | "Directory.Packages.props"
            | ".editorconfig"
            | ".gitignore"
            | ".gitmodules"
            | "Makefile"
            | "justfile"
    ) || path.ends_with(".cargo/config")
        || path.ends_with(".cargo/config.toml")
        || name.starts_with("requirements") && name.ends_with(".txt")
        || name.starts_with("tsconfig.") && name.ends_with(".json")
        || [
            "eslint",
            "prettier",
            "playwright",
            "vitest",
            "jest",
            "vite",
            "webpack",
            "cypress",
        ]
        .iter()
        .any(|tool| name.starts_with(&format!("{tool}.config.")))
        || name.starts_with(".eslintrc")
        || name.starts_with(".prettierrc")
        || [
            "sln",
            "slnx",
            "csproj",
            "fsproj",
            "vbproj",
            "props",
            "targets",
            "runsettings",
        ]
        .contains(&name.rsplit_once('.').map_or("", |(_, extension)| extension))
        || path.starts_with(".github/workflows/")
            && (path.ends_with(".yaml") || path.ends_with(".yml"))
        || path.starts_with(".github/actions/") && matches!(name, "action.yml" | "action.yaml")
}

struct ReadBudget(usize);

impl Default for ReadBudget {
    fn default() -> Self {
        Self(MAX_TOTAL_BYTES)
    }
}

impl ReadBudget {
    fn read(
        &mut self,
        mut file: std::fs::File,
        cancelled: &AtomicBool,
    ) -> std::io::Result<(Vec<u8>, String)> {
        let limit = MAX_FILE_BYTES.min(self.0);
        if file.metadata()?.len() > limit as u64 {
            return Err(std::io::Error::other("file budget"));
        }
        let mut bytes = Vec::new();
        let mut chunk = [0; 8 * 1024];
        while bytes.len() < limit {
            cancellation(cancelled).map_err(|_| std::io::Error::other("cancelled"))?;
            let next = chunk.len().min(limit - bytes.len());
            let count = file.read(&mut chunk[..next])?;
            self.0 -= count;
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..count]);
        }
        // Avoid a read past the shared limit, including if a file grows
        // while it is being scanned.
        if bytes.len() == limit && file.metadata()?.len() != limit as u64 {
            return Err(std::io::Error::other("file budget"));
        }
        let digest = format!("{:x}", Sha256::digest(&bytes));
        Ok((bytes, digest))
    }
}

fn cancellation(cancelled: &AtomicBool) -> Result<(), Error> {
    if cancelled.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

impl Inventory {
    fn walk(
        &mut self,
        directory: &Directory,
        relative: &str,
        depth: usize,
        cancelled: &AtomicBool,
    ) -> Result<(), Error> {
        cancellation(cancelled)?;
        if depth != 0 && directory.kind(Path::new(".git")).is_ok() {
            self.partial
                .insert(format!("{relative}: nested repository"));
            return Ok(());
        }
        let Ok(entries) = directory.entries() else {
            self.incomplete = true;
            self.partial
                .insert(format!("{relative}: unreadable directory"));
            return Ok(());
        };
        let mut names = Vec::new();
        for entry in entries {
            cancellation(cancelled)?;
            if self.visited == MAX_ENTRIES {
                self.incomplete = true;
                self.partial.insert(format!("{relative}: entry limit"));
                return Ok(());
            }
            self.visited += 1;
            match entry {
                Ok(name) => names.push(name),
                Err(_) => {
                    self.incomplete = true;
                    self.partial
                        .insert(format!("{relative}: unreadable directory entry"));
                    break;
                }
            }
        }
        names.sort();
        for name in names {
            cancellation(cancelled)?;
            let Some(label) = name.to_str().filter(|label| {
                !label.contains(['\\', ':']) && !label.chars().any(char::is_control)
            }) else {
                self.partial.insert(format!("{relative}: unsupported path"));
                continue;
            };
            let path = path_join(relative, label);
            if label == ".git" {
                continue;
            }
            if path.len() > MAX_PATH {
                self.incomplete = true;
                self.partial.insert(format!("{relative}: path limit"));
                continue;
            }
            match directory.kind(&name) {
                Ok(files::Kind::Directory) if label != ".git" => {
                    // Record skipped dependency directories as install signals only.
                    if label == "node_modules" {
                        self.directories.insert(path);
                    } else if !skip_directory(label)
                        || (label == "bin"
                            && filename(relative) == "src"
                            && self.has(parent(relative), "Cargo.toml"))
                    {
                        if depth == MAX_DEPTH {
                            self.incomplete = true;
                            self.partial.insert(format!("{path}: depth limit"));
                        } else if let Ok(child) = directory.directory(&name) {
                            self.directories.insert(path.clone());
                            self.walk(&child, &path, depth + 1, cancelled)?;
                        } else {
                            self.incomplete = true;
                            self.partial
                                .insert(format!("{path}: unavailable directory"));
                        }
                    }
                }
                Ok(files::Kind::File) => {
                    if config(&path) {
                        self.capture(directory, &name, &path, cancelled);
                    }
                    self.files.insert(path);
                }
                Ok(files::Kind::Other) => {
                    self.incomplete |= config(&path);
                    self.partial
                        .insert(format!("{path}: symlink or special file"));
                }
                Err(_) => {
                    self.incomplete = true;
                    self.partial.insert(format!("{path}: unavailable entry"));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn capture(&mut self, directory: &Directory, name: &Path, path: &str, cancelled: &AtomicBool) {
        let Ok((bytes, digest)) = directory
            .file(name)
            .and_then(|file| self.budget.read(file, cancelled))
        else {
            self.incomplete = true;
            self.partial
                .insert(format!("{path}: unreadable or oversized input"));
            return;
        };
        self.inputs.insert(path.into(), digest);
        if matches!(filename(path), "bun.lockb") {
            return;
        }
        match String::from_utf8(bytes) {
            Ok(text) => {
                self.configs.insert(path.into(), text);
            }
            Err(_) => {
                self.partial.insert(format!("{path}: unsupported encoding"));
            }
        }
    }

    fn has(&self, parent: &str, name: &str) -> bool {
        self.files.contains(&path_join(parent, name))
            || self.directories.contains(&path_join(parent, name))
    }
}

struct Builder<'a> {
    inventory: &'a Inventory,
    cancelled: &'a AtomicBool,
    root: &'a Path,
    profile: Profile,
    keys: BTreeMap<(String, String), usize>,
    tools: BTreeMap<String, ToolLocation>,
}

struct Proposal<'a> {
    name: &'a str,
    origin: &'a str,
    cwd: &'a str,
    kind: Kind,
    args: &'a [&'a str],
    configured: bool,
    paths: Vec<String>,
    prerequisites: Vec<String>,
    platforms: Vec<String>,
    dependencies: Vec<CheckId>,
}

impl<'a> Proposal<'a> {
    fn new(name: &'a str, origin: &'a str, cwd: &'a str, kind: Kind, args: &'a [&'a str]) -> Self {
        Self {
            name,
            origin,
            cwd,
            kind,
            args,
            configured: false,
            paths: vec![cwd.into()],
            prerequisites: vec![],
            platforms: vec![],
            dependencies: vec![],
        }
    }
}

impl Builder<'_> {
    fn partial(&mut self, origin: &str, reason: &str) {
        self.profile.partial.push(format!("{origin}: {reason}"));
    }

    fn signal(&mut self, path: &str, signal: &str) {
        self.profile.signals.push(format!("{path}: {signal}"));
    }

    fn technology(&mut self, path: &str, technology: &str) {
        self.profile.technologies.push(technology.into());
        self.profile.components.entry(path.into()).or_default();
    }

    fn propose(&mut self, proposal: Proposal<'_>) {
        let Proposal {
            name,
            origin,
            cwd,
            kind,
            args,
            configured,
            paths,
            prerequisites,
            platforms,
            dependencies,
        } = proposal;
        if self.cancelled.load(Ordering::Relaxed) {
            return;
        }
        let Ok(command) = shlex::try_join(args.iter().copied()) else {
            return;
        };
        if TestCommand::parse(&command).is_err() {
            self.partial(origin, "unsupported command");
            return;
        }
        let key = (cwd.to_owned(), command.clone());
        let Some(tool) = args.first() else { return };
        let mut missing = prerequisites.clone();
        let tools = std::iter::once(*tool).chain(if *tool == "xvfb-run" {
            args.get(2).copied()
        } else {
            None
        });
        let mut prerequisites = prerequisites;
        for tool in tools {
            prerequisites.push(tool.into());
            match *self
                .tools
                .entry(tool.into())
                .or_insert_with(|| installed(self.root, tool))
            {
                ToolLocation::Native => {}
                ToolLocation::ShellShim => missing.push(format!(
                    "{tool} (native executable required; shell shim found)"
                )),
                ToolLocation::Absent => missing.push(tool.into()),
            }
        }
        let availability = if !missing.is_empty() {
            Availability::Missing(missing)
        } else if configured {
            Availability::Available
        } else {
            Availability::Suggested
        };
        if let Some(position) = self.keys.get(&key) {
            let previous = &mut self.profile.checks[*position];
            if !previous.origin.split(", ").any(|value| value == origin) {
                previous.origin.push_str(", ");
                previous.origin.push_str(origin);
            }
            previous.prerequisites.extend(prerequisites);
            previous.prerequisites.sort();
            previous.prerequisites.dedup();
            previous.availability = merge_availability(&previous.availability, availability);
            if !previous.platforms.is_empty() {
                if platforms.is_empty() {
                    previous.platforms.clear();
                } else {
                    previous.platforms.extend(platforms);
                    previous.platforms.sort();
                    previous.platforms.dedup();
                }
            }
            return;
        }
        if self.profile.checks.len() == MAX_PROPOSALS {
            self.profile.incomplete = true;
            self.partial(".", "proposal limit");
            return;
        }
        let id = CheckId(format!("{:x}", Sha256::digest(format!("{cwd}\n{command}"))));
        self.keys.insert(key, self.profile.checks.len());
        self.profile.checks.push(Definition {
            id,
            name: name.into(),
            origin: origin.into(),
            command,
            cwd: cwd.into(),
            paths,
            prerequisites,
            platforms,
            kind,
            dependencies,
            timeout_secs: 300,
            approved: false,
            required: false,
            availability,
        });
    }
}

fn merge_availability(current: &Availability, new: Availability) -> Availability {
    match (current, new) {
        (Availability::Missing(current), Availability::Missing(mut new)) => {
            new.extend(current.iter().cloned());
            new.sort();
            new.dedup();
            Availability::Missing(new)
        }
        (Availability::Missing(_), _) => current.clone(),
        (_, missing @ Availability::Missing(_)) => missing,
        (Availability::Available, _) | (_, Availability::Available) => Availability::Available,
        _ => Availability::Suggested,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToolLocation {
    Native,
    ShellShim,
    Absent,
}

fn installed(root: &Path, tool: &str) -> ToolLocation {
    let Some(paths) = std::env::var_os("PATH") else {
        return ToolLocation::Absent;
    };
    find_tool(root, tool, std::env::split_paths(&paths), cfg!(windows))
}

fn find_tool(
    root: &Path,
    tool: &str,
    paths: impl IntoIterator<Item = std::path::PathBuf>,
    windows: bool,
) -> ToolLocation {
    let native = if windows {
        format!("{tool}.exe")
    } else {
        tool.into()
    };
    let mut shim = false;
    for directory in paths.into_iter().filter(|path| path.is_absolute()) {
        let available = |name: &str| {
            let file = directory.join(name);
            let Ok(metadata) = file.metadata() else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if !windows && metadata.permissions().mode() & 0o111 == 0 {
                    return false;
                }
            }
            metadata.is_file()
                && dunce::canonicalize(file).is_ok_and(|path| !path.starts_with(root))
        };
        if available(&native) {
            return ToolLocation::Native;
        }
        if windows
            && ["cmd", "bat"]
                .iter()
                .any(|extension| available(&format!("{tool}.{extension}")))
        {
            shim = true;
        }
    }
    if shim {
        ToolLocation::ShellShim
    } else {
        ToolLocation::Absent
    }
}

/// Relative paths may contain interior parent components when resolving
/// dependencies, but cannot leave the repository.
fn resolve(cwd: &str, name: &str) -> Option<String> {
    if name.contains(['\\', ':']) || name.chars().any(char::is_control) {
        return None;
    }
    let mut inherited = Vec::new();
    for component in Path::new(cwd)
        .components()
        .chain(Path::new(name).components())
    {
        match component {
            Component::Normal(value) => inherited.push(value.to_str()?),
            Component::CurDir => {}
            Component::ParentDir => {
                inherited.pop()?;
            }
            _ => return None,
        }
    }
    Some(if inherited.is_empty() {
        ".".into()
    } else {
        inherited.join("/")
    })
}

/// Inspect the selected local root. Run this blocking call on an owned worker.
/// Paths and reads are bounded independently of repository size.
pub fn scan(root: &Path, cancelled: &AtomicBool) -> Result<Profile, Error> {
    scan_for(root, cancelled, None)
}

pub(crate) fn scan_for(
    root: &Path,
    cancelled: &AtomicBool,
    saved: Option<&Profile>,
) -> Result<Profile, Error> {
    cancellation(cancelled)?;
    let root = dunce::canonicalize(root).map_err(|_| Error::Root)?;
    let directory = Directory::open(&root).map_err(|_| Error::Root)?;
    let mut inventory = Inventory::default();
    inventory.walk(&directory, ".", 0, cancelled)?;
    let mut builder = Builder {
        inventory: &inventory,
        cancelled,
        root: &root,
        profile: Profile::default(),
        keys: BTreeMap::new(),
        tools: BTreeMap::new(),
    };
    ecosystems::inspect(&mut builder)?;
    workflows::inspect(&mut builder)?;
    cancellation(cancelled)?;
    let mut profile = builder.profile;
    profile.distinguish_directories();
    profile.incomplete |= inventory.incomplete;
    profile.inputs = std::mem::take(&mut inventory.inputs);
    for check in &mut profile.checks {
        cancellation(cancelled)?;
        if let Err(Error::Input(path)) = bind_definition(
            &root,
            check,
            &mut profile.inputs,
            &mut inventory.budget,
            cancelled,
        ) {
            profile.incomplete = true;
            let missing = format!("{path}: unavailable verification input");
            profile.partial.push(missing.clone());
            check.availability =
                merge_availability(&check.availability, Availability::Missing(vec![missing]));
        }
    }
    cancellation(cancelled)?;
    if let Some(saved) = saved {
        recheck(&inventory, &mut profile, saved);
    }
    profile.partial.extend(inventory.partial);
    if profile.checks.is_empty() {
        profile.partial.push(".: no local checks identified".into());
    }
    for values in [
        &mut profile.technologies,
        &mut profile.signals,
        &mut profile.partial,
    ] {
        values.sort();
        values.dedup();
        values.truncate(128);
    }
    Ok(profile)
}

fn package_script(command: &TestCommand) -> Option<&str> {
    match command.args.as_slice() {
        [run, script, ..] if run == "run" => Some(script),
        [test, ..] if test == "test" => Some("test"),
        _ => None,
    }
}

/// Re-evaluate the selected invocation itself, including operator-added scripts
/// which need not have appeared among the original suggestions.
fn recheck(inventory: &Inventory, fresh: &mut Profile, saved: &Profile) {
    let scanned = std::mem::replace(&mut fresh.checks, saved.checks.clone());
    for check in &mut fresh.checks {
        let Ok(cmd) = TestCommand::parse(&check.command) else {
            continue;
        };
        if let Some(proposal) = scanned
            .iter()
            .find(|c| c.cwd == check.cwd && TestCommand::parse(&c.command).as_ref() == Ok(&cmd))
            && matches!(proposal.availability, Availability::Missing(_))
        {
            check.availability.clone_from(&proposal.availability);
        }
        if matches!(cmd.program.as_str(), "npm" | "pnpm" | "yarn" | "bun")
            && package_script(&cmd).is_some()
            && let Some(manifest) = inventory
                .configs
                .get(&path_join(&check.cwd, "package.json"))
            && let Ok(manifest) = serde_json::from_str(manifest)
            && ecosystems::needs_package_dependencies(
                inventory,
                &check.cwd,
                &cmd.program,
                &manifest,
            )
        {
            check.availability = merge_availability(
                &check.availability,
                Availability::Missing(vec!["package dependencies".into()]),
            );
        }
    }
}

/// Bind explicit local executables and identifiable interpreter script
/// operands in approved commands. Compiled artifacts and syntax operands
/// are candidate inputs whose freshness is carried by the candidate SHA.
pub fn bind(root: &Path, profile: &mut Profile) -> Result<(), Error> {
    let root = dunce::canonicalize(root).map_err(|_| Error::Root)?;
    let mut budget = ReadBudget::default();
    let cancelled = AtomicBool::new(false);
    for check in profile.checks.iter().filter(|check| check.approved) {
        bind_definition(&root, check, &mut profile.inputs, &mut budget, &cancelled)?;
    }
    Ok(())
}

fn bind_definition(
    root: &Path,
    check: &Definition,
    inputs: &mut BTreeMap<String, String>,
    budget: &mut ReadBudget,
    cancelled: &AtomicBool,
) -> Result<(), Error> {
    let command =
        TestCommand::parse(&check.command).map_err(|_| Error::Input(check.command.clone()))?;
    let program = command.program.as_str();
    if matches!(program, "npm" | "yarn" | "pnpm" | "bun") {
        let script = package_script(&command);
        if let Some(script) = script {
            let path = path_join(&check.cwd, "package.json");
            let (bytes, digest) = files::file_at(root, &path)
                .and_then(|file| budget.read(file, cancelled))
                .map_err(|_| Error::Input(path.clone()))?;
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|_| Error::Input(path.clone()))?;
            inputs.insert(path, digest);
            for name in [
                format!("pre{script}"),
                script.into(),
                format!("post{script}"),
            ] {
                if let Some(body) = value
                    .get("scripts")
                    .and_then(|scripts| scripts.get(&name))
                    .and_then(serde_json::Value::as_str)
                    && let Ok(command) = TestCommand::parse(body)
                    && !body.contains([';', '$', '`', '&', '|', '>', '<'])
                {
                    bind_script(root, &check.cwd, &command, inputs, budget, cancelled)?;
                }
            }
        }
        return Ok(());
    }
    bind_script(root, &check.cwd, &command, inputs, budget, cancelled)
}

fn bind_script(
    root: &Path,
    cwd: &str,
    command: &TestCommand,
    inputs: &mut BTreeMap<String, String>,
    budget: &mut ReadBudget,
    cancelled: &AtomicBool,
) -> Result<(), Error> {
    let program = command.program.as_str();
    let (program, args) =
        if program == "xvfb-run" && command.args.first().is_some_and(|arg| arg == "-a") {
            let Some((program, args)) = command
                .args
                .split_first()
                .and_then(|(_, args)| args.split_first())
            else {
                return Ok(());
            };
            (program.as_str(), args)
        } else {
            (program, command.args.as_slice())
        };
    let file = if program.contains(['/', '\\']) {
        Some(program)
    } else if matches!(
        program,
        "python" | "python3" | "node" | "bun" | "ruby" | "perl" | "sh" | "bash"
    ) && !args
        .iter()
        .any(|arg| matches!(arg.as_str(), "-m" | "-c" | "-e" | "--eval" | "--check"))
    {
        args.iter()
            .find(|arg| !arg.starts_with('-'))
            .map(String::as_str)
    } else {
        None
    };
    if let Some(file) = file {
        let path = resolve(cwd, file).ok_or_else(|| Error::Input(file.into()))?;
        #[cfg(windows)]
        let path = if file == program && Path::new(&path).extension().is_none() {
            format!("{path}.exe")
        } else {
            path
        };
        let (_, digest) = files::file_at(root, &path)
            .and_then(|file| budget.read(file, cancelled))
            .map_err(|_| Error::Input(path.clone()))?;
        inputs.insert(path, digest);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_windows_shims_from_native_executables() {
        let repo = tempfile::tempdir().unwrap();
        let tools = tempfile::tempdir().unwrap();
        let find = || find_tool(repo.path(), "npm", [tools.path().to_owned()], true);
        assert!(find() == ToolLocation::Absent);
        std::fs::write(tools.path().join("npm.cmd"), "@echo fixture").unwrap();
        assert!(find() == ToolLocation::ShellShim);
        std::fs::write(tools.path().join("npm.exe"), "fixture").unwrap();
        assert!(find() == ToolLocation::Native);
    }
}

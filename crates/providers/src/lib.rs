//! Local T3 Code discovery through the public host CLI.

mod cli;
mod linked;
pub use cli::{
    T3,
    config::{ServiceFailure, WorkerPaths, WorkerTools},
};

use axiom_engine::provider::{Discover, Discovery, DiscoveryError, Operation, Readiness, Support};
use semver::Version;
use serde_json::Value;
use std::collections::BTreeMap;

impl Discover for T3 {
    async fn discover(&self) -> Result<Discovery, DiscoveryError> {
        discover(&cli::locate().await?).await
    }
}

// Neither captured channel may appear in an error, a Debug dump or the UI.
enum Reply {
    Success(String),
    Failure(String),
}

trait Probe {
    fn fresh_readiness(&self) -> Readiness {
        Readiness::NotReady
    }

    async fn fresh_home(&self) -> bool {
        false
    }

    async fn run(&self, args: &[&str]) -> Result<Reply, DiscoveryError>;
}

fn command_output(reply: Reply) -> Result<String, DiscoveryError> {
    match reply {
        Reply::Success(text) => Ok(text),
        Reply::Failure(error) if error.trim() == "Permission denied" => Err(DiscoveryError::Denied),
        Reply::Failure(_) => Err(DiscoveryError::Failed),
    }
}

async fn version(cli: &impl Probe) -> Result<Version, DiscoveryError> {
    let version = command_output(cli.run(&["--version"]).await?)?;
    version
        .trim()
        .strip_prefix("t3 v")
        .and_then(|v| Version::parse(v).ok())
        .ok_or(DiscoveryError::InvalidOutput)
}

async fn discover(cli: &impl Probe) -> Result<Discovery, DiscoveryError> {
    use Operation::*;
    use Support::*;

    let version = version(cli).await?;
    // On Linux the 0.1.16 status and list commands initialize an empty
    // T3 home, including secrets, even when no server has ever run there.
    let mut result = Discovery {
        version: version.to_string(),
        server: Readiness::Unverified,
        // The host CLI has no provider health command. Never infer provider
        // authentication from service settings, model options or reachability.
        provider: Readiness::Unverified,
        controls: BTreeMap::from([
            (Stop, Unsupported),
            (Resume, Unsupported),
            (Usage, Unsupported),
            (LinkedTarget, Unsupported),
        ]),
    };
    let Ok(Reply::Success(root)) = cli.run(&["--help"]).await else {
        return Ok(result);
    };
    let Some(commands) = section(&root, "SUBCOMMANDS") else {
        return Ok(result);
    };

    if !commands.contains(&"status") {
        result.controls.insert(Status, Unsupported);
    } else if let Ok(Reply::Success(help)) = cli.run(&["status", "--help"]).await {
        result
            .controls
            .insert(Status, flags(&help, "status", &["--json"]));
        if result.require(Status).is_ok()
            && (cli.fresh_home().await || !valid_status(cli.run(&["status", "--json"]).await))
        {
            result.controls.insert(Status, Unverified);
        }
    }

    let thread_help;
    let threads = if commands.contains(&"thread") {
        let Ok(Reply::Success(help)) = cli.run(&["thread", "--help"]).await else {
            return Ok(result);
        };
        thread_help = help;
        let Some(names) = section(&thread_help, "SUBCOMMANDS") else {
            return Ok(result);
        };
        names
    } else {
        Vec::new()
    };

    for (name, operation, wait) in [
        ("start", Start, Some(StartAndWait)),
        ("send", Send, Some(SendAndWait)),
        ("list", List, None),
        ("show", Show, None),
        ("configure", Configure, None),
    ] {
        if !threads.contains(&name) {
            result.controls.insert(operation, Unsupported);
            if let Some(wait) = wait {
                result.controls.insert(wait, Unsupported);
            }
            continue;
        }
        let Ok(Reply::Success(help)) = cli.run(&["thread", name, "--help"]).await else {
            continue;
        };
        let command = format!("thread {name}");
        result
            .controls
            .insert(operation, flags(&help, &command, &["--json"]));
        if let Some(wait) = wait {
            result
                .controls
                .insert(wait, flags(&help, &command, &["--json", "--wait"]));
        }
        if operation == List
            && result.version == T3::VERSION
            && result.require(List).is_ok()
            && flags(&help, &command, &["--project"]) == Supported
        {
            result.server = server_readiness(cli).await.unwrap_or(Readiness::Unverified);
        }
    }
    Ok(result)
}

// Only inspect names in a help section. Mentions in descriptions, usage
// examples or help for a different command do not advertise a control.
fn section<'a>(help: &'a str, heading: &str) -> Option<Vec<&'a str>> {
    let mut lines = help.lines();
    lines.find(|line| line.trim() == heading)?;
    let names = lines
        .take_while(|line| line.starts_with(' '))
        // T3's declarations are in column three. More deeply indented lines
        // continue a description and can themselves begin with an option.
        .filter_map(|line| line.strip_prefix("  "))
        .filter(|line| !line.starts_with(char::is_whitespace))
        .filter_map(|line| line.split_whitespace().next())
        .collect::<Vec<_>>();
    (!names.is_empty()).then_some(names)
}

fn flags(help: &str, command: &str, required: &[&str]) -> Support {
    let usage = format!("t3 {command} [flags]");
    if !help
        .lines()
        .any(|line| line.trim_start().starts_with(&usage))
    {
        return Support::Unverified;
    }
    match section(help, "FLAGS") {
        Some(names) if required.iter().all(|flag| names.contains(flag)) => Support::Supported,
        Some(_) => Support::Unsupported,
        None => Support::Unverified,
    }
}

fn valid_status(reply: Result<Reply, DiscoveryError>) -> bool {
    let Ok(Reply::Success(text)) = reply else {
        return false;
    };
    serde_json::from_str::<Value>(&text)
        .is_ok_and(|event| event["service"]["supported"].is_boolean())
}

// A project-independent read. Avoid enumerating the user's real threads.
// v0.1.16 prints diagnostics on stderr even with --json.
const NIL_PROJECT: &str = "00000000-0000-0000-0000-000000000000";

fn project_missing(error: &str, identifier: &str) -> bool {
    error
        == format!(
            "No T3 Code project matches '{identifier}'. Pass a project id or a path inside a project."
        )
}

async fn server_readiness(cli: &impl Probe) -> Result<Readiness, DiscoveryError> {
    // All callers, including the linked inventory, share this boundary.
    if cli.fresh_home().await {
        return Ok(cli.fresh_readiness());
    }
    let reply = cli
        .run(&["thread", "list", "--project", NIL_PROJECT, "--json"])
        .await?;
    if let Reply::Failure(error) = &reply {
        let error = error.trim();
        if project_missing(error, NIL_PROJECT) {
            return Ok(Readiness::Ready);
        }
        if error.starts_with("No running T3 Code server uses ")
            && error.ends_with(". Start T3 Code, then retry.")
        {
            return Ok(Readiness::NotReady);
        }
    }
    let text = match command_output(reply) {
        Err(DiscoveryError::Failed) => return Ok(Readiness::Unverified),
        result => result?,
    };
    // No real threads are expected for the nil project. A non-empty
    // response, including an array of errors, has unknown semantics.
    let events: Vec<Value> =
        serde_json::from_str(&text).map_err(|_| DiscoveryError::InvalidOutput)?;
    Ok(if events.is_empty() {
        Readiness::Ready
    } else {
        Readiness::Unverified
    })
}

#[cfg(test)]
mod tests;

mod threads;
pub use threads::{LocalCli, PlanningRegistration, WorkerCli};

#[cfg(target_os = "linux")]
pub use cli::service::WorkerService;

#[cfg(target_os = "macos")]
pub use cli::native::guardian_entry;
#[cfg(any(windows, target_os = "macos"))]
pub use cli::native::{REQUIREMENTS, WorkerService, native_settings};

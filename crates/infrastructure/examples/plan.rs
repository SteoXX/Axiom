//! Explicit live qualification only. The output belongs to the private profile.
#[path = "planning/gate.rs"]
mod gate;

use axiom_engine::{
    clarification::ProjectId,
    planning::{Input, Journal, Model, Planner, State},
};
use axiom_infrastructure::SqliteJournal;
use axiom_providers::T3;
use std::path::Path;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [profile, project, path, action, model] = args.as_slice() else {
        return Err(
            "Usage: plan ABSOLUTE_PROFILE T3_PROJECT_UUID INPUT_JSON start|inspect|read sol (inspect/read also accept sol-high or astra)"
                .into(),
        );
    };
    let project = ProjectId::parse(project).map_err(|_| "invalid T3 project")?;
    let model = match model.as_str() {
        "sol" => Model::SolMedium,
        _ if action == "start" => return Err("live planning requires sol medium".into()),
        "sol-high" => Model::SolHigh,
        "astra" => Model::AstraHigh,
        _ => return Err("select sol-high, sol or astra".into()),
    };
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|_| "cannot read input")?;
    let input: Input = serde_json::from_slice(&bytes).map_err(|_| "invalid input JSON")?;
    let journal = SqliteJournal::open(Path::new(profile))
        .await
        .map_err(|e| format!("{e:?}"))?
        .with_start_profile(|| Box::pin(axiom_providers::WorkerCli::start_profile()));
    let stored = journal
        .generation(input.run)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let result = match (action.as_str(), stored) {
        ("start", None) => {
            gate::require()?;
            let planner = Planner {
                journal,
                threads: local().await?,
            };
            planner
                .start(input, project, model)
                .await
                .map_err(|e| format!("{e:?}"))?
        }
        ("inspect" | "read", Some(g))
            if g.input == input && g.t3_project == project && g.model == model =>
        {
            if action == "read" || !g.state.pending() {
                g
            } else {
                let planner = Planner {
                    journal,
                    threads: local().await?,
                };
                planner
                    .inspect(input.run)
                    .await
                    .map_err(|e| format!("{e:?}"))?
            }
        }
        _ => return Err("unknown action, duplicate start or mismatched generation".into()),
    };
    if result.state == State::NativePending {
        let binding = result.binding.as_ref().ok_or("missing thread")?;
        eprintln!(
            "Open the original T3 thread {} in project {}.",
            binding.thread, project
        );
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&result.state).map_err(|_| "invalid state")?
    );
    Ok(())
}

async fn local() -> Result<axiom_providers::LocalCli, String> {
    T3.local()
        .await
        .map_err(|e| format!("{e:?}"))?
        .1
        .ok_or_else(|| "qualified local T3 unavailable".into())
}

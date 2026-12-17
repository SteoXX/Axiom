//! Explicit live qualification only. Requires a disposable repository and profile.
use axiom_engine::feature::{AgentStatus, Error, Feature, Journal};
use axiom_infrastructure::{Git, SqliteJournal};
use axiom_providers::T3;
use std::{path::PathBuf, time::Duration};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let args: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [profile, repository, root] = &args[..] else {
        return Err(Error::InvalidInput);
    };
    let (_, threads) = T3.local().await.map_err(|_| Error::Uncertain)?;
    let engine = Feature {
        journal: SqliteJournal::open(profile)
            .await?
            .with_start_profile(|| Box::pin(axiom_providers::WorkerCli::start_profile())),
        git: Git,
        threads: threads.ok_or(Error::Uncertain)?,
    };
    if engine.journal.current().await?.is_none() {
        engine.start(0, repository, root,
            "In the current directory run exactly this shell command after the initial checks, then stop. Do not edit any other files.\n(pwd -P && git symbolic-ref --short HEAD && git rev-parse HEAD && echo axiom-isolation) > isolation.txt"
        ).await?;
    }
    for _ in 0..60 {
        let run = engine.reconcile().await?;
        match run.binding.ok_or(Error::Uncertain)?.status {
            AgentStatus::Running => tokio::time::sleep(Duration::from_secs(2)).await,
            AgentStatus::Completed => {
                let proof = tokio::fs::read_to_string(run.path.join("isolation.txt"))
                    .await
                    .map_err(|_| Error::Uncertain)?;
                let expected = format!(
                    "{}\n{}\n{}\naxiom-isolation\n",
                    run.path.display(),
                    run.branch,
                    run.base
                );
                if proof != expected {
                    return Err(Error::Uncertain);
                }
                println!("Matched working directory, branch and base {}", run.base);
                return Ok(());
            }
            _ => return Err(Error::Uncertain),
        }
    }
    Err(Error::Uncertain)
}

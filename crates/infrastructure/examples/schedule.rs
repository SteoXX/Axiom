//! Explicit live qualification. Use a fresh profile and synthetic inputs.
//! One command performs at most one planning launch. Review in Canvas.
#[path = "planning/gate.rs"]
mod gate;

use axiom_engine::{
    catalog::{Change, Registration, Target},
    clarification::ProjectId,
    ids::{RequestId, RunId},
    planning::{Journal, Model, Planner, Scope, review::Request},
    profiles::{Change as Edit, Slot},
};
use axiom_infrastructure::SqliteJournal;
use axiom_providers::T3;
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    name: String,
    t3: String,
    brief: String,
    conventions: String,
    criteria: Vec<String>,
    repositories: Vec<Repo>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Repo {
    path: PathBuf,
    checks: Vec<String>,
    write: Vec<String>,
}

fn error(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

async fn qualification_profiles(db: &SqliteJournal, project: ProjectId) -> Result<(), String> {
    let mut catalog = db.profiles(project).await.map_err(error)?;
    for slot in [Slot::Worker, Slot::Reviewer] {
        let template = catalog.selected(slot);
        let mut definition = template.definition.clone();
        definition.preferred = Some(Model::TerraHigh);
        definition.fallback = None;
        catalog = db
            .change_profiles(
                project,
                catalog.revision,
                Edit::Create(template.role, definition),
            )
            .await
            .map_err(error)?;
        let id = catalog
            .profiles
            .last()
            .ok_or("Missing qualification profile")?
            .id;
        catalog = db
            .change_profiles(project, catalog.revision, Edit::Select(slot, id))
            .await
            .map_err(error)?;
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let path = std::env::var_os("AXIOM_DATA_DIR").ok_or("Set AXIOM_DATA_DIR")?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [action, source] = args.as_slice() else {
        return Err("schedule plan FIXTURE.json | inspect RUN_UUID".into());
    };
    let journal = SqliteJournal::open(&PathBuf::from(path))
        .await
        .map_err(error)?
        .with_start_profile(|| Box::pin(axiom_providers::WorkerCli::start_profile()));
    let threads = T3.local().await.map_err(error)?.1.ok_or("T3 unavailable")?;
    let planner = Planner { journal, threads };
    let db = &planner.journal;
    let g = match action.as_str() {
        "plan" => {
            gate::require()?;
            let input: Fixture =
                serde_json::from_slice(&tokio::fs::read(source).await.map_err(error)?)
                    .map_err(error)?;
            let t3 = ProjectId::parse(&input.t3).map_err(error)?;
            let rev = db.catalog().await.map_err(error)?.revision;
            let mut catalog = db
                .change_catalog(rev, Change::Create(input.name, Some(t3)))
                .await
                .map_err(error)?;
            let owner = catalog.projects.last().ok_or("Missing project")?.id;
            let mut repositories = Vec::new();
            for repo in input.repositories {
                catalog = db
                    .change_catalog(
                        catalog.revision,
                        Change::Attach(
                            owner,
                            Registration {
                                profile: None,
                                target: Target::Local(repo.path),
                                base: "main".into(),
                                checks: repo.checks,
                            },
                        ),
                    )
                    .await
                    .map_err(error)?;
                let saved = catalog
                    .project(owner)
                    .and_then(|p| p.repositories.last())
                    .ok_or("Missing repository")?;
                repositories.push(Scope {
                    repository: saved.id,
                    read: vec![".".into()],
                    write: repo.write,
                });
            }
            let request = Request {
                request: RequestId::new(),
                run: RunId::new(),
                brief: input.brief,
                criteria: input.criteria,
                conventions: input.conventions,
                repositories,
                impacts: Default::default(),
            };
            println!("run {}", request.run);
            qualification_profiles(db, owner).await?;
            let settings = db
                .settings(owner)
                .await
                .map_err(error)?
                .effective()
                .map_err(error)?;
            planner
                .request(
                    catalog.project(owner).ok_or("Missing project")?,
                    request,
                    Model::SolMedium,
                    settings,
                )
                .await
                .map_err(error)?
        }
        "inspect" => {
            let run = RunId::parse(source).map_err(error)?;
            let current = db
                .generation(run)
                .await
                .map_err(error)?
                .ok_or("Missing run")?;
            if current.state.pending() {
                planner.inspect_exact(&current).await.map_err(error)?
            } else {
                current
            }
        }
        _ => return Err("Unknown command".into()),
    };
    println!(
        "sequence {} · {} tasks",
        g.sequence,
        g.plan().map_or(0, |p| p.tasks.len())
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn planning_freezes_qualification_copies_without_changing_builtins() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let project = db
            .change_catalog(0, Change::Create("Fixture".into(), None))
            .await
            .unwrap()
            .projects[0]
            .id;
        qualification_profiles(&db, project).await.unwrap();
        let pins = db
            .settings(project)
            .await
            .unwrap()
            .effective()
            .unwrap()
            .profiles
            .unwrap();
        let original = db.profiles(project).await.unwrap();
        assert!(pins.agents[&Slot::Planner].profile.builtin);
        for slot in [Slot::Worker, Slot::Reviewer] {
            let profile = &pins.agents[&slot].profile;
            assert!(!profile.builtin);
            assert_eq!(profile.definition.preferred, Some(Model::TerraHigh));
            assert_eq!(profile.definition.fallback, None);
            assert_eq!(original.builtin(profile.role).definition.preferred, None);
        }
    }
}

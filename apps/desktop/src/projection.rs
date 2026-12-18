use crate::profile_path;
use axiom_engine::{
    clarification::ProjectId, decisions::Decision, history::Error, ids::RunId, planning::TaskId,
};
use axiom_infrastructure::SqliteJournal;
pub(crate) use axiom_infrastructure::timeline::Details;
use std::collections::BTreeMap;

async fn journal() -> Result<SqliteJournal, Error> {
    crate::open_journal(&profile_path().ok_or(Error::Storage)?)
        .await
        .map_err(|_| Error::Storage)
}

pub(crate) async fn durations(project: ProjectId) -> Result<BTreeMap<RunId, u64>, Error> {
    journal().await?.durations(project).await
}

pub(crate) async fn archive(project: Option<ProjectId>) -> Result<Vec<(Decision, bool)>, Error> {
    journal()
        .await?
        .decision_archive(project)
        .await
        .map_err(|_| Error::Storage)
}

pub(crate) async fn details(run: RunId, task: TaskId) -> Result<Details, Error> {
    journal().await?.task_details(run, &task).await
}

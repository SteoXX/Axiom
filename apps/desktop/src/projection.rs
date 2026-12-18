use crate::workspace::journal;
use axiom_engine::{
    clarification::ProjectId, decisions::Decision, history::Error, ids::RunId, planning::TaskId,
};
pub(crate) use axiom_infrastructure::timeline::Details;

pub(crate) async fn archive(
    project: Option<ProjectId>,
) -> Result<Vec<(Decision, axiom_infrastructure::timeline::Disposition)>, Error> {
    journal()
        .await?
        .decision_archive(project)
        .await
        .map_err(|_| Error::Storage)
}

pub(crate) async fn details(run: RunId, task: TaskId) -> Result<Details, Error> {
    journal().await?.task_details(run, &task).await
}

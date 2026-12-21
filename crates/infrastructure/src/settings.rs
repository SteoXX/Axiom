use crate::{
    SqliteJournal,
    history::{decode, encode, storage},
};
use axiom_engine::{
    clarification::ProjectId,
    history::Error,
    ids::RunId,
    settings::{EffectiveSettings, Limit, Overrides, Scope, Settings},
};
use sqlx::SqliteConnection;

fn binding(scope: Scope, project: Option<ProjectId>) -> Option<(&'static str, String)> {
    Some(match scope {
        Scope::User => ("user", String::new()),
        Scope::Ceilings => ("ceilings", String::new()),
        Scope::Project => ("project", project?.to_string()),
        Scope::NextRun => ("next", project?.to_string()),
    })
}

pub(super) async fn read(
    db: &mut SqliteConnection,
    project: Option<ProjectId>,
) -> Result<Settings, Error> {
    let mut settings = Settings {
        revision: sqlx::query_scalar("SELECT coalesce(max(revision),0) FROM preferences")
            .fetch_one(&mut *db)
            .await
            .map_err(storage)?,
        ..Settings::default()
    };
    for scope in [Scope::User, Scope::Ceilings, Scope::Project, Scope::NextRun] {
        let Some((scope_name, owner)) = binding(scope, project) else {
            continue;
        };
        let value: Option<String> = sqlx::query_scalar(
            "SELECT overrides FROM preferences WHERE scope=? AND owner=? ORDER BY revision DESC LIMIT 1"
        ).bind(scope_name).bind(owner).fetch_optional(&mut *db).await.map_err(storage)?;
        if let Some(value) = value {
            settings.replace(scope, decode(&value)?);
        }
    }
    Ok(settings)
}

async fn write(
    db: &mut SqliteConnection,
    project: ProjectId,
    scope: Scope,
    patch: &Overrides,
) -> Result<(), Error> {
    let (scope, owner) = binding(scope, Some(project)).ok_or(Error::Missing)?;
    sqlx::query("INSERT INTO preferences(scope,owner,overrides) VALUES(?,?,?)")
        .bind(scope)
        .bind(owner)
        .bind(encode(patch)?)
        .execute(db)
        .await
        .map_err(storage)?;
    Ok(())
}

async fn read_project(db: &mut SqliteConnection, project: ProjectId) -> Result<Settings, Error> {
    let mut settings = read(db, Some(project)).await?;
    settings.routing_history = crate::routing::history(db, project)
        .await
        .map_err(storage)?;
    settings.routing = Some(Box::new(
        crate::routing::read(db, project).await.map_err(storage)?,
    ));
    settings.profiles = Some(Box::new(
        crate::profiles::read(db, project)
            .await
            .map_err(storage)?
            .pins(),
    ));
    Ok(settings)
}

pub(super) async fn freeze(
    db: &mut SqliteConnection,
    project: Option<ProjectId>,
    pin_profiles: bool,
) -> Result<EffectiveSettings, Error> {
    let settings = if pin_profiles {
        read_project(db, project.ok_or(Error::Missing)?).await?
    } else {
        read(db, project).await?
    };
    let effective = settings.effective().map_err(Error::Invalid)?;
    if let Some(project) = project
        && settings.next_run != Overrides::default()
    {
        write(db, project, Scope::NextRun, &Overrides::default()).await?;
    }
    Ok(effective)
}

impl SqliteJournal {
    pub async fn settings(&self, project: ProjectId) -> Result<Settings, Error> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let settings = read_project(&mut tx, project).await?;
        tx.commit().await.map_err(storage)?;
        Ok(settings)
    }

    pub async fn save_settings(
        &self,
        project: ProjectId,
        expected: i64,
        scope: Scope,
        patch: Overrides,
    ) -> Result<Settings, Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let present: Option<i64> =
            sqlx::query_scalar("SELECT 1 FROM projects WHERE id=? AND archived=0")
                .bind(project.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(storage)?;
        if present.is_none() {
            return Err(Error::Missing);
        }
        let mut settings = read_project(&mut tx, project).await?;
        if settings.revision != expected {
            return Err(Error::Stale);
        }
        let attempts_changed = scope != Scope::NextRun
            && settings.layer(scope).limits.get(&Limit::Attempts)
                != patch.limits.get(&Limit::Attempts);
        let repair_changed = scope != Scope::NextRun
            && (attempts_changed
                || settings.layer(scope).limits.get(&Limit::RepairCycles)
                    != patch.limits.get(&Limit::RepairCycles));
        settings.replace(scope, patch);
        settings.effective().map_err(Error::Invalid)?;
        write(&mut tx, project, scope, settings.layer(scope)).await?;
        if scope != Scope::NextRun {
            crate::automation::expire(&mut tx, (scope == Scope::Project).then_some(project))
                .await
                .map_err(storage)?;
        }
        if attempts_changed {
            let affected = (scope == Scope::Project).then_some(project);
            crate::scheduler::apply_attempt_limits(&mut tx, affected)
                .await
                .map_err(storage)?;
        }
        if repair_changed {
            crate::inspection::tighten(&mut tx, (scope == Scope::Project).then_some(project))
                .await
                .map_err(storage)?;
        }
        settings.revision += 1;
        tx.commit().await.map_err(storage)?;
        Ok(settings)
    }

    /// Missing on pre-policy runs. Never infer historical values from current settings.
    pub async fn run_settings(&self, run: RunId) -> Result<Option<EffectiveSettings>, Error> {
        let saved: Option<String> = sqlx::query_scalar("SELECT settings FROM runs WHERE run_id=?")
            .bind(run.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?
            .ok_or(Error::Missing)?;
        saved.as_deref().map(decode).transpose()
    }
}

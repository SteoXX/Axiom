//! Load original reservations and a wall-clock observation under the caller's lock.
use axiom_engine::{
    analytics::{Budget, Start, UsageAdmission, UsagePolicy},
    history::Error,
    ids::RunId,
};
use sqlx::SqliteConnection;
use std::collections::BTreeMap;

/// A deadline constrains subsequent admissions. The persisted clock origin
/// survives restart. Reading it grants no authority over a turn already sent.
async fn elapsed_seconds(
    db: &mut SqliteConnection,
    key: &str,
    policy: &UsagePolicy,
) -> Result<Option<u64>, Error> {
    if !policy.caps_duration() {
        return Ok(None);
    }
    let seconds: i64 =
        sqlx::query_scalar("SELECT max(0,unixepoch()-unixepoch(created)) FROM runs WHERE run_id=?")
            .bind(key)
            .fetch_one(db)
            .await
            .map_err(|_| Error::Storage)?;
    Ok(Some(seconds.try_into().map_err(|_| Error::Storage)?))
}

pub(super) async fn current(
    db: &mut SqliteConnection,
    run: RunId,
) -> Result<UsageAdmission, Error> {
    let limits = crate::history::run_limits(db, run).await?;
    read(db, run, limits.ai).await
}

pub(super) async fn read(
    db: &mut SqliteConnection,
    run: RunId,
    policy: UsagePolicy,
) -> Result<UsageAdmission, Error> {
    read_key(db, &run.to_string(), policy).await
}

pub(super) async fn read_key(
    db: &mut SqliteConnection,
    key: &str,
    policy: UsagePolicy,
) -> Result<UsageAdmission, Error> {
    let elapsed = elapsed_seconds(db, key, &policy).await?;
    let mut per_role = BTreeMap::new();
    if policy.needs_counts(elapsed) {
        let counts: Vec<(String, i64)> = sqlx::query_as(
            "SELECT json_quote(role),count(*) FROM ai_reservations
             WHERE run_id=? GROUP BY role",
        )
        .bind(key)
        .fetch_all(db)
        .await
        .map_err(|_| Error::Storage)?;
        for (role, n) in counts {
            per_role.insert(
                serde_json::from_str(&role).map_err(|_| Error::Storage)?,
                u64::try_from(n).map_err(|_| Error::Storage)?,
            );
        }
    }
    Ok(UsageAdmission::new(policy, elapsed, per_role))
}

pub(super) async fn budget(
    db: &mut SqliteConnection,
    key: &str,
    policy: UsagePolicy,
    starts: &[Start],
) -> Result<Budget, Error> {
    Ok(policy.budget(elapsed_seconds(db, key, &policy).await?, starts))
}

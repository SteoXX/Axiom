//! SQLite journal for one desktop profile. Each transition is a full snapshot.
mod ai_usage;
mod analytics;
pub mod automation;
mod backup;
pub mod bootstrap;
mod candidate;
pub mod catalog;
pub mod check_profiles;
mod coordination;
pub mod coverage;
mod defects;
mod delivery;
pub mod discovery;
pub use delivery::Github;
mod git;
mod history;
pub mod inspection;
pub mod integration;
pub mod parallel;
mod planning;
mod product;
mod product_build;
mod profiles;
pub mod publication;
mod quality;
mod reader;
pub mod recovery;
mod repair;
mod reported;
mod routing;
mod scheduler;
mod settings;
pub mod timeline;
pub mod verification;
pub mod worker;
pub use git::Git;

use axiom_engine::clarification::{Error, Journal, Run};
use axiom_engine::{feature, scheduler::Provider};
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::path::Path;

// A v1/v2 journal may predate private implementation evidence. Tighten the
// application file without changing the permissions of a caller's directory.
#[cfg(unix)]
async fn private_database(path: &Path) -> Result<(), Error> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use tokio::fs::{OpenOptions, symlink_metadata};
    if symlink_metadata(path).await.is_ok_and(|m| !m.is_file()) {
        return Err(Error::Storage);
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(path)
        .await
        .map_err(|_| Error::Storage)?;
    let meta = file.metadata().await.map_err(|_| Error::Storage)?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(Error::Storage);
    }
    if meta.permissions().mode() & 0o077 != 0 {
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .await
            .map_err(|_| Error::Storage)?;
    }
    Ok(())
}

fn directory_builder(recursive: bool) -> tokio::fs::DirBuilder {
    let mut builder = tokio::fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    builder.mode(0o700);
    builder
}

/// Older profiles may be traversable. Protect both checkouts without
/// changing permissions on any directory supplied by the caller.
pub async fn worktree_root(profile: &Path) -> Result<std::path::PathBuf, feature::Error> {
    let root = profile.join("worktrees");
    if let Err(e) = directory_builder(false).create(&root).await
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(feature::Error::Storage);
    }
    let metadata = tokio::fs::symlink_metadata(&root)
        .await
        .map_err(|_| feature::Error::Storage)?;
    if !metadata.is_dir() {
        return Err(feature::Error::Storage);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(feature::Error::Storage);
        }
    }
    Ok(root)
}

// Only standalone starts need a profile lookup. Scheduled launches supply
// their own current provider to reserve. Never call this hook under SQLite.
type StartProfile = fn() -> std::pin::Pin<Box<dyn Future<Output = Provider> + Send>>;

#[derive(Clone)]
pub struct SqliteJournal {
    instance: axiom_engine::ids::RequestId,
    pool: SqlitePool,
    start_profile: StartProfile,
    automation: Option<std::sync::Arc<automation::Grant>>,
    automation_owners: automation::Owners,
    input: Option<analytics::Receipt>,
}

const SCHEMA_VERSION: i64 = 30;

impl SqliteJournal {
    /// The profile lock holder and all its journal clones share this identity.
    pub fn instance(&self) -> axiom_engine::ids::RequestId {
        self.instance
    }

    /// Read the live worker eligibility and the shared ceiling immediately
    /// before a standalone clarification, implementation or planning intent.
    pub fn with_start_profile(mut self, probe: StartProfile) -> Self {
        self.start_profile = probe;
        self
    }

    async fn starting(&self, starts: bool) -> Option<Provider> {
        if starts {
            Some((self.start_profile)().await)
        } else {
            None
        }
    }

    pub async fn close(self) {
        self.pool.close().await;
    }

    pub async fn open(directory: &Path) -> Result<Self, Error> {
        if !directory.is_absolute() {
            return Err(Error::Storage);
        }
        directory_builder(true)
            .create(directory)
            .await
            .map_err(|_| Error::Storage)?;
        let database = directory.join("clarifications.sqlite3");
        #[cfg(unix)]
        private_database(&database).await?;
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(&database)
                    .create_if_missing(true),
            )
            .await
            .map_err(|_| Error::Storage)?;
        let mut tx = pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| Error::Storage)?;
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| Error::Storage)?;
        if version > SCHEMA_VERSION {
            return Err(Error::NewerSchema);
        }
        // An existing journal must have a known version before migration.
        if version < 0 {
            return Err(Error::Storage);
        }
        if (1..SCHEMA_VERSION).contains(&version) {
            backup::snapshot(directory, &database, version).await?;
        }
        if version == 0 {
            let objects: i64 = sqlx::query_scalar("SELECT count(*) FROM sqlite_schema")
                .fetch_one(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
            if objects != 0 {
                return Err(Error::Storage);
            }
            sqlx::raw_sql(include_str!("../migrations/0001_clarifications.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 2 {
            sqlx::raw_sql(include_str!("../migrations/0002_features.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 4 {
            // Older engines must not drop implementation or delivery intent on their next append.
            sqlx::query("PRAGMA user_version = 4")
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 5 {
            sqlx::raw_sql(include_str!("../migrations/0005_planning.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 6 {
            sqlx::raw_sql(include_str!("../migrations/0006_catalog.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 7 {
            sqlx::raw_sql(include_str!("../migrations/0007_history.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
            history::upgrade(&mut tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 8 {
            // Older clients cannot decode decision states or reconstruct v2 prompts.
            sqlx::query("PRAGMA user_version = 8")
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 9 {
            // Reviewed plans retain their catalog grants, decisions and v3 prompt.
            sqlx::query("PRAGMA user_version = 9")
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 10 {
            sqlx::raw_sql(include_str!("../migrations/0010_scheduler.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 11 {
            sqlx::raw_sql(include_str!("../migrations/0011_turn_observations.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 12 {
            sqlx::raw_sql(include_str!("../migrations/0012_integration.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 13 {
            // Previous clients cannot decode the new planning model variant.
            sqlx::query("PRAGMA user_version = 13")
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 14 {
            sqlx::raw_sql(include_str!("../migrations/0014_quality.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 15 {
            sqlx::raw_sql(include_str!("../migrations/0015_inspection.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 14 {
            // A legacy queue may already exceed the saved limits. Record its
            // stops before the first settings edit can relax those limits.
            scheduler::apply_attempt_limits(&mut tx, None)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 16 {
            sqlx::raw_sql(include_str!("../migrations/0016_publications.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 17 {
            sqlx::raw_sql(include_str!("../migrations/0017_coordination.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 18 {
            sqlx::raw_sql(include_str!("../migrations/0018_recovery.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 19 {
            sqlx::raw_sql(include_str!("../migrations/0019_profiles.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 20 {
            sqlx::raw_sql(include_str!("../migrations/0020_routing.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 21 {
            sqlx::raw_sql(include_str!("../migrations/0021_active_time.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 22 {
            sqlx::raw_sql(include_str!("../migrations/0022_defects.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 23 {
            sqlx::raw_sql(include_str!("../migrations/0023_products.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 24 {
            // Product snapshots can now record a definite pre-launch size
            // rejection. Older engines cannot decode that fault.
            sqlx::query("PRAGMA user_version = 24")
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 25 {
            sqlx::raw_sql(include_str!("../migrations/0025_automation.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 26 {
            sqlx::raw_sql(include_str!("../migrations/0026_interactions.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 27 {
            // The second internal v26 build already recorded explicit retries.
            let recorded: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('run_inputs') WHERE name='review_retry')",
            )
            .fetch_one(&mut *tx).await.map_err(|_| Error::Storage)?;
            if !recorded {
                sqlx::raw_sql(include_str!("../migrations/0027_review_retries.sql"))
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| Error::Storage)?;
            }
            sqlx::query("PRAGMA user_version = 27")
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 28 {
            sqlx::raw_sql(include_str!("../migrations/0028_verification.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 29 {
            // Older readers would drop profile constraints from the catalog JSON.
            sqlx::query("PRAGMA user_version=29")
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 30 {
            sqlx::raw_sql(include_str!("../migrations/0030_ai_reservations.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        tx.commit().await.map_err(|_| Error::Storage)?;
        Ok(Self {
            automation: None,
            input: None,
            automation_owners: Default::default(),
            instance: axiom_engine::ids::RequestId::new(),
            pool,
            start_profile: || {
                Box::pin(async {
                    Provider {
                        capacity: u16::MAX,
                        ..Provider::default()
                    }
                })
            },
        })
    }
}

impl Journal for SqliteJournal {
    async fn record_inspection(&self, run: &Run, confirmed: bool) -> Result<(), Error> {
        crate::history::inspection(
            &self.pool,
            axiom_engine::history::Workflow::Clarification,
            run.id.try_into().map_err(|_| Error::Storage)?,
            run.revision,
            confirmed,
        )
        .await
        .map_err(|_| Error::Storage)
    }

    async fn current(&self) -> Result<Option<Run>, Error> {
        let row: Option<(i64, String)> = sqlx::query_as(
            "SELECT revision, state FROM clarifications ORDER BY revision DESC LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| Error::Storage)?;
        row.map(|(revision, state)| {
            let run: Run = serde_json::from_str(&state).map_err(|_| Error::Storage)?;
            if run.revision != revision {
                return Err(Error::Storage);
            }
            Ok(run)
        })
        .transpose()
    }

    async fn append(&self, next: &Run) -> Result<(), Error> {
        use axiom_engine::clarification::Phase;
        let profile = self
            .starting(matches!(next.phase, Phase::Launching | Phase::Sending))
            .await;
        let event =
            axiom_engine::history::Event::clarification(next).map_err(|_| Error::Storage)?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| Error::Storage)?;
        let result = sqlx::query(
            "INSERT INTO clarifications (revision, state)
            SELECT ?1, ?2 WHERE ?1 = 1 + (SELECT coalesce(max(revision), 0) FROM clarifications)",
        )
        .bind(next.revision)
        .bind(serde_json::to_string(next).map_err(|_| Error::Storage)?)
        .execute(&mut *tx)
        .await
        .map_err(|_| Error::Storage)?;
        if result.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        let run = event.run;
        let key = history::record(&mut tx, event, None)
            .await
            .map_err(|_| Error::Storage)?;
        let preparation = match next.phase {
            Phase::Launching => Some(next.first_measurement),
            Phase::Sending => Some(next.second_measurement),
            _ => None,
        };
        if let Some(measurement) = preparation {
            let limits = history::run_limits_for_key(&mut tx, &key)
                .await
                .map_err(|_| Error::Storage)?;
            let admission = ai_usage::read_key(&mut tx, &key, limits.ai)
                .await
                .map_err(|_| Error::Storage)?;
            if !admission.allows(axiom_engine::analytics::Role::Clarification, 0)
                || !admission.allows_prompt(measurement.and_then(|m| m.prompt_bytes))
            {
                return Err(Error::Limit);
            }
        }
        if let Some(profile) = profile
            && !history::within_capacity(&mut tx, run, &profile)
                .await
                .map_err(|_| Error::Storage)?
        {
            return Err(Error::Limit);
        }
        tx.commit().await.map_err(|_| Error::Storage)
    }
}

impl feature::Journal for SqliteJournal {
    async fn record_inspection(
        &self,
        run: &feature::Run,
        confirmed: bool,
    ) -> Result<(), feature::Error> {
        crate::history::inspection(
            &self.pool,
            axiom_engine::history::Workflow::Implementation,
            run.id.try_into().map_err(|_| feature::Error::Storage)?,
            run.revision,
            confirmed,
        )
        .await
        .map_err(|_| feature::Error::Storage)
    }

    async fn current(&self) -> Result<Option<feature::Run>, feature::Error> {
        let row: Option<(i64, String)> =
            sqlx::query_as("SELECT revision, state FROM features ORDER BY revision DESC LIMIT 1")
                .fetch_optional(&self.pool)
                .await
                .map_err(|_| feature::Error::Storage)?;
        tokio::task::spawn_blocking(move || {
            row.map(|(revision, state)| {
                let run: feature::Run =
                    serde_json::from_str(&state).map_err(|_| feature::Error::Storage)?;
                if run.revision != revision {
                    return Err(feature::Error::Storage);
                }
                Ok(run)
            })
            .transpose()
        })
        .await
        .map_err(|_| feature::Error::Storage)?
    }

    async fn append(&self, next: &feature::Run) -> Result<(), feature::Error> {
        let starts = matches!(
            next.phase,
            feature::Phase::Preparing | feature::Phase::Launching
        );
        if starts && next.cancelled {
            // Cancellation leaves the unresolved phase intact. Only the exact
            // cancellation of the prior intent may bypass admission. The
            // conditional append below fences any intervening revision.
            let mut prior = feature::Journal::current(self)
                .await?
                .ok_or(feature::Error::Stale)?;
            if prior.cancelled || prior.revision.checked_add(1) != Some(next.revision) {
                return Err(feature::Error::Stale);
            }
            prior.cancelled = true;
            prior.revision = next.revision;
            if prior != *next {
                return Err(feature::Error::Stale);
            }
        }
        let profile = self.starting(starts && !next.cancelled).await;
        let event =
            axiom_engine::history::Event::feature(next).map_err(|_| feature::Error::Storage)?;
        let snapshot = next.clone();
        let data = tokio::task::spawn_blocking(move || serde_json::to_string(&snapshot))
            .await
            .map_err(|_| feature::Error::Storage)?
            .map_err(|_| feature::Error::Storage)?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| feature::Error::Storage)?;
        let result = sqlx::query(
            "INSERT INTO features (revision, state)
            SELECT ?1, ?2 WHERE ?1 = 1 + (SELECT coalesce(max(revision), 0) FROM features)",
        )
        .bind(next.revision)
        .bind(data)
        .execute(&mut *tx)
        .await
        .map_err(|_| feature::Error::Storage)?;
        if result.rows_affected() != 1 {
            return Err(feature::Error::Stale);
        }
        let run = event.run;
        history::record(&mut tx, event, None)
            .await
            .map_err(|_| feature::Error::Storage)?;
        if starts && !next.cancelled {
            let preparing = next.phase == feature::Phase::Preparing;
            let a = ai_usage::current(&mut tx, run)
                .await
                .map_err(|_| feature::Error::Storage)?;
            if !a.allows(axiom_engine::analytics::Role::Worker, u64::from(preparing))
                || ((!preparing || next.prompt_bytes.is_some())
                    && !a.allows_prompt(next.prompt_bytes))
            {
                return Err(feature::Error::Provider(Error::Limit));
            }
        }
        if let Some(profile) = profile
            && !history::within_capacity(&mut tx, run, &profile)
                .await
                .map_err(|_| feature::Error::Storage)?
        {
            return Err(feature::Error::Provider(Error::Limit));
        }
        tx.commit().await.map_err(|_| feature::Error::Storage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn upgrade_preserves_clarifications_and_creates_empty_feature_journal() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        sqlx::raw_sql(include_str!("../tests/fixtures/before_v7.sql"))
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::raw_sql(
            "DROP TABLE features; DROP TABLE catalog; DROP TABLE planning; PRAGMA user_version = 1;
             INSERT INTO clarifications (revision, state) VALUES (1, 'fixture')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        db.close().await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let state: String = sqlx::query_scalar("SELECT state FROM clarifications")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(state, "fixture");
        assert!(feature::Journal::current(&db).await.unwrap().is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn new_and_reopened_journals_are_private() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("profile");
        let file = profile.join("clarifications.sqlite3");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        SqliteJournal::open(&profile).await.unwrap().close().await;
        assert_eq!(mode(&profile), 0o700);
        assert_eq!(mode(&file), 0o600);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        SqliteJournal::open(&profile).await.unwrap().close().await;
        assert_eq!(mode(&file), 0o600);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn older_profile_protects_checkout_contents_without_changing_parent() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let profile = tempfile::tempdir().unwrap();
        let dir = profile.path();
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
        let root = worktree_root(dir).await.unwrap();
        assert_eq!(
            fs::metadata(dir).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(
            fs::metadata(&root).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(worktree_root(dir).await.unwrap(), root);
        fs::set_permissions(root, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(worktree_root(dir).await, Err(feature::Error::Storage));
    }

    #[tokio::test]
    async fn version_two_feature_without_a_brief_remains_readable() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        sqlx::raw_sql(include_str!("../tests/fixtures/before_v7.sql"))
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::raw_sql(r#"DROP TABLE catalog; DROP TABLE planning; PRAGMA user_version = 2;
            INSERT INTO features (revision, state) VALUES (1,
              '{"id":"e286e9b4-9a65-448c-ad64-49564c133c76","profile":"local/t3@0.1.16/codex/gpt-6.2-sol/medium",
                "revision":1,"repository":"source","base":"abc","branch":"fixture","path":"checkout",
                "phase":"Preparing","cancelled":false,"project":null,"binding":null}')"#)
            .execute(&db.pool).await.unwrap();
        db.close().await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let run = feature::Journal::current(&db).await.unwrap().unwrap();
        assert_eq!(run.phase, feature::Phase::Preparing);
        assert!(run.implementation.is_none());
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
    }

    #[tokio::test]
    async fn upgrade_preserves_pre_delivery_request_without_authorization() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        sqlx::raw_sql(include_str!("../tests/fixtures/before_v7.sql"))
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::raw_sql(r#"DROP TABLE catalog; DROP TABLE planning; PRAGMA user_version = 3;
            INSERT INTO features (revision, state) VALUES (1,
              '{"id":"e286e9b4-9a65-448c-ad64-49564c133c76","profile":"local/t3@0.1.16/codex/gpt-6.2-sol/medium",
                "revision":1,"repository":"source","base":"abc","branch":"fixture","path":"checkout",
                "phase":"Preparing","cancelled":false,"project":null,"binding":null,
                "implementation":{"request":{"brief":"add reports","criteria":"keep order","command":"test"},
                "stage":"Worker","candidate":null,"evidence":null}}')"#)
            .execute(&db.pool).await.unwrap();
        db.close().await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let run = feature::Journal::current(&db).await.unwrap().unwrap();
        assert_eq!(run.implementation.unwrap().request.brief, "add reports");
        assert!(run.delivery.is_none());
    }

    #[tokio::test]
    async fn future_schema_is_rejected_without_downgrade() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        sqlx::query("PRAGMA user_version = 2147483647")
            .execute(&db.pool)
            .await
            .unwrap();
        assert!(matches!(
            SqliteJournal::open(dir.path()).await,
            Err(Error::NewerSchema)
        ));
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(version, i64::from(i32::MAX));
    }
}

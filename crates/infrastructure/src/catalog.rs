//! One append per catalog change. Local Git inspections run outside SQLite.
use crate::{SqliteJournal, git};
use axiom_engine::{
    catalog::{Active, Catalog, Change, Error, Target, Work},
    clarification, feature,
    ids::RepositoryId,
};
use std::path::{Path, PathBuf};

struct Snapshot {
    catalog: Catalog,
    revisions: WorkRevisions,
}

struct WorkRevisions {
    product: Option<(clarification::ProjectId, i64)>,
    clarification: i64,
    feature: i64,
    planning: i64,
    scheduling: i64,
    reviews: i64,
    checks: i64,
}

fn same(a: &Path, b: &Path) -> bool {
    a == b || same_file::is_same_file(a, b).unwrap_or(false)
}

impl SqliteJournal {
    async fn snapshot(&self) -> Result<Snapshot, Error> {
        let row: Option<(i64, String)> =
            sqlx::query_as("SELECT revision, state FROM catalog ORDER BY revision DESC LIMIT 1")
                .fetch_optional(&self.pool)
                .await
                .map_err(|_| Error::Storage)?;
        let clarification = clarification::Journal::current(self)
            .await
            .map_err(|_| Error::Storage)?;
        let feature = feature::Journal::current(self)
            .await
            .map_err(|_| Error::Storage)?;
        // Planning sequences are per run. Capture the append-only table's
        // global high-water mark before reading any project-specific rows.
        let planning: i64 = sqlx::query_scalar("SELECT coalesce(max(rowid), 0) FROM planning")
            .fetch_one(&self.pool)
            .await
            .map_err(|_| Error::Storage)?;
        let scheduling: i64 = sqlx::query_scalar("SELECT coalesce(max(id), 0) FROM schedules")
            .fetch_one(&self.pool)
            .await
            .map_err(|_| Error::Storage)?;
        let reviews: i64 = sqlx::query_scalar("SELECT coalesce(max(id),0)+(SELECT coalesce(max(id),0) FROM publication_events) FROM review_events")
            .fetch_one(&self.pool)
            .await
            .map_err(|_| Error::Storage)?;
        // The check log is append-only. A new intent after this point must
        // invalidate the append, even if the outstanding set was empty.
        let checks: i64 =
            sqlx::query_scalar("SELECT coalesce(max(rowid),0) FROM functional_checks")
                .fetch_one(&self.pool)
                .await
                .map_err(|_| Error::Storage)?;
        let mut snapshot = tokio::task::spawn_blocking(move || {
            let mut catalog = if let Some((revision, state)) = row {
                let catalog: Catalog = serde_json::from_str(&state).map_err(|_| Error::Storage)?;
                if catalog.revision != revision {
                    return Err(Error::Storage);
                }
                catalog
            } else {
                Catalog::default()
            };
            for project in &catalog.projects {
                if let Some(run) = clarification
                    .as_ref()
                    .filter(|r| !r.phase.terminal() && project.local_t3 == Some(r.project))
                {
                    catalog.active.push(Active {
                        project: project.id,
                        run: run.id.try_into().map_err(|_| Error::Storage)?,
                        work: Work::Clarification,
                    });
                }
                if let Some(run) = feature.as_ref().filter(|r| !r.permits_replacement()) {
                    for repo in &project.repositories {
                        if let Target::Local(root) = &repo.registration.target
                            && (same(root, &run.repository)
                                || same(root, &run.path)
                                || same(root, &run.check_path()))
                        {
                            catalog.active.push(Active {
                                project: project.id,
                                run: run.id.try_into().map_err(|_| Error::Storage)?,
                                work: Work::Implementation(repo.id),
                            });
                        }
                    }
                }
            }
            Ok::<_, Error>(Snapshot {
                catalog,
                revisions: WorkRevisions {
                    product: None,
                    scheduling,
                    reviews,
                    checks,
                    planning,
                    clarification: clarification.map_or(0, |r| r.revision),
                    feature: feature.map_or(0, |r| r.revision),
                },
            })
        })
        .await
        .map_err(|_| Error::Storage)??;
        if checks > 0 {
            let pending: Vec<(String, String)> = sqlx::query_as(
                "SELECT DISTINCT p.project_id,p.repository_id
                 FROM functional_checks c JOIN functional_probes p USING(operation)
                 WHERE c.receipt IS NULL AND c.closed=0",
            )
            .fetch_all(&self.pool)
            .await
            .map_err(|_| Error::Storage)?;
            for (project, repository) in pending {
                snapshot.catalog.pending_checks.push((
                    clarification::ProjectId::parse(&project).map_err(|_| Error::Storage)?,
                    RepositoryId::parse(&repository).map_err(|_| Error::Storage)?,
                ));
            }
        }
        if planning > 0 {
            for generation in self
                .latest_generations(None)
                .await
                .map_err(|_| Error::Storage)?
            {
                if generation.state.pending() || generation.state.waiting_for_answer() {
                    let active = Active {
                        project: generation.input.project,
                        run: generation.input.run,
                        work: Work::Planning,
                    };
                    if snapshot.catalog.project(active.project).is_some() {
                        snapshot.catalog.active.push(active);
                    } else {
                        snapshot.catalog.unassigned.push(active);
                    }
                }
            }
        }
        if scheduling > 0 {
            for launch in self.active().await.map_err(|_| Error::Storage)? {
                for repository in launch.reserved_repositories() {
                    snapshot.catalog.active.push(Active {
                        project: launch.generation.input.project,
                        run: launch.generation.input.run,
                        work: Work::Implementation(repository),
                    });
                }
            }
        }
        let pending: Vec<(String, String)> =
            sqlx::query_as("SELECT project_id,run_id FROM active_reviews UNION SELECT project_id,run_id FROM active_publications")
                .fetch_all(&self.pool)
                .await
                .map_err(|_| Error::Storage)?;
        for (project, run) in pending {
            snapshot.catalog.active.push(Active {
                project: clarification::ProjectId::parse(&project).map_err(|_| Error::Storage)?,
                run: axiom_engine::ids::RunId::parse(&run).map_err(|_| Error::Storage)?,
                work: Work::Planning,
            });
        }
        Ok(snapshot)
    }

    pub async fn catalog(&self) -> Result<Catalog, Error> {
        Ok(self.snapshot().await?.catalog)
    }

    pub async fn change_catalog(&self, expected: i64, change: Change) -> Result<Catalog, Error> {
        self.change_catalog_at(expected, change, None).await
    }

    pub async fn register_product(
        &self,
        expected: i64,
        change: Change,
        product: &axiom_engine::product::Product,
    ) -> Result<Catalog, Error> {
        if !matches!(&change, Change::Attach(id,_) | Change::Update(id,_,_) if *id==product.project)
        {
            return Err(Error::Reference);
        }
        self.change_catalog_at(expected, change, Some((product.project, product.sequence)))
            .await
    }

    async fn change_catalog_at(
        &self,
        expected: i64,
        mut change: Change,
        product: Option<(clarification::ProjectId, i64)>,
    ) -> Result<Catalog, Error> {
        let mut snapshot = self.snapshot().await?;
        snapshot.revisions.product = product;
        if expected != snapshot.catalog.revision {
            return Err(Error::Stale);
        }
        let editing = match change {
            Change::Update(project, id, ref registration) => {
                let previous = snapshot
                    .catalog
                    .project(project)
                    .and_then(|p| p.repositories.iter().find(|r| r.id == id))
                    .ok_or(Error::Stale)?;
                if std::mem::discriminant(&previous.registration.target)
                    != std::mem::discriminant(&registration.target)
                {
                    return Err(Error::Reference);
                }
                if snapshot.catalog.busy(project) {
                    return Err(Error::Busy);
                }
                Some(id)
            }
            _ => None,
        };
        if let Change::Attach(_, registration) | Change::Update(_, _, registration) = &mut change {
            registration.validate()?;
            if let Target::Local(root) = &mut registration.target {
                *root = resolve(root).await?;
            }
        }
        let state = tokio::task::spawn_blocking(move || {
            check_aliases(&snapshot.catalog, &change, editing)?;
            if let Change::Attach(_, r) | Change::Update(_, _, r) = &mut change
                && let (Target::Local(root), Some(profile)) = (&r.target, &mut r.profile)
            {
                crate::check_profiles::approve(
                    root,
                    profile,
                    expected.checked_add(1).ok_or(Error::Storage)?,
                )
                .map_err(|_| Error::Stale)?;
            }
            let catalog = snapshot.catalog.apply(change)?;
            serde_json::to_string(&catalog).map_err(|_| Error::Storage)
        })
        .await
        .map_err(|_| Error::Storage)??;
        self.append_catalog(expected, snapshot.revisions, &state)
            .await?;
        // An attachment or a new T3 binding can reveal pre-existing work.
        self.catalog().await.map_err(|_| Error::SavedNeedsRefresh)
    }

    async fn append_catalog(
        &self,
        expected: i64,
        revisions: WorkRevisions,
        state: &str,
    ) -> Result<(), Error> {
        let result = sqlx::query(
            "INSERT INTO catalog(revision, state)
             SELECT ?1 + 1, ?2 WHERE ?1 = (SELECT coalesce(max(revision), 0) FROM catalog)
             AND ?3 = (SELECT coalesce(max(revision), 0) FROM clarifications)
             AND ?4 = (SELECT coalesce(max(revision), 0) FROM features)
             AND ?5 = (SELECT coalesce(max(rowid), 0) FROM planning)
             AND ?6 = (SELECT coalesce(max(id), 0) FROM schedules)
             AND ?7 = (SELECT coalesce(max(id),0)+(SELECT coalesce(max(id),0) FROM publication_events) FROM review_events)
             AND ?8 = (SELECT coalesce(max(rowid),0) FROM functional_checks)
             AND (?9 IS NULL OR ?10 = (SELECT max(sequence) FROM products WHERE project_id=?9))",
        )
        .bind(expected)
        .bind(state)
        .bind(revisions.clarification)
        .bind(revisions.feature)
        .bind(revisions.planning)
        .bind(revisions.scheduling)
        .bind(revisions.reviews)
        .bind(revisions.checks)
        .bind(revisions.product.map(|(id,_)|id.to_string()))
        .bind(revisions.product.map(|(_,sequence)|sequence))
        .execute(&self.pool)
        .await
        .map_err(|_| Error::Storage)?;
        if result.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        Ok(())
    }
}

fn check_aliases(
    catalog: &Catalog,
    change: &Change,
    editing: Option<RepositoryId>,
) -> Result<(), Error> {
    if let Change::Attach(_, registration) | Change::Update(_, _, registration) = change
        && let Target::Local(root) = &registration.target
    {
        for repo in catalog.projects.iter().flat_map(|p| &p.repositories) {
            if Some(repo.id) != editing
                && let Target::Local(existing) = &repo.registration.target
                && same(root, existing)
            {
                return Err(Error::Duplicate);
            }
        }
    }
    Ok(())
}

async fn resolve(path: &Path) -> Result<PathBuf, Error> {
    let path = git::canonical(path).await.map_err(|_| Error::Checkout)?;
    let top = git::line(&path, &["rev-parse", "--show-toplevel"])
        .await
        .map_err(|_| Error::Checkout)?;
    git::canonical(Path::new(&top))
        .await
        .map_err(|_| Error::Checkout)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Checkout {
    pub branch: Option<String>,
    pub dirty: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckoutIssue {
    Missing,
    Permission,
    Unavailable,
}

fn access_issue(error: std::io::Error) -> CheckoutIssue {
    match error.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => CheckoutIssue::Missing,
        std::io::ErrorKind::PermissionDenied => CheckoutIssue::Permission,
        _ => CheckoutIssue::Unavailable,
    }
}

// A linked worktree stores a single "gitdir: <path>" line instead of a
// directory. Its relative paths are based at the marker's parent.
async fn git_directory(root: &Path) -> Result<PathBuf, CheckoutIssue> {
    use tokio::io::AsyncReadExt;

    let marker = root.join(".git");
    let metadata = tokio::fs::symlink_metadata(&marker)
        .await
        .map_err(access_issue)?;
    if metadata.is_dir() {
        return Ok(marker);
    }
    const LIMIT: u64 = 128 * 1024;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err(CheckoutIssue::Unavailable);
    }
    let mut line = String::new();
    tokio::fs::File::open(&marker)
        .await
        .map_err(access_issue)?
        .take(LIMIT + 1)
        .read_to_string(&mut line)
        .await
        .map_err(access_issue)?;
    if line.len() as u64 > LIMIT {
        return Err(CheckoutIssue::Unavailable);
    }
    let path = line
        .strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .unwrap_or(&line);
    let path = path
        .strip_prefix("gitdir: ")
        .filter(|s| !s.is_empty() && !s.contains(['\0', '\n', '\r']))
        .ok_or(CheckoutIssue::Unavailable)?;
    Ok(root.join(path))
}

/// Keep missing registrations and denied access distinct from Git failures.
pub async fn checkout_status(target: &Target) -> Result<Checkout, CheckoutIssue> {
    let Target::Local(root) = target else {
        return Err(CheckoutIssue::Unavailable);
    };
    let _ = tokio::fs::read_dir(root).await.map_err(access_issue)?;
    let directory = git_directory(root).await?;
    let _ = tokio::fs::read_dir(&directory)
        .await
        .map_err(access_issue)?;
    // Stat succeeds on unreadable files. Check the actual open, but avoid
    // opening special files such as named pipes in place of HEAD.
    let head = directory.join("HEAD");
    if !tokio::fs::symlink_metadata(&head)
        .await
        .map_err(access_issue)?
        .is_file()
    {
        return Err(CheckoutIssue::Unavailable);
    }
    tokio::fs::File::open(&head).await.map_err(access_issue)?;
    inspect_checkout(target)
        .await
        .map_err(|_| CheckoutIssue::Unavailable)
}

/// Inspect only an explicitly selected local checkout. Never reinterpret a
/// missing registration as the enclosing repository after a folder is moved.
pub async fn inspect_checkout(target: &Target) -> Result<Checkout, Error> {
    let Target::Local(path) = target else {
        return Err(Error::Reference);
    };
    git::checkout(path).await.map_err(|_| Error::Checkout)?;
    let bytes = git::git(
        path,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--ignore-submodules=none",
            "--untracked-files=normal",
        ],
    )
    .await
    .map_err(|_| Error::Checkout)?;
    let mut branch = None;
    let mut dirty = false;
    for entry in bytes.split(|&byte| byte == 0) {
        if let Some(value) = entry.strip_prefix(b"# branch.head ") {
            if value != b"(detached)" {
                branch = Some(String::from_utf8_lossy(value).into_owned());
            }
        } else if !entry.is_empty() && !entry.starts_with(b"# ") {
            dirty = true;
        }
    }
    Ok(Checkout { branch, dirty })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn failed_refresh_distinguishes_a_committed_change_from_a_failed_save() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        // Force a projection read error only after the insert has succeeded.
        sqlx::raw_sql(
            "CREATE TRIGGER break_refresh AFTER INSERT ON catalog BEGIN
               INSERT INTO features(revision,state) VALUES(1,'unreadable');
             END;",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        assert_eq!(
            db.change_catalog(0, Change::Create("Editor".into(), None))
                .await,
            Err(Error::SavedNeedsRefresh)
        );
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM catalog")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn stale_folders_are_distinct_from_opaque_t3_references() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("moved");
        assert_eq!(
            checkout_status(&Target::Local(missing.clone())).await,
            Err(CheckoutIssue::Missing)
        );
        assert_eq!(
            checkout_status(&Target::T3(missing.display().to_string())).await,
            Err(CheckoutIssue::Unavailable)
        );
    }

    #[test]
    fn permission_errors_do_not_report_missing_checkout() {
        assert_eq!(
            access_issue(std::io::ErrorKind::PermissionDenied.into()),
            CheckoutIssue::Permission
        );
        assert_eq!(
            access_issue(std::io::ErrorKind::NotFound.into()),
            CheckoutIssue::Missing
        );
    }

    #[tokio::test]
    async fn a_check_start_after_the_snapshot_blocks_the_catalog_append() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let snapshot = db.snapshot().await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO functional_probes(operation,project_id,repository_id,base,probe)
                        VALUES ('o','p','r','sha','intent');
                       INSERT INTO functional_checks(operation,attempt) VALUES('o',1);",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        assert_eq!(
            db.append_catalog(0, snapshot.revisions, "stale").await,
            Err(Error::Stale)
        );
    }

    #[tokio::test]
    async fn racing_work_intent_invalidates_catalog_append() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        for (intent, clarification, feature) in [
            (
                "INSERT INTO clarifications(revision,state) VALUES(1,'intent')",
                0,
                0,
            ),
            (
                "INSERT INTO features(revision,state) VALUES(1,'intent')",
                1,
                0,
            ),
            (
                "INSERT INTO planning(project_id,run_id,sequence,plan_id,state) VALUES('p','r',1,'x','intent')",
                1,
                1,
            ),
        ] {
            sqlx::query(intent).execute(&db.pool).await.unwrap();
            assert_eq!(
                db.append_catalog(
                    0,
                    WorkRevisions {
                        product: None,
                        clarification,
                        feature,
                        planning: 0,
                        reviews: 0,
                        checks: 0,
                        scheduling: 0
                    },
                    "stale"
                )
                .await,
                Err(Error::Stale)
            );
        }
    }
}

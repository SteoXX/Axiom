//! One immutable snapshot per product decision, including pending turns.
use crate::SqliteJournal;
use axiom_engine::{
    clarification::ProjectId,
    product::{Error, Product},
};
use sqlx::SqliteConnection;

async fn decode(project: ProjectId, (sequence, json): (i64, String)) -> Result<Product, Error> {
    let product: Product = tokio::task::spawn_blocking(move || serde_json::from_str(&json))
        .await
        .map_err(|_| Error::Storage)?
        .map_err(|_| Error::Storage)?;
    if product.project != project || product.sequence != sequence {
        return Err(Error::Storage);
    }
    Ok(product)
}

pub(crate) async fn append(db: &mut SqliteConnection, next: &Product) -> Result<(), Error> {
    // Check the previous snapshot and current registration in the same write.
    let saved = sqlx::query(
        "INSERT INTO products(project_id, sequence, state)
        SELECT ?1,?2,?3 WHERE EXISTS(SELECT 1 FROM projects WHERE id=?1 AND archived=0)
        AND ?2=1+(SELECT coalesce(max(sequence),0) FROM products WHERE project_id=?1)",
    )
    .bind(next.project.to_string())
    .bind(next.sequence)
    .bind(serde_json::to_string(next).map_err(|_| Error::Storage)?)
    .execute(db)
    .await
    .map_err(|_| Error::Storage)?;
    if saved.rows_affected() != 1 {
        return Err(Error::Stale);
    }
    Ok(())
}

impl SqliteJournal {
    pub async fn product(&self, project: ProjectId) -> Result<Product, Error> {
        let row = sqlx::query_as("SELECT sequence, state FROM products WHERE project_id=? ORDER BY sequence DESC LIMIT 1")
            .bind(project.to_string()).fetch_optional(&self.pool).await.map_err(|_| Error::Storage)?;
        match row {
            Some(row) => decode(project, row).await,
            None => Ok(Product::new(project)),
        }
    }

    pub async fn product_sequences(&self, project: ProjectId) -> Result<Vec<i64>, Error> {
        sqlx::query_scalar("SELECT sequence FROM products WHERE project_id=? ORDER BY sequence")
            .bind(project.to_string())
            .fetch_all(&self.pool)
            .await
            .map_err(|_| Error::Storage)
    }

    pub async fn product_at(&self, project: ProjectId, sequence: i64) -> Result<Product, Error> {
        let row = sqlx::query_as(
            "SELECT sequence, state FROM products WHERE project_id=? AND sequence=?",
        )
        .bind(project.to_string())
        .bind(sequence)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| Error::Storage)?
        .ok_or(Error::Stale)?;
        decode(project, row).await
    }

    pub async fn save_product(&self, next: &Product) -> Result<(), Error> {
        use axiom_engine::product::build::Phase;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| Error::Storage)?;
        let reservation = next.planning.is_some()
            || next.build.as_deref().is_some_and(|b| {
                b.fault.is_none() && matches!(b.phase, Phase::Initializing | Phase::Packaging)
            });
        if reservation
            && crate::coordination::paused(&mut tx)
                .await
                .map_err(|_| Error::Storage)?
        {
            return Err(Error::Denied);
        }
        append(&mut tx, next).await?;
        tx.commit().await.map_err(|_| Error::Storage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::{
        catalog::Change,
        ids::RunId,
        product::{Action, Brief, Field},
    };

    #[tokio::test]
    async fn product_migrates_v22_and_reopens_a_single_intent_without_a_repository() {
        let profile = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(profile.path()).await.unwrap();
        let project = db
            .change_catalog(0, Change::Create("Città α".into(), None))
            .await
            .unwrap()
            .projects[0]
            .id;
        sqlx::raw_sql("DROP TABLE products; PRAGMA user_version=22;")
            .execute(&db.pool)
            .await
            .unwrap();
        db.close().await;

        let db = SqliteJournal::open(profile.path()).await.unwrap();
        let other = SqliteJournal::open(profile.path()).await.unwrap();
        let initial = db.product(project).await.unwrap();
        let saved = initial
            .apply(Action::Save(Brief {
                fields: [(Field::Idea, "Find a market".to_owned())].into(),
                visual: false,
            }))
            .unwrap();
        let pending = saved.begin(RunId::new()).unwrap();
        assert_eq!(db.save_product(&pending).await, Err(Error::Stale));
        let pair = tokio::join!(db.save_product(&saved), other.save_product(&saved));
        assert!(matches!(
            pair,
            (Ok(()), Err(Error::Stale)) | (Err(Error::Stale), Ok(()))
        ));
        db.save_product(&pending).await.unwrap();
        db.close().await;
        other.close().await;

        let db = SqliteJournal::open(profile.path()).await.unwrap();
        assert_eq!(db.product(project).await.unwrap(), pending);
        assert_eq!(db.product_sequences(project).await.unwrap(), vec![1, 2]);
        assert_eq!(db.product_at(project, 1).await.unwrap(), saved);
        assert_eq!(db.product_at(project, 2).await.unwrap(), pending);
        assert_eq!(db.product_at(project, 3).await, Err(Error::Stale));
        let failed = pending.finish(pending.planning.unwrap(), None).unwrap();
        db.save_product(&failed).await.unwrap();
        // Discovery may complete after a pause. A new registration needs
        // this intent to commit before the launcher can see a directory.
        let (revision, _) = db.engine_control().await.unwrap();
        db.pause_engine(revision, true).await.unwrap();
        assert_eq!(
            db.save_product(&failed.begin(RunId::new()).unwrap()).await,
            Err(Error::Denied)
        );
        assert_eq!(db.product(project).await.unwrap(), failed);
        assert!(
            db.catalog()
                .await
                .unwrap()
                .project(project)
                .unwrap()
                .local_t3
                .is_none()
        );
        let (revision, _) = db.engine_control().await.unwrap();
        db.pause_engine(revision, false).await.unwrap();
        db.change_catalog(1, Change::Archive(project))
            .await
            .unwrap();
        assert_eq!(
            db.save_product(&failed.begin(RunId::new()).unwrap()).await,
            Err(Error::Stale)
        );
    }
}

use super::*;
use crate::{
    inspection::{self, Review, Stage},
    settings,
};
use axiom_engine::{
    decisions::Autonomy,
    delivery::publication::Evidence,
    planning::review::Workspace,
    settings::{EffectiveSettings, Flag},
};
use sqlx::SqliteConnection;

pub(super) struct Policy {
    workspace: Box<Workspace>,
    live: EffectiveSettings,
    project_opt_in: bool,
    review: Option<Review>,
}

pub(super) async fn load(db: &mut SqliteConnection, c: &Candidate) -> Result<Policy, Error> {
    let generation = inspection::journal::guard(db, c).await?;
    let workspace = generation.workspace.ok_or(Error::Stale)?;
    let mut settings = settings::read(db, Some(c.input.project))
        .await
        .map_err(storage)?;
    settings.next_run = Default::default();
    let live = settings.effective().map_err(storage)?;
    let project_opt_in = settings.project.flags.get(&Flag::AutomaticMerge) == Some(&true);
    let review = inspection::journal::latest(db, c.run).await?;
    Ok(Policy {
        workspace,
        live,
        project_opt_in,
        review,
    })
}

impl Policy {
    pub(super) fn evidence<'a>(
        &'a self,
        candidate: &'a Candidate,
        authorized: bool,
    ) -> Evidence<'a> {
        let r = self.review.as_ref();
        Evidence {
            candidate,
            frozen: &self.workspace.settings,
            current: &self.live,
            project_opt_in: self.project_opt_in,
            reviewed: r.filter(|r| r.report.is_some()).map(Review::candidate),
            clear: r.is_none_or(Review::clear),
            unresolved: r.is_some_and(|r| {
                !matches!(r.stage, Stage::Reviewed | Stage::Exhausted) || r.report.is_none()
            }),
            authorized,
        }
    }

    pub(super) fn release(
        &self,
        c: &Candidate,
        repository: RepositoryId,
    ) -> Result<Release, Error> {
        let evidence = self.evidence(c, true);
        let policies = [evidence.frozen, evidence.current];
        let review_required = policies.iter().any(|s| {
            s.flags
                .get(&Flag::IndependentReview)
                .is_none_or(|v| v.value)
        });
        let auto_merge = self.project_opt_in
            && policies.iter().all(|s| {
                s.autonomy.value == Autonomy::FullAutonomous
                    && s.flags.get(&Flag::AutomaticMerge).is_some_and(|v| v.value)
            });
        let block = if evidence.unresolved {
            Some(Block::Unknown)
        } else if evidence.reviewed.is_some_and(|r| r != c) {
            Some(Block::Stale)
        } else if review_required && evidence.reviewed.is_none() {
            Some(Block::Review)
        } else if !evidence.clear {
            Some(Block::Findings)
        } else if c.validate().is_err() {
            Some(Block::Checks)
        } else {
            None
        };
        let base_branch = self
            .workspace
            .registrations
            .iter()
            .find(|r| r.id == repository)
            .ok_or(Error::Stale)?
            .registration
            .base
            .clone();
        Ok(Release {
            run: c.run,
            repository,
            sequence: c.sequence,
            base: c.changes.get(&repository).ok_or(Error::Stale)?.base.clone(),
            head: c.vector.get(&repository).ok_or(Error::Stale)?.clone(),
            base_branch,
            review_required,
            auto_merge,
            block,
        })
    }
}

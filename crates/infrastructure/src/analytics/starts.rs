//! Attribute a reservation only to a validated local subscription route.
//! Historical journals without routing retain their original model evidence.
use super::{Error, ProjectId, Provider, Usage, storage};
use axiom_engine::{
    linked::Target,
    planning::Model,
    profiles::{Billing, Slot},
    routing::{Adapter, Point},
};
use sqlx::SqliteConnection;

fn attribute(model: &str, point: Option<&str>, decision: Option<&str>) -> Option<Model> {
    let observed: Option<Model> = serde_json::from_str(model).ok()?;
    let Some(point) = point else {
        return observed;
    };
    let saved = crate::routing::decode(point, decision?).ok()?;
    let d = saved.decision;
    let (slot, repair) = match saved.point {
        Point::Planning(_) => (Slot::Planner, false),
        Point::Worker { fix, .. } => (Slot::Worker, fix),
        Point::Review(_) => (Slot::Reviewer, false),
    };
    let chosen = d.chosen?;
    let candidate = d.alternatives.iter().find(|a| a.model == chosen)?.candidate;
    if d.slot != slot
        || d.request.repair != repair
        || d.request.target != Target::Local
        || d.request.billing != Billing::Subscription
        || candidate.adapter != Adapter::T3
        || observed.is_some_and(|m| m != chosen)
    {
        return None;
    }
    Some(chosen)
}

pub(super) async fn read(
    db: &mut SqliteConnection,
    project: ProjectId,
) -> Result<Vec<(String, Usage)>, Error> {
    type Row = (String, String, i64, i64, Option<String>, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(include_str!("starts.sql"))
        .bind(project.to_string())
        .fetch_all(db)
        .await
        .map_err(storage)?;
    rows.into_iter()
        .map(|(id, model, reservations, turns, point, decision)| {
            let model = attribute(&model, point.as_deref(), decision.as_deref());
            Ok((
                id,
                Usage {
                    provider: if model.is_some() {
                        Provider::T3Codex
                    } else {
                        Provider::Unknown
                    },
                    model,
                    reservations: reservations.try_into().map_err(storage)?,
                    confirmed_turns: turns.try_into().map_err(storage)?,
                    // A replayed rank cannot corroborate a price. Local subscription
                    // T3 has no charge, estimate or token-count receipt.
                    tokens: None,
                    charged_micros: None,
                    estimated_micros: None,
                },
            ))
        })
        .collect()
}

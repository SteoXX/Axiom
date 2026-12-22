//! Attribute a reservation only to a validated local subscription route.
//! Historical journals without routing retain their original model evidence.
use super::{Error, ProjectId, Provider, Usage, storage};
use axiom_engine::{
    analytics::{Measurement, Role, Start, TurnBinding},
    clarification::{ThreadId, TurnId},
    ids::OperationId,
    settings::EffectiveSettings,
};
use axiom_engine::{
    linked::Target,
    planning::{Generation, Model},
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

#[derive(serde::Deserialize)]
struct Binding {
    thread: ThreadId,
    turn: TurnId,
    measurement: Option<Measurement>,
}

pub(super) async fn read(
    db: &mut SqliteConnection,
    project: ProjectId,
) -> Result<Vec<(String, Usage, Start)>, Error> {
    type Row = (
        String,
        String,
        Option<String>,
        Option<String>,
        Option<i64>,
        String,
        Option<String>,
        bool,
        Option<bool>,
        bool,
        String,
        Option<i64>,
        Option<String>,
        Option<String>,
        Option<i64>,
        i64,
    );
    let rows: Vec<Row> = sqlx::query_as(include_str!("starts.sql"))
        .bind(project.to_string())
        .fetch_all(&mut *db)
        .await
        .map_err(storage)?;
    let mut starts = Vec::with_capacity(rows.len());
    for (
        id,
        role,
        task,
        operation,
        plan_revision,
        model,
        binding,
        reserved,
        retry,
        continuation,
        observed_route,
        elapsed_secs,
        point,
        decision,
        prepared_bytes,
        ordinal,
    ) in rows
    {
        let role = serde_json::from_str::<Role>(&role).map_err(storage)?;
        let model = attribute(&model, point.as_deref(), decision.as_deref());
        let binding: Option<Binding> = binding
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(storage)?;
        let mut measurement = binding.as_ref().and_then(|b| b.measurement);
        let observed: Option<Model> = serde_json::from_str(&observed_route).map_err(storage)?;
        if let Some(observed) = observed
            && binding.is_some()
        {
            measurement
                .get_or_insert_with(Default::default)
                .observed
                .get_or_insert(observed);
        }
        let mut prepared_prompt_bytes: Option<u64> = prepared_bytes
            .map(TryInto::try_into)
            .transpose()
            .map_err(storage)?;
        if prepared_prompt_bytes.is_none() && binding.is_none() && role == Role::Planning {
            // This is the original Launching row, never the latest amended plan.
            let state: String =
                sqlx::query_scalar("SELECT state FROM planning WHERE run_id=? AND sequence=?")
                    .bind(&id)
                    .bind(ordinal)
                    .fetch_one(&mut *db)
                    .await
                    .map_err(storage)?;
            let original: Generation = serde_json::from_str(&state).map_err(storage)?;
            prepared_prompt_bytes = original.prompt().ok().map(|text| text.len() as u64);
        }
        let start = Start {
            role,
            task: task.map(TryInto::try_into).transpose().map_err(storage)?,
            operation: operation
                .as_deref()
                .map(OperationId::parse)
                .transpose()
                .map_err(storage)?,
            plan_revision: plan_revision
                .map(|r| serde_json::from_str(&r.to_string()))
                .transpose()
                .map_err(storage)?,
            agent: None,
            agent_id: None,
            agent_revision: None,
            requested: model,
            binding: binding.map(|b| TurnBinding {
                thread: b.thread,
                turn: b.turn,
            }),
            measurement,
            elapsed_secs: elapsed_secs
                .map(TryInto::try_into)
                .transpose()
                .map_err(storage)?,
            prepared_prompt_bytes,
            retry,
            continuation,
            reserved,
        };
        let usage = Usage {
            provider: if measurement.is_some_and(|m| m.simulated) {
                Provider::Simulation
            } else if model.is_some() {
                Provider::T3Codex
            } else {
                Provider::Unknown
            },
            model,
            reservations: u64::from(reserved),
            confirmed_turns: u64::from(start.binding.is_some()),
            tokens: measurement
                .filter(|m| !m.simulated)
                .and_then(Measurement::tokens),
            charged_micros: None,
            estimated_micros: None,
        };
        starts.push((id, usage, start));
    }
    Ok(starts)
}

pub(super) fn agent(start: &mut Start, settings: &EffectiveSettings) {
    let slot = match start.role {
        Role::Planning => Slot::Planner,
        Role::Worker | Role::Repair => Slot::Worker,
        Role::Review => Slot::Reviewer,
        Role::Clarification => return,
    };
    if let Some(pin) = settings
        .profiles
        .as_ref()
        .and_then(|pins| pins.agents.get(&slot))
    {
        start.agent = Some(pin.profile.definition.name.clone());
        start.agent_id = Some(pin.profile.id);
        start.agent_revision = Some(pin.profile.revision);
    }
}

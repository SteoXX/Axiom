use axiom_engine::{
    linked::{EnvironmentId, Target},
    planning::Model::{self, *},
    profiles::{Billing, Catalog, Slot},
    routing::{Adapter, Candidate, Decision, Error, Measurement, Mode, Policy, Reason, Source},
};

fn preview(slot: Slot) -> Decision {
    Policy::default().preview(slot, &Catalog::default().pins().agents[&slot], None)
}

fn measured(value: u64) -> Option<Measurement> {
    Some(Measurement {
        value,
        source: Source::Provider,
        age_secs: Some(42),
    })
}

fn candidate(decision: &Decision, model: Model) -> Candidate {
    decision
        .alternatives
        .iter()
        .find(|a| a.model == model)
        .unwrap()
        .candidate
}

#[test]
fn all_modes_rank_comparable_evidence_and_replay_independent_of_discovery_order() {
    let d = preview(Slot::Planner);
    let mut choices: Vec<_> = d.alternatives.iter().map(|a| a.candidate).collect();
    // In the permanent tie-break order. Sol Medium is fastest, Terra is
    // cheapest, Sol High wins the balanced comparison and Astra succeeds most.
    for (c, (cost, time, quality)) in
        choices
            .iter_mut()
            .zip([(4, 1, 700), (1, 4, 600), (2, 2, 900), (3, 3, 1000)])
    {
        c.cost_micros = measured(cost);
        c.latency_ms = measured(time);
        c.success_per_mille = measured(quality);
    }
    for (mode, expected) in Mode::ALL
        .into_iter()
        .zip([SolHigh, TerraHigh, SolHigh, SolMedium, AstraHigh, TerraHigh])
    {
        let p = Policy {
            mode,
            order: vec![TerraHigh, SolHigh],
            ..Policy::default()
        };
        let result = p.select(d.slot, d.request, choices.clone());
        assert_eq!(result.chosen, Some(expected), "{mode:?}");
        assert_eq!(result.reason, Reason::Ranked);
        assert_eq!(result.recheck(choices.iter().rev().copied()), result);
        let reopened: Decision =
            serde_json::from_slice(&serde_json::to_vec(&result).unwrap()).unwrap();
        assert_eq!(reopened.replay(), result);
        assert_eq!(
            reopened
                .alternatives
                .iter()
                .filter(|a| a.reason == Reason::Ranked)
                .count(),
            1
        );
    }
}

#[test]
fn linked_identity_and_billing_cannot_be_changed_by_a_model_or_fallback() {
    let mut d = preview(Slot::Worker);
    let linked = |n: u128| {
        Target::Linked(Some(
            EnvironmentId::try_from(uuid::Uuid::from_u128(n).to_string()).unwrap(),
        ))
    };
    let mut c = candidate(&d, SolMedium);
    c.available = Some(true);
    c.access = Some(true);
    d.request.target = linked(1);
    for target in [Target::Local, linked(2), Target::Linked(None)] {
        c.target = target;
        assert_eq!(d.recheck([c]).alternatives[0].reason, Reason::Target);
    }
    c.target = linked(1);
    c.adapter = Adapter::Direct;
    assert_eq!(d.recheck([c]).alternatives[0].reason, Reason::Adapter);
    c.adapter = Adapter::T3;
    let valid = d.recheck([c]);
    assert_eq!(valid.chosen, Some(SolMedium));
    assert!(valid.profile().is_err());
    c.billing = Billing::Paid;
    d.request.paid_consent = true;
    assert_eq!(d.recheck([c]).alternatives[0].reason, Reason::Billing);
    d.request.billing = Billing::Paid;
    d.request.paid_consent = false;
    assert_eq!(d.recheck([c]).alternatives[0].reason, Reason::Consent);
    d.request.paid_consent = true;
    assert_eq!(d.recheck([c]).chosen, Some(SolMedium));
    assert!(d.recheck([c]).profile().is_err());
    c.access = None;
    assert_eq!(d.recheck([c]).alternatives[0].reason, Reason::Access);
}

#[test]
fn every_fallback_rechecks_access_tools_context_capacity_and_quota() {
    let mut d = preview(Slot::Worker);
    d.request.preferred = Some(SolMedium);
    d.request.fallback = Some(TerraHigh);
    let mut preferred = candidate(&d, SolMedium);
    let mut backup = candidate(&d, TerraHigh);
    preferred.available = Some(false);
    assert_eq!(d.recheck([preferred, backup]).chosen, None);
    d.policy.allow_fallback = true;
    d.request.context_tokens = Some(20);
    backup.context_tokens = Some(20);
    let valid = d.recheck([preferred, backup]);
    assert_eq!(valid.chosen, Some(TerraHigh));
    assert_eq!(valid.reason, Reason::Fallback);
    for (rejected, reason) in [
        (
            Candidate {
                access: Some(false),
                ..backup
            },
            Reason::Access,
        ),
        (
            Candidate {
                tools: false,
                ..backup
            },
            Reason::Tools,
        ),
        (
            Candidate {
                context_tokens: Some(19),
                ..backup
            },
            Reason::Context,
        ),
        (
            Candidate {
                context_tokens: None,
                ..backup
            },
            Reason::Context,
        ),
        (
            Candidate {
                capacity: Some(0),
                ..backup
            },
            Reason::Capacity,
        ),
        (
            Candidate {
                quota_remaining: measured(0),
                ..backup
            },
            Reason::Quota,
        ),
        (
            Candidate {
                available: Some(false),
                ..backup
            },
            Reason::Adapter,
        ),
        (
            Candidate {
                billing: Billing::Paid,
                ..backup
            },
            Reason::Billing,
        ),
        (
            Candidate {
                target: Target::Linked(None),
                ..backup
            },
            Reason::Target,
        ),
    ] {
        let result = valid.recheck([rejected, preferred]);
        assert_eq!(result.chosen, None);
        assert_eq!(result.alternatives[1].reason, reason);
    }
    d.request.explicit = Some(SolMedium);
    assert_eq!(d.recheck([preferred, backup]).chosen, None);
}

#[test]
fn invalid_policy_and_missing_measurements_are_not_invented_evidence() {
    let mut d = preview(Slot::Worker);
    assert_eq!(d.chosen, Some(SolMedium));
    for a in &d.alternatives {
        assert_eq!(a.candidate.access, None);
        assert_eq!(a.candidate.available, None);
        assert_eq!(a.candidate.cost_micros, None);
        assert_eq!(a.candidate.quota_remaining, None);
    }
    let mut terra = candidate(&d, TerraHigh);
    terra.cost_micros = measured(0);
    d.policy.mode = Mode::Economy;
    let result = d.recheck([terra, candidate(&d, SolMedium)]);
    assert_eq!(result.alternatives[0].candidate.cost_micros, None);
    assert_eq!(result.alternatives[1].candidate.cost_micros, measured(0));
    assert_eq!(result.alternatives[0].score, result.alternatives[1].score);
    d.policy.mode = Mode::Custom;
    for order in [vec![], vec![SolMedium, SolMedium]] {
        d.policy.order = order;
        assert_eq!(d.policy.validate(), Err(Error::Invalid));
        assert_eq!(d.replay().chosen, None);
    }
    d.policy.order = vec![SolHigh, AstraHigh];
    assert_eq!(d.replay().chosen, None);
}

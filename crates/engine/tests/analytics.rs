use axiom_engine::{
    analytics::{ActiveTime, Method, Provider, Report, Run, Usage, Work},
    history::{Status, Workflow},
    ids::RunId,
    planning::Model,
};

fn row(active: Option<ActiveTime>, usage: Usage) -> Run {
    Run {
        run: RunId::new(),
        request: None,
        request_alias: false,
        workflow: Workflow::Planning,
        status: Status::Finished,
        elapsed_secs: Some(3600),
        work: Work {
            revision: 1,
            active,
        },
        inputs: None,
        interventions: 1,
        approvals: 2,
        retries: 1,
        fixes: 0,
        checks_passed: 1,
        checks_failed: 0,
        accepted: None,
        providers: vec![usage],
        starts: Vec::new(),
        budget: Default::default(),
    }
}

#[test]
fn incomplete_provider_totals_stay_unknown_and_time_reports_have_separate_units() {
    // Synthetic receipts exercise aggregation only. The T3 adapter has no
    // cost or token receipt and cannot populate these fields today.
    let known = Usage {
        provider: Provider::T3Codex,
        model: Some(Model::SolMedium),
        reservations: 1,
        confirmed_turns: 1,
        tokens: Some(10),
        charged_micros: Some(0),
        estimated_micros: Some(95),
    };
    let unknown = Usage {
        tokens: None,
        charged_micros: None,
        estimated_micros: None,
        ..known
    };
    let mut report = Report {
        runs: vec![
            row(
                Some(ActiveTime {
                    seconds: 0,
                    method: Method::Measured,
                }),
                known,
            ),
            row(
                Some(ActiveTime {
                    seconds: 42,
                    method: Method::Estimated,
                }),
                known,
            ),
        ],
    };
    let all = report.totals();
    assert_eq!(all.providers[0].tokens, Some(20));
    assert_eq!(all.providers[0].charged_micros, Some(0));
    assert_eq!(all.providers[0].estimated_micros, Some(190));
    report.runs.push(row(None, unknown));
    for _ in 0..2 {
        let totals = report.totals();
        assert_eq!(totals.measured_secs, Some(0));
        assert_eq!(totals.estimated_secs, Some(42));
        assert_eq!(totals.active_missing, 1);
        assert_eq!(totals.providers[0].tokens, None);
        assert_eq!(totals.providers[0].charged_micros, None);
        assert_eq!(totals.providers[0].estimated_micros, None);
        assert_eq!(totals.providers[0].confirmed_turns, 3);
        assert_eq!((totals.checks_passed, totals.checks_failed), (3, 0));
        report.runs.reverse();
    }
    let export = report.export_json().unwrap();
    let value: serde_json::Value = serde_json::from_str(&export).unwrap();
    assert_eq!(value["schema_version"], 3);
    assert!(value["runs"][0]["inputs"].is_null());
    assert_eq!(value["runs"][0]["active"]["method"], "Measured");
    assert_eq!(value["runs"][1]["active"]["method"], "Estimated");
    assert!(value["runs"][2]["active"].is_null());
    let provider = &value["runs"][0]["providers"][0];
    assert_eq!(provider["charged_micros"], 0);
    assert_eq!(provider["model"], "gpt-6.2-sol");
    assert_eq!(provider["reasoning_effort"], "medium");
    assert_eq!(provider.as_object().unwrap().len(), 8);
    assert!(!export.contains('/'));
    assert!(!export.contains('\\'));
    assert!(value["runs"][2]["providers"][0]["charged_micros"].is_null());
    assert!(value["runs"][0]["independent_acceptance"].is_null());
    for r in report.runs {
        assert!(!export.contains(&r.run.to_string()));
    }
}

#[test]
fn providers_models_and_zeroes_do_not_merge_with_unattributed_usage() {
    let mut groups = Vec::new();
    let unknown = Usage {
        provider: Provider::Unknown,
        model: None,
        reservations: 1,
        confirmed_turns: 0,
        tokens: None,
        charged_micros: None,
        estimated_micros: None,
    };
    unknown.include(&mut groups);
    for model in [Model::SolMedium, Model::TerraHigh] {
        Usage {
            provider: Provider::T3Codex,
            model: Some(model),
            ..unknown
        }
        .include(&mut groups);
    }
    assert_eq!(groups.len(), 3);
    assert_eq!(groups[0], unknown);
}

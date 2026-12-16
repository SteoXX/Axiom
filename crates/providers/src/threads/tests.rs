use super::*;
use axiom_engine::clarification::{Phase, Profile};
use serde_json::{Value, json};

fn fixture() -> (Run, Value) {
    let report: Value = decode(include_str!(
        "../../tests/fixtures/clarification-0.1.16.json"
    ))
    .unwrap();
    let run = Run {
        profile: Profile::LocalCodex,
        revision: 2,
        id: "e286e9b4-9a65-448c-ad64-49564c133c76".parse().unwrap(),
        project: ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap(),
        thread: Some(ThreadId(
            "82f3adb5-10a2-4aa3-88dc-cfe364151c28".parse().unwrap(),
        )),
        first: Some(TurnId("turn-1".into())),
        answer_key: None,
        second: None,
        phase: Phase::Asking,
    };
    (run, report)
}

fn observe(run: &Run, value: &Value) -> Result<Status, Error> {
    let report: Report = decode(&value.to_string())?;
    report
        .observe(run, run.thread.unwrap())
        .map(|observed| observed.status)
}

#[test]
fn only_an_idle_matching_thread_can_prompt_for_an_answer() {
    let (run, report) = fixture();
    assert!(matches!(observe(&run,&report),Ok(Status::Reply(text)) if text=="Fixture?"));
    for (field, invalid) in [
        ("threadId", json!("82f3adb5-10a2-4aa3-88dc-cfe364151c29")),
        ("projectId", json!("01111111-2222-4333-a444-555555555556")),
        ("title", json!("renamed")),
        ("model", json!("other")),
        ("providerInstanceId", json!("another")),
        ("latestRunId", json!("another")),
        ("runCount", json!(2)),
        ("activeRunId", json!("new")),
        ("pendingRequestCount", json!(1)),
        ("pendingQuestionRequestIds", json!(["pending"])),
        ("pendingBackgroundTasks", json!([{}])),
        ("archived", json!(true)),
        ("readOnly", json!(true)),
        ("status", json!("unknown")),
    ] {
        let mut changed = report.clone();
        changed["thread"][field] = invalid;
        assert!(observe(&run, &changed).is_err(), "{field}");
    }
    for text in [
        "",
        "{}",
        "{\"question\":\"  \"}",
        "{\"result\":\"early\"}",
        "not JSON",
    ] {
        let mut changed = report.clone();
        changed["messages"][1]["text"] = json!(text);
        assert!(matches!(observe(&run, &changed), Err(Error::Unexpected)));
    }
}

#[test]
fn pending_interrupted_and_failed_runs_are_not_questions() {
    let (run, mut report) = fixture();
    report["thread"]["status"] = json!("preparing");
    assert!(matches!(observe(&run, &report), Ok(Status::Running)));
    report["thread"]["status"] = json!("waiting");
    assert!(matches!(observe(&run, &report), Err(Error::NativeRequest)));
    report["thread"]["status"] = json!("interrupted");
    assert!(matches!(observe(&run, &report), Ok(Status::Interrupted)));
    report["thread"]["status"] = json!("failed");
    assert!(matches!(observe(&run, &report), Ok(Status::Failed)));
}

#[test]
fn lost_send_ack_requires_the_unique_marker_and_result_on_the_same_turn() {
    let (mut run, mut report) = fixture();
    run.answer_key = Some("33555555-4444-4333-a111-555555555555".parse().unwrap());
    run.phase = Phase::Sending;
    assert!(matches!(observe(&run, &report), Err(Error::Uncertain)));
    report["thread"]["runCount"] = json!(2);
    report["thread"]["latestRunId"] = json!("turn-2");
    let messages = report["messages"].as_array_mut().unwrap();
    messages.push(json!({"role":"user","runId":"turn-2","text":"other client"}));
    messages.push(json!({"role":"assistant","runId":"turn-2","text":"{\"result\":\"ok\"}"}));
    assert!(matches!(observe(&run, &report), Err(Error::Uncertain)));
    report["messages"][2]["text"] = json!(format!("{}fixture", marker(&run)));
    assert!(matches!(observe(&run,&report),Ok(Status::Reply(text)) if text=="ok"));
    run.second = Some(TurnId("unrelated".into()));
    assert!(matches!(observe(&run, &report), Err(Error::Uncertain)));
    run.second = Some(TurnId("turn-2".into()));
    report["messages"][3]["runId"] = json!("other");
    assert!(observe(&run, &report).is_err());
}

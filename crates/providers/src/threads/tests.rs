use super::*;
use axiom_engine::clarification::Phase;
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
        thread: Some(
            ThreadId::try_from("mcp:82f3adb5-10a2-4aa3-88dc-cfe364151c28".to_owned()).unwrap(),
        ),
        first: Some(TurnId(
            "run:thread:mcp%3A82f3adb5-10a2-4aa3-88dc-cfe364151c28:ordinal:1".into(),
        )),
        first_measurement: None,
        second_measurement: None,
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
        r#"["not an object"]"#,
    ] {
        let mut changed = report.clone();
        changed["messages"][1]["text"] = json!(text);
        assert!(matches!(observe(&run, &changed), Ok(Status::InvalidReply)));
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
    report["messages"][2]["text"] = json!(format!("{}fixture", run.marker()));
    assert!(matches!(observe(&run,&report),Ok(Status::Reply(text)) if text=="ok"));
    run.second = Some(TurnId("unrelated".into()));
    assert!(matches!(observe(&run, &report), Err(Error::Uncertain)));
    run.second = Some(TurnId("turn-2".into()));
    report["messages"][3]["runId"] = json!("other");
    assert!(observe(&run, &report).is_err());
}

#[test]
fn validate_thread_ids_before_they_become_cli_arguments() {
    for id in [
        "--help",
        "mcp:--help",
        "mcp:abc",
        "mcp:82f3adb5-10a2-4aa3-88dc-cfe364151c28&echo",
        "00000000-0000-0000-0000-000000000000",
    ] {
        assert!(ThreadId::try_from(id.to_owned()).is_err());
    }
    let id = fixture().0.thread.unwrap();
    assert_eq!(id.to_string(), "mcp:82f3adb5-10a2-4aa3-88dc-cfe364151c28");
}

#[tokio::test]
async fn reject_a_uuid_resolving_to_an_empty_registered_directory() {
    struct PathProbe {
        nested: bool,
    }
    impl crate::Probe for PathProbe {
        async fn run(&self, args: &[&str]) -> Result<Reply, DiscoveryError> {
            let relative = format!("./{}", fixture().0.project);
            assert_eq!(args, ["thread", "list", "--project", &relative, "--json"]);
            if self.nested {
                return Ok(Reply::Success("[]".to_owned()));
            }
            Ok(Reply::Failure(format!(
                "No T3 Code project matches '{relative}'. Pass a project id or a path inside a project."
            )))
        }
    }
    let project = fixture().0.project;
    assert_eq!(
        exclude_path(&PathProbe { nested: true }, project).await,
        Err(Error::ProjectAmbiguous)
    );
    assert_eq!(
        exclude_path(&PathProbe { nested: false }, project).await,
        Ok(())
    );
}

#[test]
fn unavailable_model_has_a_specific_redacted_error() {
    let args = ["thread", "start"];
    let rejected = "Model gpt-6.2-sol is not advertised by provider codex. Advertised models: private; orchestrator_capabilities with search finds them.";
    assert_eq!(diagnostic(&args, rejected), Error::ModelUnavailable);
    assert_eq!(
        diagnostic(
            &args,
            "Model gpt-6.2-sol is not advertised by provider codex."
        ),
        Error::Unavailable
    );
    assert_eq!(
        diagnostic(&["thread", "send"], rejected),
        Error::Unavailable
    );
    assert_eq!(diagnostic(&args, "private"), Error::Unavailable);
}

#[test]
fn missing_thread_diagnostic_must_match_the_requested_id() {
    let (run, report) = fixture();
    let thread = run.thread.unwrap().to_string();
    let message = report["missingThreadDiagnostic"].as_str().unwrap();
    assert_eq!(
        diagnostic(&["thread", "show", &thread, "--json"], message),
        Error::Missing
    );
    assert_eq!(
        diagnostic(&["thread", "show", "other", "--json"], message),
        Error::Unavailable
    );
}

#[test]
fn terminal_status_with_an_active_run_is_unresolved() {
    let (run, mut report) = fixture();
    report["thread"]["activeRunId"] = report["thread"]["latestRunId"].clone();
    for status in [
        "completed",
        "failed",
        "interrupted",
        "cancelled",
        "rolled_back",
    ] {
        report["thread"]["status"] = json!(status);
        assert!(
            matches!(observe(&run, &report), Err(Error::Uncertain)),
            "{status}"
        );
    }
}

#[test]
fn duplicate_or_unknown_fields_are_rejected_in_both_protocol_messages() {
    for data in [
        r#"{"question":"one","question":"two"}"#,
        r#"{"question":"one","unexpected":"two"}"#,
    ] {
        assert!(decode::<Question>(data).is_err());
    }
    for data in [
        r#"{"result":"one","result":"two"}"#,
        r#"{"result":"one","unexpected":"two"}"#,
    ] {
        assert!(decode::<ResultMessage>(data).is_err());
    }
}

#[tokio::test]
async fn one_turn_preflight_requires_all_launch_and_observation_flags() {
    struct Help(&'static str);
    impl crate::Probe for Help {
        async fn run(&self, args: &[&str]) -> Result<Reply, DiscoveryError> {
            let flags = match args {
                ["thread", "show", "--help"] => &["--messages", "--json"][..],
                ["thread", "start", "--help"] => {
                    &["--json", "--title", "--option", "--provider", "--model"][..]
                }
                _ => panic!("preflight must only read help"),
            };
            let mut help = format!("t3 thread {} [flags]\nFLAGS\n", args[1]);
            for flag in flags.iter().filter(|&&flag| flag != self.0) {
                help.push_str(&format!("  {flag}\n"));
            }
            Ok(Reply::Success(help))
        }
    }
    require_thread_flags(&Help("")).await.unwrap();
    for missing in [
        "--messages",
        "--json",
        "--title",
        "--option",
        "--provider",
        "--model",
    ] {
        assert_eq!(
            require_thread_flags(&Help(missing)).await,
            Err(Error::Unavailable)
        );
    }
}

#[test]
fn usage_only_counts_this_turn_and_does_not_trust_unknown_fields() {
    let (mut run, mut body) = fixture();
    body["thread"]["status"] = json!("running");
    let legacy: Report = serde_json::from_value(body.clone()).unwrap();
    assert!(
        legacy
            .observe(&run, run.thread.unwrap())
            .unwrap()
            .measurement
            .is_none()
    );
    run.first_measurement = Some(super::prepared(
        body["messages"][0]["text"].as_str().unwrap(),
    ));
    body["usage"] = json!({"inputTokens": 999});
    body["messages"][1]["text"] = json!("{\"question\":\"Città?\"}");
    body["messages"].as_array_mut().unwrap().push(json!({
        "role":"assistant", "runId":"different", "text":"unrelated"
    }));
    for (status, response) in [("running", None), ("completed", Some(22))] {
        body["thread"]["status"] = json!(status);
        let report: Report = serde_json::from_value(body.clone()).unwrap();
        let m = report
            .observe(&run, run.thread.unwrap())
            .unwrap()
            .measurement
            .unwrap();
        assert_eq!(m.response_bytes, response);
        assert_eq!((m.input, m.tool_calls, m.observed), (None, None, None));
    }
}

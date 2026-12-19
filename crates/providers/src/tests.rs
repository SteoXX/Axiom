use super::*;
use Operation::*;
use Support::*;
use serde_json::json;

const CHECK: &str = "thread list --project 00000000-0000-0000-0000-000000000000 --json";

struct Transcript(Value);

impl Transcript {
    fn current() -> Self {
        Self(serde_json::from_str(include_str!("../tests/fixtures/t3-0.1.16.json")).unwrap())
    }
}

impl Probe for Transcript {
    async fn run(&self, args: &[&str]) -> Result<Reply, DiscoveryError> {
        let key = args.join(" ");
        match self
            .0
            .get(&key)
            .unwrap_or_else(|| panic!("unexpected dispatch: {key}"))
        {
            Value::Null => Err(DiscoveryError::Timeout),
            Value::String(text) => Ok(Reply::Success(text.clone())),
            entry if entry["stderr"].is_string() => {
                Ok(Reply::Failure(entry["stderr"].as_str().unwrap().to_owned()))
            }
            event => Ok(Reply::Success(event.to_string())),
        }
    }
}

#[tokio::test]
async fn structured_commands_and_unknown_event_fields_do_not_imply_provider_readiness() {
    let report = discover(&Transcript::current()).await.unwrap();
    assert_eq!(report.version, "0.1.16");
    assert_eq!(report.server, Readiness::Ready);
    assert_eq!(report.provider, Readiness::Unverified);
    for command in [
        Status,
        Start,
        StartAndWait,
        Send,
        SendAndWait,
        Show,
        List,
        Configure,
    ] {
        assert_eq!(report.require(command), Ok(()));
    }
    for command in [Stop, Resume, Usage, LinkedTarget] {
        assert_eq!(report.require(command).unwrap_err().support, Unsupported);
    }
    assert!(!format!("{report:?}").contains("private-marker"));
}

#[tokio::test]
async fn unsupported_and_unverified_controls_cannot_dispatch() {
    let mut cli = Transcript::current();
    cli.0["thread --help"] = json!("SUBCOMMANDS\n  send   Send\n  list   List\n  show   Show");
    cli.0["thread send --help"] =
        json!("USAGE\n  t3 thread send [flags]\nFLAGS\n  --json   Use with --wait");
    cli.0["thread list --help"] = json!(
        "USAGE\n  t3 thread list [flags]\nFLAGS\n  --project   Mentions --json\n  --json-extra"
    );
    cli.0["thread show --help"] = Value::Null;
    cli.0["status --help"] = json!("USAGE\n  t3 status [flags]\nFLAGS\n  --text   No --json");
    // Any dispatch of these operations would fail the test.
    cli.0.as_object_mut().unwrap().remove(CHECK);
    cli.0.as_object_mut().unwrap().remove("status --json");

    let report = discover(&cli).await.unwrap();
    assert_eq!(report.server, Readiness::Unverified);
    assert_eq!(report.require(Send), Ok(()));
    for operation in [Start, StartAndWait, SendAndWait, List, Status, Configure] {
        assert_eq!(report.require(operation).unwrap_err().support, Unsupported);
    }
    assert_eq!(report.require(Show).unwrap_err().support, Unverified);
}

#[tokio::test]
async fn missing_or_broken_replies_never_claim_success() {
    let mut cli = Transcript::current();
    for output in [
        json!("not json"),
        Value::Null,
        json!({"wrong":true}),
        json!([{"error":"offline"}]),
    ] {
        cli.0["status --json"] = output.clone();
        cli.0[CHECK] = output;
        let result = discover(&cli).await.unwrap();
        assert_eq!(result.support(Status), Unverified);
        assert_eq!(result.server, Readiness::Unverified);
    }
    cli.0["--version"] = json!("bad version");
    assert_eq!(discover(&cli).await, Err(DiscoveryError::InvalidOutput));
    cli.0["--version"] = Value::Null;
    assert_eq!(discover(&cli).await, Err(DiscoveryError::Timeout));
}

#[tokio::test]
async fn reachability_diagnostics_are_specific_to_the_observed_version() {
    let mut cli = Transcript::current();
    for (diagnostic, expected) in [
        (
            "No T3 Code project matches '00000000-0000-0000-0000-000000000000'. Pass a project id or a path inside a project.",
            Readiness::Ready,
        ),
        (
            "No running T3 Code server uses test-profile. Start T3 Code, then retry.",
            Readiness::NotReady,
        ),
        ("Permission denied", Readiness::Unverified),
    ] {
        cli.0[CHECK] = json!({"stderr":diagnostic});
        assert_eq!(discover(&cli).await.unwrap().server, expected);
    }
    cli.0["--version"] = json!("t3 v0.2.0");
    cli.0.as_object_mut().unwrap().remove(CHECK);
    assert_eq!(discover(&cli).await.unwrap().server, Readiness::Unverified);
}

#[tokio::test]
async fn wrap_lines_cannot_advertise_json_wait_or_project_scope() {
    let mut cli = Transcript::current();
    cli.0["status --help"] =
        json!("USAGE\n  t3 status [flags]\nFLAGS\n  --text   Incompatible with\n           --json");
    cli.0["thread start --help"] = json!(
        "USAGE\n  t3 thread start [flags]\nFLAGS\n  --json   Does not support\n           --wait"
    );
    cli.0["thread list --help"] = json!(
        "USAGE\n  t3 thread list [flags]\nFLAGS\n  --json   Does not support\n           --project"
    );
    cli.0.as_object_mut().unwrap().remove("status --json");
    cli.0.as_object_mut().unwrap().remove(CHECK);
    let result = discover(&cli).await.unwrap();
    assert_eq!(result.support(Status), Unsupported);
    assert_eq!(result.support(StartAndWait), Unsupported);
    assert_eq!(result.support(List), Supported);
    assert_eq!(result.server, Readiness::Unverified);
}

mod linked {
    use super::*;
    use crate::linked::inventory;
    use axiom_engine::linked::{Access, EnvironmentId, LinkError, Status, Target};

    const LIST: &str = "environment list --json";

    // Strict allowlist. Any launch, send, project inspection or other
    // unexpected command panics in Transcript::run.
    fn fixture() -> Transcript {
        Transcript(
            serde_json::from_str(include_str!("../tests/fixtures/links-0.1.16.json")).unwrap(),
        )
    }

    #[tokio::test]
    async fn linked_selection_never_acquires_local_adapters_even_after_reconnect() {
        let mut cli = fixture();
        let initial = inventory(&cli).await.unwrap();
        let id =
            EnvironmentId::try_from("11111111-1111-4111-8111-111111111111".to_owned()).unwrap();
        assert_eq!(initial.len(), 2);
        assert!(initial[&id].status == Status::Reachable);
        assert!(initial[&id].access == Access::ApprovalRequired);
        assert!(initial[&id].can_suggest_handoff());

        let target = Target::Linked(Some(id));
        let mut acquisitions = 0;
        for choice in [Target::Linked(None), target] {
            for adapter in ["local T3", "direct"] {
                assert!(
                    choice
                        .local_adapter(|| {
                            acquisitions += 1;
                            adapter
                        })
                        .is_none()
                );
            }
        }
        let mut entries = cli.0[LIST].take();
        cli.0[LIST] = json!([]);
        assert!(inventory(&cli).await.unwrap().is_empty());
        cli.0[LIST] = json!([entries[1]]);
        assert!(!inventory(&cli).await.unwrap().contains_key(&id));
        cli.0[LIST] = Value::Null;
        assert!(matches!(
            inventory(&cli).await,
            Err(LinkError::Discovery(DiscoveryError::Timeout))
        ));
        entries.as_array_mut().unwrap().reverse();
        cli.0[LIST] = entries;
        let restored = inventory(&cli).await.unwrap();
        assert!(restored[&id] == initial[&id]);
        assert!(target.local_adapter(|| acquisitions += 1).is_none());
        assert_eq!(acquisitions, 0);
        assert_eq!(Target::Local.local_adapter(|| "direct"), Some("direct"));
    }

    #[tokio::test]
    async fn no_inventory_without_qualified_connected_t3() {
        let mut cli = fixture();
        cli.0.as_object_mut().unwrap().remove(LIST);
        for (response, expected) in [
            (
                json!({"stderr": "No running T3 Code server uses test. Start T3 Code, then retry."}),
                LinkError::ServerOffline,
            ),
            (
                json!({"stderr":"Permission denied"}),
                DiscoveryError::Denied.into(),
            ),
            (
                json!({"stderr":"unrecognized diagnostic"}),
                LinkError::ServerUnverified,
            ),
            (json!([{"error": "offline"}]), LinkError::ServerUnverified),
            (json!("not JSON"), DiscoveryError::InvalidOutput.into()),
            (Value::Null, DiscoveryError::Timeout.into()),
        ] {
            cli.0[CHECK] = response;
            assert_eq!(inventory(&cli).await.err(), Some(expected));
        }
        cli.0.as_object_mut().unwrap().remove(CHECK);
        const HELP: &str = "environment list --help";
        for (response, expected) in [
            (
                json!("USAGE\n  t3 environment list [flags]\nFLAGS\n  --text"),
                LinkError::Unsupported,
            ),
            (json!("FLAGS\n  --json"), LinkError::Unverified),
            (
                json!({"stderr":"Permission denied"}),
                DiscoveryError::Denied.into(),
            ),
            (
                json!({"stderr":"unrecognized diagnostic"}),
                DiscoveryError::Failed.into(),
            ),
            (Value::Null, DiscoveryError::Timeout.into()),
        ] {
            cli.0[HELP] = response;
            assert_eq!(inventory(&cli).await.err(), Some(expected));
        }
        cli.0.as_object_mut().unwrap().remove(HELP);
        cli.0["--version"] = json!({"stderr":"Permission denied"});
        assert_eq!(
            inventory(&cli).await.err(),
            Some(DiscoveryError::Denied.into())
        );
        cli.0["--version"] = json!("t3 v0.2.0");
        assert!(matches!(inventory(&cli).await, Err(LinkError::Unsupported)));
    }

    #[tokio::test]
    async fn absent_permissions_and_unavailable_links_never_suggest_delegation() {
        let mut cli = fixture();
        for access in [
            "read-only",
            "approval-required",
            "auto-accept-edits",
            "auto",
            "full-access",
        ] {
            for status in ["reachable", "unreachable", "expired"] {
                cli.0[LIST][0]["access"] = json!(access);
                cli.0[LIST][0]["status"] = json!(status);
                let links = inventory(&cli).await.unwrap();
                assert_eq!(
                    links.values().any(|link| link.can_suggest_handoff()),
                    status == "reachable" && access != "read-only"
                );
            }
        }
        cli.0[LIST] = json!({"stderr": "Permission denied"});
        assert!(matches!(
            inventory(&cli).await,
            Err(LinkError::Discovery(DiscoveryError::Denied))
        ));
    }

    #[tokio::test]
    async fn reject_positional_link_even_among_valid_objects() {
        let mut cli = fixture();
        cli.0[LIST][1] = json!([
            "22222222-2222-4222-8222-222222222222",
            "reachable",
            "full-access"
        ]);
        assert_eq!(
            inventory(&cli).await.err(),
            Some(DiscoveryError::InvalidOutput.into())
        );
    }

    #[tokio::test]
    async fn reject_entire_snapshot_on_ambiguous_identity_or_incomplete_access() {
        let mut cli = fixture();
        let original = cli.0[LIST][1].clone();
        for (field, invalid) in [
            ("environmentId", cli.0[LIST][0]["environmentId"].clone()),
            ("environmentId", json!(NIL_PROJECT)),
            ("environmentId", json!("private-marker")),
            ("environmentId", json!("11111111111141118111111111111111")),
            ("access", json!("new-mode")),
            ("access", Value::Null),
            ("status", json!("unknown")),
        ] {
            cli.0[LIST][1] = original.clone();
            cli.0[LIST][1][field] = invalid;
            assert!(matches!(
                inventory(&cli).await,
                Err(LinkError::Discovery(DiscoveryError::InvalidOutput))
            ));
        }
    }
}

#[tokio::test]
async fn fresh_service_discovery_does_not_initialize_a_t3_profile() {
    struct Fresh(Transcript);
    impl Probe for Fresh {
        async fn fresh_home(&self) -> bool {
            true
        }
        async fn run(&self, args: &[&str]) -> Result<Reply, DiscoveryError> {
            assert!(args.contains(&"--help") || args == ["--version"]);
            self.0.run(args).await
        }
    }
    let links = Fresh(Transcript(
        serde_json::from_str(include_str!("../tests/fixtures/links-0.1.16.json")).unwrap(),
    ));
    assert_eq!(
        crate::linked::inventory(&links).await.err(),
        Some(axiom_engine::linked::LinkError::ServerOffline)
    );
    let report = discover(&Fresh(Transcript::current())).await.unwrap();
    assert!(T3::can_start_service(&report));
    assert_eq!(report.provider, Readiness::Unverified);
    assert_ne!(report.support(Operation::Status), Supported);
}

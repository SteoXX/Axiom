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

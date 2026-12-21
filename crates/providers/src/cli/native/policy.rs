//! An OS requirements file is necessary but insufficient. Codex composes
//! requirements from multiple sources. Its effective denial must name only
//! the inspected file, with neither a composite nor an unknown source.
use std::{
    path::Path,
    time::{Duration, SystemTime},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub(super) const REPORT_TTL: Duration = Duration::from_secs(900);

#[cfg(windows)]
pub const REQUIREMENTS: &str = r"C:\ProgramData\OpenAI\Codex\requirements.toml";
#[cfg(unix)]
pub const REQUIREMENTS: &str = "/etc/codex/requirements.toml";

const POLICY: &str = "[mcp_servers]\n[features]\nmulti_agent=false\nmulti_agent_v2=false\napps=false\nplugins=false\n";
pub(super) const FLAGS: [&str; 18] = [
    "-c",
    "agents.enabled=false",
    "-c",
    "features.multi_agent=false",
    "-c",
    "features.multi_agent_v2=false",
    "-c",
    "features.apps=false",
    "-c",
    "features.plugins=false",
    "-c",
    "model_provider=openai",
    "-c",
    "forced_login_method=chatgpt",
    "-c",
    "chatgpt_base_url=https://chatgpt.com/backend-api/",
    "-c",
    "openai_base_url=",
];
pub(super) const ANONYMOUS: [&str; 2] = ["-c", "cli_auth_credentials_store=ephemeral"];
pub(super) const PROBE: [&str; 6] = [
    "-c",
    r#"mcp_servers.axiom-deny-check.command="axiom-never-execute""#,
    "mcp",
    "get",
    "axiom-deny-check",
    "--json",
];

pub(super) fn exact(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= 128)
        && std::fs::read_to_string(path).is_ok_and(|s| s.replace("\r\n", "\n") == POLICY)
}

pub(super) fn mcp_denied(text: &str) -> bool {
    #[derive(serde::Deserialize)]
    struct Evidence {
        name: String,
        enabled: bool,
        disabled_reason: String,
    }
    serde_json::from_str::<Evidence>(text).is_ok_and(|e| {
        e.name == PROBE[4]
            && !e.enabled
            && e.disabled_reason == format!("requirements ({REQUIREMENTS})")
    })
}

// Read the projection emitted before app-server initialization. Never open
// a provider connection. Only an unambiguous ChatGPT route is supported.
pub(super) fn requirements_match(text: &str) -> bool {
    use serde_json::{Value, json};
    let Ok(data) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let Some(req) = data.pointer("/configRequirements/requirements") else {
        return false;
    };
    data["appServerVersion"] == "0.178.0"
        && req["allowedLoginMethods"] == json!(["chatgpt"])
        && req["featureRequirements"]
            == json!({
                "multi_agent":false, "multi_agent_v2":false, "apps":false, "plugins":false
            })
        && [
            "modelProvider",
            "modelProviders",
            "allowedModelProviders",
            "chatgptBaseUrl",
        ]
        .iter()
        .all(|key| req.get(key).is_some_and(Value::is_null))
}

pub(super) fn features_off(text: &str) -> bool {
    ["multi_agent", "multi_agent_v2", "apps", "plugins"]
        .iter()
        .all(|key| {
            let mut rows = text
                .lines()
                .map(str::split_whitespace)
                .filter(|row| row.clone().next() == Some(*key));
            rows.next().is_some_and(|row| row.last() == Some("false")) && rows.next().is_none()
        })
}

const UNMANAGED: &str = "No managed policy on this machine. Every setting belongs to the user.";
const OFFLINE: &str =
    "No T3 Code server is running from this T3 home. The installed policy applies when one starts.";

fn report(text: &str) -> Option<&str> {
    let mut lines = text.lines().filter(|l| !l.is_empty());
    let first = lines.next()?;
    let last = lines.next()?;
    (first == UNMANAGED && lines.next().is_none()).then_some(last)
}

pub(super) fn offline(text: &str) -> bool {
    report(text) == Some(OFFLINE)
}

pub(super) fn matches_server(text: &str, pid: u32) -> bool {
    let Some(stamp) = report(text)
        .and_then(|line| line.strip_prefix(&format!("The running server (pid {pid}, started ")))
        .and_then(|line| line.strip_suffix(") runs without a policy, as installed."))
    else {
        return false;
    };
    utc_timestamp(stamp).is_some()
}

fn utc_timestamp(stamp: &str) -> Option<SystemTime> {
    // T3's DateTime.formatIso uses UTC with milliseconds.
    if stamp.len() != 24 || !stamp.ends_with('Z') || stamp.as_bytes()[19] != b'.' {
        return None;
    }
    OffsetDateTime::parse(stamp, &Rfc3339).ok().map(Into::into)
}

// T3's CLI takes the MCP origin from this separate file. Its policy
// report alone would miss an origin change with the same PID and timestamp.
#[derive(serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Endpoint {
    version: u8,
    pid: u32,
    port: u16,
    host: String,
    origin: String,
    owner_id: String,
    server_version: String,
    started_at: String,
    managed_policy: (),
}

impl Endpoint {
    pub(super) fn local(bytes: &[u8]) -> Option<Self> {
        let record: Self = serde_json::from_slice(bytes).ok()?;
        (record.version == 1
            && record.pid > 1
            && record.port > 0
            && record.host == "127.0.0.1"
            && record.origin == format!("http://127.0.0.1:{}", record.port)
            && !record.owner_id.is_empty()
            && record.server_version == crate::T3::VERSION
            && utc_timestamp(&record.started_at).is_some())
        .then_some(record)
    }

    pub(super) fn parse(bytes: &[u8], policy: &str, pid: u32) -> Option<Self> {
        let record = Self::local(bytes)?;
        (record.pid == pid
            && matches_server(policy, pid)
            && policy.contains(&format!("started {})", record.started_at)))
        .then_some(record)
    }
}

// A local machine probe must never load an account's remote policy. T3
// owns the authenticated provider read. Reject plans which can contribute
// an extra enterprise requirements layer and all unknown classifications.
pub(super) fn personal_subscription(
    bytes: &[u8],
    endpoint: &Endpoint,
    earliest: SystemTime,
    now: SystemTime,
) -> bool {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Snapshot {
        instance_id: String,
        driver: String,
        enabled: bool,
        installed: bool,
        version: String,
        status: String,
        checked_at: String,
        auth: Auth,
        usage_limits: Usage,
    }
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Usage {
        checked_at: String,
        unavailable: Option<serde::de::IgnoredAny>,
        windows: Vec<Window>,
    }
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Window {
        used_percent: f64,
    }
    #[derive(serde::Deserialize)]
    struct Auth {
        status: String,
        r#type: String,
        label: String,
        endpoint: Option<String>,
    }
    let Ok(data) = serde_json::from_slice::<Snapshot>(bytes) else {
        return false;
    };
    let Some(started) = utc_timestamp(&endpoint.started_at) else {
        return false;
    };
    // A metadata-only refresh can republish a stale provider or usage check.
    let fresh = |stamp| {
        utc_timestamp(stamp).is_some_and(|checked| {
            checked >= earliest.max(started)
                && now
                    .duration_since(checked)
                    .is_ok_and(|age| age <= REPORT_TTL)
        })
    };
    data.instance_id == "codex"
        && data.driver == "codex"
        && data.installed
        && data.enabled
        && data.version == "0.178.0"
        && data.status == "ready"
        && data.auth.status == "authenticated"
        && data.auth.r#type == "chatgpt"
        && data.auth.endpoint.is_none()
        && data.usage_limits.unavailable.is_none()
        && !data.usage_limits.windows.is_empty()
        && data
            .usage_limits
            .windows
            .iter()
            .all(|w| (0.0..100.0).contains(&w.used_percent))
        && fresh(&data.usage_limits.checked_at)
        && fresh(&data.checked_at)
        && matches!(
            data.auth.label.as_str(),
            "ChatGPT Free Subscription"
                | "ChatGPT Go Subscription"
                | "ChatGPT Plus Subscription"
                | "ChatGPT Pro 100 Subscription"
                | "ChatGPT Pro 200 Subscription"
                | "ChatGPT Pro 500 Subscription"
        )
}

// T3 refreshes PATH from the user's login shell. Pin the existing CLI
// explicitly in the private instance, including for automatic discovery.
pub(super) fn settings(codex: &Path) -> Option<Vec<u8>> {
    let binary = codex.to_str()?;
    if binary.trim() != binary || !codex.is_absolute() {
        return None;
    }
    serde_json::to_vec(&serde_json::json!({
        "projectSettingsFolded":true, "providerDisplayNamesMigrated":true,
        "idleCompaction":"onReturn",
        "providerInstances":{"codex":{"driver":"codex","enabled":true,
            "config":{"setupMode":"existing","binaryPath":binary,"launchArgs":FLAGS.join(" ")}}}
    }))
    .ok()
}

pub fn native_settings(bytes: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return false;
    };
    value
        .pointer("/providerInstances/codex/config/binaryPath")
        .and_then(|path| settings(Path::new(path.as_str()?)))
        .as_deref()
        == Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(target_os = "linux"))]
    #[test]
    #[ignore = "manual discovery of pinned binaries on a fresh hosted runner only"]
    fn pinned_discovery() {
        use std::{
            env, fs,
            process::{Command, Stdio},
        };
        assert_eq!(
            env::var("RUNNER_ENVIRONMENT").as_deref(),
            Ok("github-hosted")
        );
        assert!(exact(Path::new(REQUIREMENTS)));
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for name in ["codex", "t3"] {
            fs::create_dir(root.join(name)).unwrap();
        }
        let run = |tool: &str, args: &[&str]| {
            let mut cmd = Command::new(env::var_os(tool).unwrap());
            cmd.env_clear();
            for key in [
                "SystemRoot",
                "SystemDrive",
                "ComSpec",
                "ProgramData",
                "PATH",
                "TMPDIR",
                "TEMP",
                "TMP",
            ] {
                if let Some(value) = env::var_os(key) {
                    cmd.env(key, value);
                }
            }
            let child = cmd
                .current_dir(root)
                .env("HOME", root)
                .env("USERPROFILE", root)
                .env("T3CODE_HOME", root.join("t3"))
                .env("CODEX_HOME", root.join("codex"))
                .env("DO_NOT_TRACK", "1")
                .env("NO_COLOR", "1")
                .stdin(Stdio::null())
                .args(args)
                .output()
                .unwrap();
            assert!(child.status.success(), "unsuccessful {tool} command");
            String::from_utf8(child.stdout).unwrap()
        };
        let cli = |args: &[&str]| {
            run(
                "AXIOM_FIXTURE_CODEX",
                &[&ANONYMOUS[..], &FLAGS[..], args].concat(),
            )
        };
        assert_eq!(
            run("AXIOM_FIXTURE_CODEX", &["--version"]).trim(),
            "codex-cli 0.178.0"
        );
        assert!(mcp_denied(&cli(&PROBE)));
        assert!(features_off(&cli(&["features", "list"])));
        assert!(requirements_match(&cli(&[
            "app-server",
            "--print-startup-config"
        ])));
        assert_eq!(run("AXIOM_FIXTURE_T3", &["--version"]).trim(), "t3 v0.1.16");
        assert!(offline(&run("AXIOM_FIXTURE_T3", &["policy", "show"])));
    }

    #[test]
    fn exact_requirements_and_unique_effective_source_are_both_required() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("requirements.toml");
        assert!(!exact(&file));
        for body in [
            "",
            "[mcp_servers]",
            &POLICY.replace("false", "true"),
            &format!("{POLICY}[extra]"),
        ] {
            std::fs::write(&file, body).unwrap();
            assert!(!exact(&file));
        }
        for body in [POLICY.to_string(), POLICY.replace('\n', "\r\n")] {
            std::fs::write(&file, body).unwrap();
            assert!(exact(&file));
        }
        assert!(PROBE[1].contains(PROBE[4]));
        assert!(ANONYMOUS[1].ends_with("=ephemeral"));
        assert!(FLAGS.contains(&"agents.enabled=false"));
        let good = serde_json::json!({"name":PROBE[4], "enabled":false, "disabled_reason":format!("requirements ({REQUIREMENTS})")}).to_string();
        assert!(mcp_denied(&good));
        for bad in [
            good.replace("false", "true"),
            good.replace(PROBE[4], "other"),
            good.replace(
                "requirements (",
                "requirements (requirements layers: cloud, ",
            ),
            "{}".into(),
        ] {
            assert!(!mcp_denied(&bad));
        }
        let features = "apps stable false\nplugins stable false\nmulti_agent deprecated false\nmulti_agent_v2 stable false\n";
        assert!(features_off(features));
        assert!(!features_off("multi_agent_v2 stable false"));
        assert!(!features_off(&features.repeat(2)));
        assert!(!features_off(
            &features.replace("stable false", "stable true")
        ));
    }

    #[test]
    fn reject_other_routes_and_implicit_app_connections() {
        let data = serde_json::json!({"appServerVersion":"0.178.0","configRequirements":{"requirements":{
            "allowedLoginMethods":["chatgpt"],"modelProvider":null, "modelProviders":null,
            "allowedModelProviders":null,"chatgptBaseUrl":null,
            "featureRequirements":{"apps":false,"plugins":false,"multi_agent":false,"multi_agent_v2":false}
        }}}).to_string();
        assert!(requirements_match(&data));
        for change in [
            data.replace("chatgpt\"", "api\""),
            data.replace("\"apps\":false", "\"apps\":true"),
            data.replace("\"chatgptBaseUrl\":null", "\"chatgptBaseUrl\":\"other\""),
            data.replace("\"modelProvider\":null", "\"modelProvider\":\"custom\""),
            data.replace("plugins", "missing"),
        ] {
            assert!(!requirements_match(&change));
        }
    }

    #[test]
    fn private_instance_pins_the_binary_and_rejects_all_extra_settings() {
        let path = std::env::current_exe().unwrap();
        let data = settings(&path).unwrap();
        assert!(native_settings(&data));
        let mut custom: serde_json::Value = serde_json::from_slice(&data).unwrap();
        custom["providerInstances"]["codex"]["config"]["setupMode"] = "managed".into();
        assert!(!native_settings(&serde_json::to_vec(&custom).unwrap()));
        assert!(!native_settings(b"{}"));
    }

    #[test]
    fn only_a_single_exact_live_identity_matches() {
        let down = format!("{UNMANAGED}\n\n{OFFLINE}\n");
        assert!(offline(&down));
        let live = format!(
            "{UNMANAGED}\n\nThe running server (pid 42, started 2026-12-21T11:04:21.001Z) runs without a policy, as installed.\n"
        );
        assert!(matches_server(&live, 42));
        let state = serde_json::json!({"version":1,"pid":42,"host":"127.0.0.1","port":3773,"origin":"http://127.0.0.1:3773","startedAt":"2026-12-21T11:04:21.001Z","serverVersion":"0.1.16","managedPolicy":null,"ownerId":"original"}).to_string();
        let original = Endpoint::parse(state.as_bytes(), &live, 42).unwrap();
        let provider = serde_json::json!({"instanceId":"codex","driver":"codex","installed":true,"enabled":true,
            "status":"ready","version":"0.178.0","checkedAt":"2026-12-21T11:04:21.002Z",
            "usageLimits":{"checkedAt":"2026-12-21T11:04:21.002Z","windows":[{"usedPercent":12.5}]},
            "auth":{"type":"chatgpt","status":"authenticated","label":"ChatGPT Pro 200 Subscription"}}).to_string();
        let start = utc_timestamp(&original.started_at).unwrap();
        let now = start + Duration::from_secs(1);
        let valid = |bytes: &[u8]| personal_subscription(bytes, &original, start, now);
        assert!(valid(provider.as_bytes()));
        assert!(!personal_subscription(
            provider.as_bytes(),
            &original,
            now,
            now
        ));
        assert!(!personal_subscription(
            provider.as_bytes(),
            &original,
            start,
            now + REPORT_TTL
        ));
        for change in [
            provider.replace("Pro 200", "Business"),
            provider.replace("12.5", "100"),
            provider.replace(
                r#""auth":{"#,
                r#""auth":{"endpoint":"https://other.invalid","#,
            ),
            provider.replace(r#""usageLimits":{"#, r#""usageLimits":{"unavailable":{},"#),
            provider.replace("Pro 200", "Enterprise"),
            provider.replace("Pro 200", "Unknown"),
            provider.replace(".002Z", ".000Z"),
            provider.replacen("11:04:21", "11:24:21", 1),
            provider.replace("2026-12-21", "2026-02-31"),
            provider.replace("chatgpt", "apiKey"),
            provider.replace("ready", "warning"),
            provider.replace("codex", "other"),
        ] {
            assert!(!valid(change.as_bytes()));
        }
        assert!(
            Endpoint::parse(
                state.replace("http://127.0.0.1", "http://other").as_bytes(),
                &live,
                42
            )
            .is_none()
        );
        assert!(Endpoint::parse(state.replace(".001Z", ".002Z").as_bytes(), &live, 42).is_none());
        assert!(
            Endpoint::parse(state.replace("3773", "3774").as_bytes(), &live, 42).unwrap()
                != original
        );
        assert!(!offline(&live));
        assert!(!matches_server(&down, 42));
        assert!(!matches_server(&live, 4));
        assert!(!matches_server(&live.repeat(2), 42));
        assert!(!matches_server(&live.replace("2026", ""), 42));
    }
}

//! An OS requirements file is necessary but insufficient. Codex composes
//! requirements from multiple sources. Its effective denial must name only
//! the inspected file, with neither a composite nor an unknown source.
use std::path::Path;

#[cfg(windows)]
pub const REQUIREMENTS: &str = r"C:\ProgramData\OpenAI\Codex\requirements.toml";
#[cfg(unix)]
pub const REQUIREMENTS: &str = "/etc/codex/requirements.toml";

const POLICY: &str = "[mcp_servers]\n[features]\nmulti_agent=false\nmulti_agent_v2=false\n";
pub(super) const FLAGS: [&str; 8] = [
    "-c",
    "agents.enabled=false",
    "-c",
    "features.multi_agent=false",
    "-c",
    "features.multi_agent_v2=false",
    "-c",
    "model_provider=openai",
];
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

pub(super) fn delegation_off(text: &str) -> bool {
    ["multi_agent", "multi_agent_v2"].iter().all(|key| {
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
    // T3's DateTime.formatIso uses UTC with milliseconds.
    stamp.len() == 24
        && stamp
            .bytes()
            .zip(b"0000-00-00T00:00:00.000Z")
            .all(|(byte, expected)| {
                if *expected == b'0' {
                    byte.is_ascii_digit()
                } else {
                    byte == *expected
                }
            })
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
        let features = "multi_agent deprecated false\nmulti_agent_v2 stable false\n";
        assert!(delegation_off(features));
        assert!(!delegation_off("multi_agent_v2 stable false"));
        assert!(!delegation_off(&features.repeat(2)));
        assert!(!delegation_off(
            &features.replace("stable false", "stable true")
        ));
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
        assert!(!offline(&live));
        assert!(!matches_server(&down, 42));
        assert!(!matches_server(&live, 4));
        assert!(!matches_server(&live.repeat(2), 42));
        assert!(!matches_server(&live.replace("2026", ""), 42));
    }
}

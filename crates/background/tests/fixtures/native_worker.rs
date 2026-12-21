//! Built as two local executables by the offline native setup integration test.
use std::{
    env,
    fs::{self, File},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let command = args.join(" ");
    let codex = env::current_exe().unwrap().file_stem().unwrap() == "codex";
    let home = env::var_os("T3CODE_HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    if command == "--version" {
        println!(
            "{}",
            if codex {
                "codex-cli 0.178.0"
            } else {
                "t3 v0.1.16"
            }
        );
        return;
    }
    if codex || command.starts_with("serve ") {
        for name in [
            "CODEX_API_KEY",
            "OPENAI_API_KEY",
            "OPENAI_BASE_URL",
            "NODE_OPTIONS",
        ] {
            assert!(env::var_os(name).is_none());
        }
        let flags = env::var("T3CODE_CODEX_LAUNCH_ARGS").unwrap();
        assert_eq!(
            flags,
            "-c agents.enabled=false -c features.multi_agent=false -c features.multi_agent_v2=false -c model_provider=openai"
        );
        assert_eq!(env::var("T3CODE_LAN").unwrap(), "false");
        assert_eq!(env::var("T3CODE_TAILSCALE_SERVE").unwrap(), "false");
    }
    if codex {
        if command == "login status" {
            if home.join("logged-out").exists() {
                std::process::exit(1);
            }
            eprintln!("Logged in using ChatGPT");
        } else if command.ends_with("mcp get axiom-deny-check --json") {
            if home.join("unverified").exists() {
                println!("{{}}");
                return;
            }
            let source = if cfg!(windows) {
                r"C:\\ProgramData\\OpenAI\\Codex\\requirements.toml"
            } else {
                "/etc/codex/requirements.toml"
            };
            println!(
                r#"{{"name":"axiom-deny-check","enabled":false,"disabled_reason":"requirements ({source})"}}"#
            );
        } else if command.ends_with("features list") {
            println!("multi_agent deprecated false\nmulti_agent_v2 stable false");
        } else {
            std::process::exit(2);
        }
        return;
    }
    match command.as_str() {
        "--help" => println!("SUBCOMMANDS\n  thread"),
        "thread --help" => println!("SUBCOMMANDS\n  start\n  list\n  send\n  show\n  configure"),
        _ if command.starts_with("thread ") && command.ends_with(" --help") => println!(
            "t3 thread {} [flags]\nFLAGS\n  --json\n  --project",
            args[1]
        ),
        "policy show" => {
            fs::create_dir_all(home.join("userdata")).unwrap();
            println!("No managed policy on this machine. Every setting belongs to the user.\n");
            if live(&home) {
                let pid = fs::read_to_string(home.join("pid")).unwrap();
                let ms = if home.join("replaced").exists() {
                    "002"
                } else {
                    "001"
                };
                println!(
                    "The running server (pid {pid}, started 2026-12-21T11:04:21.{ms}Z) runs without a policy, as installed."
                );
            } else {
                println!(
                    "No T3 Code server is running from this T3 home. The installed policy applies when one starts."
                );
            }
        }
        "serve --host 127.0.0.1" => {
            let lock = File::create(home.join("running")).unwrap();
            lock.try_lock().unwrap();
            let settings = fs::read_to_string(home.join("userdata/settings.json")).unwrap();
            assert!(settings.contains("binaryPath") && settings.contains("agents.enabled=false"));
            fs::write(home.join("userdata/environment-id"), "fixture").unwrap();
            fs::write(home.join("pid"), std::process::id().to_string()).unwrap();
            loop {
                thread::sleep(Duration::from_millis(100));
            }
        }
        _ if command.starts_with("thread list ") => {
            if live(&home) {
                println!("[]")
            } else {
                eprintln!("No running T3 Code server uses test. Start T3 Code, then retry.");
                std::process::exit(1);
            }
        }
        _ => {
            fs::write(home.join("unexpected"), "").unwrap();
            std::process::exit(2);
        }
    }
}

fn live(home: &Path) -> bool {
    home.join("pid").exists()
        && File::open(home.join("running")).is_ok_and(|f| f.try_lock().is_err())
}

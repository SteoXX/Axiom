//! Built as two local executables by the offline native setup integration test.
use std::{
    env,
    fs::{self, File},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

const FLAGS: &str = "-c agents.enabled=false -c features.multi_agent=false -c features.multi_agent_v2=false -c features.apps=false -c features.plugins=false -c model_provider=openai -c forced_login_method=chatgpt -c chatgpt_base_url=https://chatgpt.com/backend-api/ -c openai_base_url=";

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
    if codex && command.starts_with("app-server") {
        // The real T3 server may discover this fixture but cannot initialize
        // a provider, load an account, connect to MCP or issue a turn.
        if command.ends_with(FLAGS) {
            let exe = env::current_exe().unwrap();
            fs::write(exe.parent().unwrap().join("received-flags"), "").unwrap();
        }
        std::process::exit(2);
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
        assert_eq!(flags, FLAGS);
        assert_eq!(env::var("T3CODE_LAN").unwrap(), "false");
        assert_eq!(env::var("T3CODE_TAILSCALE_SERVE").unwrap(), "false");
    }
    if codex {
        if command.starts_with("-c ") {
            let scratch = PathBuf::from(env::var_os("CODEX_HOME").unwrap());
            assert_eq!(scratch.parent().unwrap(), home);
            assert!(command.starts_with("-c cli_auth_credentials_store=ephemeral "));
        }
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
        } else if command.ends_with("app-server --print-startup-config") {
            if home.join("alternate-route").exists() {
                println!("{{}}");
            } else {
                println!(
                    "{}",
                    r#"{"appServerVersion":"0.178.0","configRequirements":{"requirements":{"allowedLoginMethods":["chatgpt"],"modelProvider":null,"modelProviders":null,"allowedModelProviders":null,"chatgptBaseUrl":null,"featureRequirements":{"apps":false,"plugins":false,"multi_agent":false,"multi_agent_v2":false}}}}"#
                );
            }
        } else if command.ends_with("features list") {
            println!(
                "apps stable false\nplugins stable false\nmulti_agent deprecated false\nmulti_agent_v2 stable false"
            );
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
                    "The running server (pid {pid}, started 2024-01-01T11:04:21.{ms}Z) runs without a policy, as installed."
                );
            } else {
                println!(
                    "No T3 Code server is running from this T3 home. The installed policy applies when one starts."
                );
            }
        }
        "descendant" => {
            let child = File::create(home.join("child")).unwrap();
            child.try_lock().unwrap();
            fs::write(home.join("child-ready"), "").unwrap();
            thread::sleep(Duration::from_secs(60));
        }
        "serve --host 127.0.0.1" => {
            let _ = fs::remove_file(home.join("pid"));
            let _ = fs::remove_file(home.join("child-ready"));
            let _child = std::process::Command::new(env::current_exe().unwrap())
                .arg("descendant")
                .spawn()
                .unwrap();
            for _ in 0..250 {
                if home.join("child-ready").exists() {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            assert!(home.join("child-ready").exists());
            let lock = File::create(home.join("running")).unwrap();
            lock.try_lock().unwrap();
            let settings = fs::read_to_string(home.join("userdata/settings.json")).unwrap();
            assert!(settings.contains("binaryPath") && settings.contains("agents.enabled=false"));
            fs::write(home.join("userdata/environment-id"), "fixture").unwrap();
            let state = r#"{"version":1,"pid":PID,"host":"127.0.0.1","port":3773,"origin":"http://127.0.0.1:3773","startedAt":"2024-01-01T11:04:21.001Z","serverVersion":"0.1.16","managedPolicy":null,"ownerId":"fixture"}"#.replace("PID",&std::process::id().to_string());
            fs::write(home.join("userdata/server-runtime.json"), state).unwrap();
            fs::create_dir_all(home.join("caches")).unwrap();
            fs::write(home.join("pid"), std::process::id().to_string()).unwrap();
            loop {
                if fs::remove_file(home.join("crash")).is_ok() {
                    std::process::exit(9);
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
        _ if command.starts_with("thread start ") => {
            use std::io::Write;
            let title = &args[args.iter().position(|v| v == "--title").unwrap() + 1];
            let mut file = File::options()
                .create(true)
                .append(true)
                .open(home.join("starts"))
                .unwrap();
            writeln!(file, "{title}").unwrap();
            std::process::exit(1);
        }
        _ if command.starts_with("thread show ") => {
            assert!(live(&home));
            println!("{}", report(&home));
        }
        _ if command.starts_with("thread list ") => {
            if live(&home) {
                let key = &args[3];
                if key.starts_with("./") {
                    eprintln!(
                        "No T3 Code project matches '{key}'. Pass a project id or a path inside a project."
                    );
                    std::process::exit(1);
                }
                if key.starts_with("01111111") && home.join("starts").exists() {
                    let report = report(&home);
                    let thread = report
                        .split_once("\"thread\": ")
                        .unwrap()
                        .1
                        .split_once(",\n  \"messages\"")
                        .unwrap()
                        .0;
                    println!("[{thread}]");
                } else {
                    println!("[]");
                }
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

fn report(home: &Path) -> String {
    let starts = fs::read_to_string(home.join("starts")).unwrap();
    include_str!("../../../providers/tests/fixtures/clarification-0.1.16.json")
        .replace("\r\n", "\n")
        .replace("Axiom e286e9b4-9a65-448c-ad64-49564c133c76", starts.trim())
}

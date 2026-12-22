#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod routing;

mod agents;
mod analytics;
mod canvas;
mod catalog;
mod defects;
mod discovery;
mod history;
mod implementation;
mod inbox;
mod lifecycle;
mod linked;
mod messages;
mod pipeline;
mod plan_graph;
mod planning;
mod product;
mod projection;
mod recovery;
mod reported;
mod setup;
mod workspace;

use std::env::{self, consts};
use std::path::PathBuf;

use axiom_engine::{Engine, WorkspaceSnapshot};
use canvas::Canvas;
use dioxus::prelude::*;
use dioxus_desktop::{Config, LogicalSize, WindowBuilder, launch};
use dioxus_document as document;
use messages::Language;

fn main() -> std::process::ExitCode {
    if let Some(code) = axiom_background::engine_entry() {
        return code;
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--quit-engine")
    {
        let stopped = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .is_ok_and(|runtime| runtime.block_on(lifecycle::quit_engine()).is_ok());
        std::process::exit(if stopped { 0 } else { 1 });
    }
    let engine = Engine::default();
    let dom = VirtualDom::new_with_props(shell, engine.workspace());
    let window = WindowBuilder::new()
        .with_title("Axiom")
        .with_inner_size(LogicalSize::new(1260, 800));
    let config = Config::new()
        .with_window(window)
        .with_menu(None)
        .with_background_color((16, 17, 19, 255));
    let config = if smoke_enabled() {
        smoke_startup(config)
    } else {
        config
    };
    launch::launch_virtual_dom(dom, config);
}

fn smoke_startup(config: Config) -> Config {
    use dioxus_desktop::tao::event::{Event, StartCause};

    let start = std::time::Instant::now();
    let mut first_pass = true;
    eprintln!("AXIOM_SMOKE_STAGE launch");
    config
        .with_on_window(move |_, _| {
            eprintln!("AXIOM_SMOKE_STAGE native-window {:?}", start.elapsed());
        })
        .with_custom_event_handler(move |event, _| match event {
            Event::NewEvents(StartCause::Init) => {
                eprintln!("AXIOM_SMOKE_STAGE event-loop {:?}", start.elapsed());
            }
            Event::MainEventsCleared if first_pass => {
                first_pass = false;
                eprintln!("AXIOM_SMOKE_STAGE first-pass {:?}", start.elapsed());
            }
            _ => {}
        })
}

fn shell(workspace: WorkspaceSnapshot) -> Element {
    lifecycle::provide();
    use_hook(|| {
        if smoke_enabled() {
            eprintln!("AXIOM_SMOKE_STAGE first-render");
        }
    });
    let count = use_signal(|| workspace.project_count);
    let mut language = use_signal(|| Language::from_locale(sys_locale::get_locale().as_deref()));
    use_effect(move || {
        let language = language().messages().code;
        document::eval(&format!(
            "document.title = 'Axiom'; document.documentElement.lang = '{language}';"
        ));
    });
    let messages = language().messages();
    let other = language().other();

    rsx! {
        style { {include_str!("shell.css")} {include_str!("lifecycle.css")} }
        main { lang: messages.code, onmounted: smoke_test_heading,
            Canvas { language: language(), count, switch_language: move |_| language.set(other) }
        }
    }
}

async fn open_journal(
    dir: &std::path::Path,
) -> Result<axiom_infrastructure::SqliteJournal, axiom_engine::clarification::Error> {
    lifecycle::initialized().await;
    axiom_infrastructure::SqliteJournal::open_read_only(dir).await
}

fn profile_path() -> Option<PathBuf> {
    env::var_os("AXIOM_DATA_DIR")
        .map(Into::into)
        .or_else(|| dirs::data_local_dir().map(|dir| dir.join("Axiom")))
}

fn smoke_enabled() -> bool {
    env::var_os("AXIOM_DESKTOP_SMOKE").is_some_and(|value| value == "1")
}

// Query the real WebView for the workspace heading before closing its window.
async fn smoke_test_heading(_: Event<MountedData>) {
    if !smoke_enabled() {
        return;
    }
    eprintln!("AXIOM_SMOKE_STAGE mounted");
    let mut smoke = document::eval(include_str!("smoke.js"));
    if let Err(error) = smoke.send(env::var("AXIOM_SMOKE_REPOSITORY").ok()) {
        eprintln!("Could not send the smoke test checkout: {error}");
        dioxus_desktop::window().close();
        return;
    }
    // The WebView can release a finished evaluation before the next Rust
    // poll. Acknowledge the result on the same live channel as the stages.
    let outcome = loop {
        match smoke.recv::<String>().await {
            Ok(event) => {
                if let Some(details) = event.strip_prefix("SMOKE_RESULT ") {
                    break smoke.send(true).map(|_| details.to_owned());
                }
                eprintln!("AXIOM_SMOKE_STAGE {event}");
            }
            Err(error) => break Err(error),
        }
    };
    if lifecycle::quit_engine().await.is_err() {
        eprintln!("SMOKE_ERROR engine did not stop");
        dioxus_desktop::window().close();
        return;
    }
    match outcome {
        Ok(details) if details.starts_with("SMOKE_ERROR ") => eprintln!("{details}"),
        Ok(details) => {
            println!(
                "AXIOM_SMOKE_RENDERED {}/{} {details}",
                consts::OS,
                consts::ARCH
            );
        }
        Err(error) => eprintln!("Could not query the desktop WebView: {error}"),
    }
    dioxus_desktop::window().close();
}

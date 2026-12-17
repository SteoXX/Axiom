#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod canvas;
mod catalog;
mod discovery;
mod history;
mod implementation;
mod inbox;
mod linked;
mod messages;

use std::env::{self, consts};
use std::path::PathBuf;

use axiom_engine::{Engine, WorkspaceSnapshot};
use canvas::Canvas;
use dioxus::prelude::*;
use dioxus_desktop::{Config, LogicalSize, WindowBuilder, launch};
use dioxus_document as document;
use messages::Language;

fn main() {
    let engine = Engine::default();
    let dom = VirtualDom::new_with_props(shell, engine.workspace());
    let window = WindowBuilder::new()
        .with_title("Axiom")
        .with_inner_size(LogicalSize::new(1060, 680));
    let config = Config::new()
        .with_window(window)
        .with_menu(None)
        .with_background_color((16, 17, 19, 255));
    launch::launch_virtual_dom(dom, config);
}

fn shell(workspace: WorkspaceSnapshot) -> Element {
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
    let switch_to = other.messages();

    rsx! {
        style { {include_str!("shell.css")} }
        main { lang: messages.code, onmounted: smoke_test_heading,
            header {
                strong { "Axiom" }
                span { "{messages.projects} · {count}" }
                button {
                    lang: switch_to.code,
                    onclick: move |_| language.set(other),
                    "{switch_to.name}"
                }
                button {
                    onclick: |_| dioxus_desktop::window().close(),
                    "{messages.close}"
                }
            }
            Canvas { language: language(), count }
        }
    }
}

fn profile_path() -> Option<PathBuf> {
    env::var_os("AXIOM_DATA_DIR")
        .map(Into::into)
        .or_else(|| dirs::data_local_dir().map(|dir| dir.join("Axiom")))
}

// Query the real WebView for the workspace heading before closing its window.
async fn smoke_test_heading(_: Event<MountedData>) {
    if !env::var_os("AXIOM_DESKTOP_SMOKE").is_some_and(|value| value == "1") {
        return;
    }

    match document::eval(include_str!("smoke.js"))
        .join::<String>()
        .await
    {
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

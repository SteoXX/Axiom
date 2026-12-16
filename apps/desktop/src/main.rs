#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod discovery;
mod messages;

use std::env::{self, consts};

use axiom_engine::{Engine, WorkspaceSnapshot};
use dioxus::prelude::*;
use dioxus_desktop::{Config, LogicalSize, WindowBuilder, launch};
use dioxus_document as document;
use discovery::DiscoveryPanel;
use messages::Language;

fn main() {
    let engine = Engine::default();
    let dom = VirtualDom::new_with_props(shell, engine.workspace());
    let window = WindowBuilder::new()
        .with_title("Axiom")
        .with_inner_size(LogicalSize::new(720, 460));
    let config = Config::new()
        .with_window(window)
        .with_menu(None)
        .with_background_color((16, 17, 19, 255));
    launch::launch_virtual_dom(dom, config);
}

fn shell(workspace: WorkspaceSnapshot) -> Element {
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
        main { lang: messages.code,
            header {
                strong { "Axiom" }
                span { "{messages.projects} · {workspace.project_count}" }
                button {
                    lang: switch_to.code,
                    onclick: move |_| language.set(other),
                    "{switch_to.name}"
                }
            }
            section {
                if workspace.project_count == 0 {
                    svg {
                        view_box: "0 0 48 40", width: "48", height: "40",
                        fill: "none", stroke: "currentColor", stroke_width: "2",
                        "aria-hidden": "true",
                        path { d: "M3 32V8a4 4 0 0 1 4-4h11l6 6h17a4 4 0 0 1 4 4v18a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4ZM3 17h42" }
                    }
                    h1 { onmounted: smoke_test_heading, "{messages.empty}" }
                }
                button {
                    onclick: |_| dioxus_desktop::window().close(),
                    "{messages.close}"
                }
            }
            DiscoveryPanel { language: language() }
        }
    }
}

// Query the real WebView for the empty workspace heading before closing its window.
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

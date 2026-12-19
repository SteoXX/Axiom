//! One startup attempt per window. Polling only attaches. In particular,
//! a second window must never undo an explicit shutdown by the first one.
use crate::{messages::Language, profile_path};
use axiom_background::{
    Client, Error, Status,
    workflows::{Command, Reply},
};
use axiom_engine::feature;
use dioxus::prelude::*;
use std::time::Duration;
use tokio::sync::OnceCell;

static INITIAL: OnceCell<Result<Client, Error>> = OnceCell::const_new();

async fn start() -> Result<Client, Error> {
    Client::start(&profile_path().ok_or(Error::Storage)?).await
}

pub(crate) async fn initialized() {
    INITIAL.get_or_init(start).await;
}

pub(crate) async fn client() -> Result<Client, Error> {
    let expected = status().peek().as_ref().map(|s| s.instance);
    let Some(instance) = expected else {
        return Err(Error::Unavailable);
    };
    let transport = attach().await?;
    if transport.instance() != Some(instance) {
        return Err(Error::Stale);
    }
    Ok(transport)
}

async fn attach() -> Result<Client, Error> {
    Client::attach(&profile_path().ok_or(Error::Storage)?).await
}

pub(crate) async fn submit(command: Command) -> Result<Reply, Error> {
    client().await?.workflow(command).await
}

pub(crate) async fn effect(command: Command) -> Result<(), feature::Error> {
    match submit(command).await {
        Ok(Reply::Effect(result)) => result,
        Err(Error::Paused | Error::Reconciling) => Err(feature::Error::Busy),
        _ => Err(feature::Error::Uncertain),
    }
}

#[derive(Clone, Copy)]
struct Connection {
    snapshot: Signal<Option<Status>>,
    cursor: Signal<u64>,
    pending: Signal<bool>,
    failure: Signal<Option<Error>>,
}

pub(crate) fn status() -> Signal<Option<Status>> {
    consume_context::<Connection>().snapshot
}

pub(crate) fn epoch() -> u64 {
    let cursor = consume_context::<Connection>().cursor;
    cursor()
}

impl Connection {
    fn update(mut self, next: Option<Status>) {
        if *self.snapshot.peek() != next {
            self.snapshot.set(next);
            self.cursor += 1;
        }
    }
}

pub(crate) fn provide() {
    let mut connection = Connection {
        snapshot: use_signal(|| None),
        cursor: use_signal(|| 0),
        pending: use_signal(|| true),
        failure: use_signal(|| None),
    };
    use_context_provider(|| connection);
    use_future(move || async move {
        initialized().await;
        let mut first = true;
        let mut ticks = 0;
        loop {
            let before = *connection.cursor.peek();
            let result = async { attach().await?.status().await }.await;
            // Do not overwrite a newer control acknowledgement with an
            // in-flight poll, including an old connection after reconnect.
            if first || (!*connection.pending.peek() && *connection.cursor.peek() == before) {
                if first {
                    connection.pending.set(false);
                }
                match result {
                    Ok(next) => {
                        if connection.snapshot.peek().is_none() {
                            connection.failure.set(None);
                        }
                        ticks += 1;
                        if ticks >= 5 && (next.working || next.busy) {
                            // Refresh elapsed times even during a long check.
                            connection.cursor += 1;
                            ticks = 0;
                        }
                        connection.update(Some(next));
                    }
                    Err(error) => {
                        if connection.failure.peek().is_none() {
                            connection.failure.set(Some(error));
                        }
                        connection.update(None);
                    }
                }
            }
            first = false;
            tokio::time::sleep(Duration::from_millis(850)).await;
        }
    });
}

async fn shutdown(client: &Client, expected: &Status) -> Result<(), Error> {
    client.quit(expected).await?;
    client.wait_for_shutdown().await
}

pub(crate) async fn quit_engine() -> Result<(), Error> {
    let client = Client::attach(&profile_path().ok_or(Error::Storage)?).await?;
    shutdown(&client, &client.status().await?).await
}

#[derive(Clone, Copy)]
enum Action {
    Connect,
    Pause,
    Stop,
    Quit,
}

fn control(mut connection: Connection, action: Action) {
    if *connection.pending.peek() {
        return;
    }
    let current = connection.snapshot.peek().clone();
    connection.pending.set(true);
    connection.failure.set(None);
    crate::canvas::spawn_for_tool(connection.pending, async move {
        let result = async {
            if matches!(action, Action::Connect) {
                return start().await?.status().await.map(Some);
            }
            let expected = current.ok_or(Error::Unavailable)?;
            let client = client().await?;
            match action {
                Action::Pause => client.pause(&expected, !expected.paused).await.map(Some),
                Action::Stop | Action::Quit => {
                    shutdown(&client, &expected).await?;
                    Ok(None)
                }
                Action::Connect => unreachable!(),
            }
        }
        .await;
        match result {
            Ok(next) => {
                connection.update(next);
                if matches!(action, Action::Quit) {
                    dioxus_desktop::window().close();
                }
            }
            Err(error) => connection.failure.set(Some(error)),
        }
        connection.pending.set(false);
    });
}

fn label(language: Language, current: Option<&Status>, pending: bool) -> &'static str {
    let copy = language.lifecycle();
    match current {
        None if pending => copy.connecting,
        None => copy.disconnected,
        Some(s) if s.reconciling => copy.inspecting,
        Some(s) if s.paused => copy.paused,
        Some(s) if s.working || s.busy => copy.running,
        Some(_) => copy.ready,
    }
}

pub(crate) fn summary(language: Language) -> &'static str {
    let state = consume_context::<Connection>();
    label(language, state.snapshot.read().as_ref(), (state.pending)())
}

#[component]
pub(crate) fn Indicator(language: Language) -> Element {
    let state = use_context::<Connection>();
    let current = state.snapshot.read();
    let pending = (state.pending)();
    let copy = language.lifecycle();
    let title = copy.hint;
    let text = label(language, current.as_ref(), pending);
    rsx! {
        if (state.failure)() == Some(Error::Version) {
            span { role:"alert", class:"notice", "{copy.version}" }
        }
        if current.is_none() && !pending {
            button {id:"restart-engine",onclick:move |_|control(state,Action::Connect), "{text} · {copy.reconnect}"}
        }else{
            span{ class:"work-indicator engine-status", role:"status",title,"{text}"}
        }
    }
}

#[component]
pub(crate) fn Settings(language: Language) -> Element {
    let state = use_context::<Connection>();
    let current = state.snapshot.read();
    let pending = (state.pending)();
    let copy = language.lifecycle();
    let observed = current.as_ref().map(|s| (s.instance, s.control_revision));
    let mut confirming =
        use_signal(|| None::<(Action, Option<(axiom_engine::ids::RequestId, i64)>)>);
    rsx! {
        section {class:"workspace-block engine-settings",aria_label:copy.desktop,
            h2 { {copy.title} }
            strong {role:"status",{label(language,current.as_ref(),pending)}}
            details { id:"setup-details",
                summary { {crate::setup::title(language)} }
                crate::setup::Checks { language }
            }
            p { {copy.close_help} }
            p { {copy.pause_help} }
            if let Some(s)=current.as_ref(){
                div{class:"implementation-actions",
                    button{id:"pause-engine",aria_pressed:s.paused,disabled:pending||s.reconciling,onclick:move |_|control(state,Action::Pause),
                        if s.paused {{copy.resume}}else{{copy.pause}}
                    }
                    button{id:"stop-engine",disabled:pending,onclick:move |_|confirming.set(Some((Action::Stop,observed))),{copy.stop}}
                    button{id:"quit-axiom",disabled:pending,onclick:move |_|confirming.set(Some((Action::Quit,observed))),{copy.quit}}
                }
                if let Some((action,expected))=confirming() && observed==expected {
                    div {class:"notice",role:"alert",
                        p{{copy.warning}}
                        button{id:"confirm-quit",disabled:pending,onclick:move |_|{
                            confirming.set(None);
                            let live=state.snapshot.peek().as_ref().map(|s|(s.instance,s.control_revision));
                            if live==expected {control(state,action);}
                        },if matches!(action,Action::Quit) {{copy.confirm_quit}}else{{copy.confirm_stop}}}
                        button{onclick:move |_|confirming.set(None),{copy.keep}}
                    }
                }
            }else if !pending{
                button{onclick:move |_|control(state,Action::Connect),{copy.reconnect_start}}
            }
            if let Some(error)=(state.failure)(){
                p {role:"alert",class:"notice",
                    {match error {
                        Error::Version=>copy.version,
                        Error::Unauthorized=>copy.permissions,
                        Error::Uncertain=>copy.uncertain,
                        _=>copy.unavailable,
                    }}
                }
            }
        }
    }
}

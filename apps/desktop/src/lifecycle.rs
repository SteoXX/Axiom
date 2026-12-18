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
    initialized().await;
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
            let result = async { client().await?.status().await }.await;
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
    let tr = |en, it| language.translated(en, it);
    match current {
        None if pending => tr("Connecting…", "Connessione…"),
        None => tr("Engine disconnected", "Motore disconnesso"),
        Some(s) if s.reconciling => tr("Checking prior work", "Verifica in corso"),
        Some(s) if s.paused => tr("All starts paused", "Nuovi avvii sospesi"),
        Some(s) if s.working || s.busy => tr("Running in background", "Attivo in background"),
        Some(_) => tr("Engine ready", "Motore pronto"),
    }
}

#[component]
pub(crate) fn Indicator(language: Language) -> Element {
    let state = use_context::<Connection>();
    let current = state.snapshot.read();
    let pending = (state.pending)();
    let title = language.translated(
        "Closing this window keeps the local engine running. Open Settings for controls.",
        "Chiudendo la finestra il motore locale resta attivo. I controlli sono in Impostazioni.",
    );
    let text = label(language, current.as_ref(), pending);
    rsx! {
        if current.is_none() && !pending {
            button {id:"restart-engine",onclick:move |_|control(state,Action::Connect), "{text} · {language.translated(\"Reconnect\",\"Riconnetti\")}"}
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
    let tr = move |en, it| language.translated(en, it);
    let mut confirming = use_signal(|| None::<bool>);
    rsx! {
        section {class:"workspace-block engine-settings",aria_label:tr("Desktop","Desktop"),
            h2 { {tr("Desktop and background work","Desktop e attività in background")} }
            strong {role:"status",{label(language,current.as_ref(),pending)}}
            p { {tr("Minimize to keep the window open. Close it to leave approved work running. Reopen Axiom to reconnect. After a full quit, resume starts explicitly. Login does not start Axiom.","Riduci a icona per tenere aperta la finestra. Chiudila per lasciar proseguire il lavoro autorizzato. Riapri Axiom per riconnetterti. Dopo un’uscita completa, riattiva gli avvii. Axiom non si avvia all’accesso.")} }
            p { {tr("Pause blocks new starts. Active work can finish. Cancel a run from its pipeline. A provider may continue until it confirms a stop.","La pausa blocca i nuovi avvii. Il lavoro attivo può terminare. Annulla una singola esecuzione dalla pipeline. Il provider potrebbe proseguire fino alla conferma di arresto.")} }
            if let Some(s)=current.as_ref(){
                div{class:"implementation-actions",
                    button{id:"pause-engine",aria_pressed:s.paused,disabled:pending||s.reconciling,onclick:move |_|control(state,Action::Pause),
                        if s.paused {{tr("Resume all starts","Riprendi gli avvii")}}else{{tr("Pause all starts","Sospendi gli avvii")}}
                    }
                    button{id:"stop-engine",disabled:pending,onclick:move |_|confirming.set(Some(false)),{tr("Stop engine","Arresta motore")}}
                    button{id:"quit-axiom",disabled:pending,onclick:move |_|confirming.set(Some(true)),{tr("Quit Axiom","Esci da Axiom")}}
                }
                if let Some(quit)=confirming(){
                    div {class:"notice",role:"alert",
                        p{{tr("This stops local coordination for all windows. Unconfirmed actions must be checked on restart. External turns may still run.","Il coordinamento locale si arresterà per tutte le finestre. Al riavvio occorre verificare le azioni senza conferma. I turni esterni potrebbero proseguire.")}}
                        button{id:"confirm-quit",disabled:pending,onclick:move |_|{
                            confirming.set(None);
                            control(state,if quit {Action::Quit}else{Action::Stop});
                        },if quit {{tr("Stop and close this window","Arresta e chiudi questa finestra")}}else{{tr("Confirm stop","Conferma arresto")}}}
                        button{onclick:move |_|confirming.set(None),{tr("Keep running","Mantieni attivo")}}
                    }
                }
            }else if !pending{
                button{onclick:move |_|control(state,Action::Connect),{tr("Start or reconnect","Avvia o riconnetti")}}
            }
            if let Some(error)=(state.failure)(){
                p {role:"alert",class:"notice",
                    {match error {
                        Error::Version=>tr("Engine version mismatch. Quit the previous version before continuing.","Versione del motore incompatibile. Chiudi la versione precedente per continuare."),
                        Error::Unauthorized=>tr("Check the permissions on this local profile.","Verifica i permessi del profilo locale."),
                        Error::Uncertain=>tr("No confirmation. Check the original operation before continuing.","Conferma assente. Verifica l’operazione originale prima di continuare."),
                        _=>tr("Check the engine status and reconnect if needed.","Verifica lo stato del motore e riconnettiti se necessario."),
                    }}
                }
            }
        }
    }
}

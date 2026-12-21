//! Shared by the first empty Overview and Settings, including project Settings.
use crate::{discovery::Report, lifecycle, messages::Language};
use axiom_background::{
    setup::{Action, Configuration, Diagnostics, Service, ServiceFailure, WorkerPaths},
    workflows::{Command, Reply},
};
use axiom_engine::ids::RequestId;
use axiom_engine::provider::{DiscoveryError, Readiness};
use dioxus::prelude::*;

#[derive(Clone, Copy, PartialEq, Debug)]
enum StartFailure {
    Refused,
    Unavailable(ServiceFailure),
    Unconfirmed,
}

fn start_failure(result: Result<Reply, axiom_background::Error>) -> Option<StartFailure> {
    use axiom_background::Error;
    match result {
        Ok(Reply::Service(Ok(()))) => None,
        Err(
            Error::Paused
            | Error::Reconciling
            | Error::Stopping
            | Error::Unauthorized
            | Error::Stale
            | Error::Version,
        )
        | Ok(Reply::Service(Err(ServiceFailure::Cli(DiscoveryError::Denied)))) => {
            Some(StartFailure::Refused)
        }
        Ok(Reply::Service(Err(ServiceFailure::Cli(DiscoveryError::Timeout)))) => {
            Some(StartFailure::Unconfirmed)
        }
        Ok(Reply::Service(Err(cause))) => Some(StartFailure::Unavailable(cause)),
        _ => Some(StartFailure::Unconfirmed),
    }
}

#[derive(Clone, Copy)]
struct State {
    report: Report,
    diagnostics: Signal<Option<Diagnostics>>,
    starting: Signal<bool>,
    failed: Signal<Option<StartFailure>>,
}

pub(crate) fn provide(report: Report, diagnostics: Signal<Option<Diagnostics>>) {
    let starting = use_signal(|| false);
    let failed = use_signal(|| None);
    use_context_provider(|| State {
        report,
        diagnostics,
        starting,
        failed,
    });
}

pub(crate) fn worker_ready() -> bool {
    let state = use_context::<State>();
    let ready = state
        .diagnostics
        .read()
        .as_ref()
        .is_some_and(|d| d.worker_slots.is_some());
    ready
        && !(state.starting)()
        && lifecycle::status()().is_some_and(|s| !s.paused && !s.reconciling)
}

pub(crate) fn title(language: Language) -> &'static str {
    language.translated("Setup and diagnostics", "Configurazione e diagnostica")
}

impl State {
    fn recheck(mut self) {
        self.report.clear();
        self.report.restart();
    }

    fn perform(mut self, revision: RequestId, action: Action) {
        if *self.starting.peek() {
            return;
        }
        self.starting.set(true);
        self.failed.set(None);
        crate::canvas::spawn_for_tool(self.starting, async move {
            let result = lifecycle::submit(Command::Service(revision, action)).await;
            self.failed.set(start_failure(result));
            self.starting.set(false);
            self.recheck();
        });
    }
}

#[component]
pub(crate) fn Checks(language: Language) -> Element {
    let mut state = use_context::<State>();
    let tr = move |en, it| language.translated(en, it);
    let msg = language.messages();
    let engine = lifecycle::status()();
    let checks = state.diagnostics.read();
    let report = state.report.read();
    let checks = checks
        .as_ref()
        .filter(|_| engine.is_some() && report.is_some());
    let current = report.as_ref().filter(|_| checks.is_some());
    let found = current.and_then(|r| r.as_ref().ok());
    let service = checks.map(|d| d.service);
    let git = checks.and_then(|d| d.git.as_deref());
    let slots = checks.and_then(|d| d.worker_slots);
    let pending = report.is_none() || (state.starting)();
    let unavailable = tr("Unavailable", "Non disponibile");
    let unknown = tr("Unverified", "Non verificato");
    let desktop = format!(
        "Axiom {} · {} / {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let local = found.is_some_and(|(_, local)| *local);
    let server = found.map_or(Readiness::Unverified, |(d, _)| d.server);
    let provider = found.map_or(Readiness::Unverified, |(d, _)| d.provider);
    let disconnected = engine.is_none();
    let blocked = tr("Blocked", "Bloccato");
    let eligible = tr("Policy verified", "Criteri verificati");
    let gate = if slots.is_some() { eligible } else { blocked };
    let engine_status = lifecycle::summary(language);
    let paused = engine.as_ref().is_some_and(|s| s.paused);
    let can_start = service == Some(Service::CanStart)
        && engine.is_some_and(|s| !s.paused && !s.reconciling)
        && !pending;
    rsx! {
        style { {include_str!("setup.css")} }
        section { id:"setup", aria_label:title(language),
            div {class:"setup-head",
                h2 { {title(language)} }
                button { id:"setup-recheck", disabled:disconnected || pending,
                    onclick:move |_| { state.failed.set(None); state.recheck(); },
                    if pending {{msg.checking}}else{{msg.retry}}
                }
            }
            div {class:"setup-grid", role:"status", aria_busy:pending,
                section {class:"workspace-block",
                    h3 { {tr("Local workspace","Area di lavoro locale")} }
                    code { id:"setup-platform", "{desktop}" }
                    dl {
                        dt { {tr("Engine","Motore")} } dd { id:"setup-engine","{engine_status}" }
                        dt {"Git"} dd {id:"setup-git",
                            if let Some(version)=git {"{version}"} else if checks.is_some() {{unavailable}} else {{unknown}}
                        }
                    }
                    if paused { p { class:"notice",{language.lifecycle().resume_hint} } }
                    if disconnected {
                        p { class:"notice",{tr("Check the profile permissions and reconnect from Settings.","Verifica i permessi del profilo e riconnettiti da Impostazioni.")} }
                    } else if checks.is_some() && git.is_none() {
                        p {class:"notice",{tr("Install Git or add it to PATH. Quit Axiom and reopen it to enable repository checks.","Installa Git o aggiungilo al PATH. Esci da Axiom e riaprilo per abilitare le verifiche dei repository.")}}
                    }
                }
                section {class:"workspace-block",
                    h3 {"T3 Code" small {{tr("Required for agents","Necessario per gli agenti")}} }
                    dl {
                        dt {"CLI"} dd { id:"setup-cli",
                            match current {
                                Some(Ok((d,_)))=>rsx!{"{d.version}"},
                                Some(Err(error))=>rsx!{span {class:"notice","{language.error(*error)}"}},
                                None=>rsx!{"{unknown}"},
                            }
                        }
                        dt { {tr("Service","Servizio")} } dd {id:"setup-service","{language.server(server)}"}
                        dt { {msg.provider} } dd {id:"setup-provider","{language.readiness(provider)}"}
                    }
                    if let Some(Err(error)) = current {
                        p { id:"t3-setup",
                            if *error == DiscoveryError::InvalidPath {{msg.fix_path}} else {{msg.setup}}
                        }
                    } else if let Some((d,_))=found {
                        if d.version!=axiom_background::setup::WORKER_CLI {
                            p {class:"notice",{tr("Use T3 Code 0.1.16 for local work.","Usa T3 Code 0.1.16 per il lavoro locale.")}}
                        } else if service==Some(Service::NeedProfile) && !cfg!(target_os="linux") {
                            p {{tr("For a new workspace, save a private profile in Connect T3 Code. Inspect any existing work in its original T3 environment.", "Per una nuova area, salva un profilo privato in Collega T3 Code. Controlla il lavoro esistente nel suo ambiente T3 originale.")}}
                        } else if service==Some(Service::NeedProfile) {
                            p {{tr("Existing default T3 sessions are for read-only recovery. For unverified sessions check the original server and Bubblewrap, then inspect Inbox. Use Connect T3 Code for a new workspace.","Le sessioni T3 predefinite esistenti consentono il ripristino in sola lettura. Per sessioni non verificate controlla il server originale e Bubblewrap, poi consulta la posta in arrivo. Usa Collega T3 Code per una nuova area.")}}
                        } else if service==Some(Service::CanStart) {
                            p {{tr("Open Connect T3 Code below to start a dedicated server.", "Apri Collega T3 Code qui sotto per avviare un server dedicato.")}}
                        } else if !local {
                            p {{tr("Check the server and CLI controls, then check again.","Controlla il server e i comandi della CLI, poi ripeti la verifica.")}}
                        } else {
                            p {{tr("Confirm account access and billing in T3 Code before starting a turn.","Verifica accesso e fatturazione in T3 Code prima di avviare un turno.")}}
                        }
                    }
                }
            }
            section {class:"workspace-block setup-gates",
                h3 { {tr("Agent access", "Accesso degli agenti")} }
                dl { id:"setup-gates",
                    dt {{tr("Local AI", "IA locale")}}
                    dd { if local {{tr("T3 reachable", "T3 raggiungibile")}} else {{blocked}} }
                    dt {{tr("Planning", "Pianificazione")}} dd {"{gate}"}
                    dt {{tr("Workers", "Esecutori")}} dd {"{gate}"}
                    dt {{tr("Review", "Revisione")}} dd {"{gate}"}
                    dt {{tr("Linked", "Collegati")}} dd {{tr("T3 handoff only", "Solo passaggio a T3")}}
                }
                if let Some(n)=slots {
                    p {{tr("Dedicated worker slots","Posti dedicati")} " · {n}. " {tr("Each start still requires authorization and a compatible project profile.","Ogni avvio richiede comunque autorizzazione e un profilo di progetto compatibile.")}}
                } else {
                    p {{tr("Planning, workers and review need a dedicated T3 server with a verified policy.","Pianificazione, esecutori e revisione richiedono un server T3 dedicato con criteri verificati.")}}
                }
                if service == Some(Service::Owned) {
                    if !cfg!(target_os="linux") && slots.is_none() {
                        p {class:"notice",{tr("Check the verified policy and the current personal ChatGPT subscription in T3 Code. A missing, stale or managed account report blocks new work. Check again after T3 refreshes.","Verifica i criteri e l’abbonamento ChatGPT personale in T3 Code. Un resoconto mancante, scaduto o relativo a un account gestito blocca i nuovi avvii. Ripeti il controllo dopo l’aggiornamento di T3.")}}
                    }
                    p {{tr("Axiom owns this server. Stopping the engine also stops this server.","Axiom gestisce questo server. Arrestando il motore si arresta anche questo server.")}}
                }
                if (state.starting)() || service == Some(Service::Starting) {
                    p {role:"status",{tr("Updating the dedicated service…", "Aggiornamento del servizio dedicato…")}}
                }
                if let Some(problem)=(state.failed)() {
                    p {id:"setup-action-error",role:"alert",class:"notice",
                        {match problem {
                            StartFailure::Refused => tr("Request refused. Check the engine state and dedicated profile.","Richiesta negata. Verifica lo stato del motore e il profilo dedicato."),
                            StartFailure::Unavailable(cause) => explain(language,cause),
                            StartFailure::Unconfirmed => tr("Request unconfirmed. Check the original profile and server before trying again.","Richiesta non confermata. Verifica il profilo e il server originali prima di riprovare."),
                        }}
                    }
                }
                details { id:"setup-guide",
                    summary { {tr("Connect T3 Code", "Collega T3 Code")} }
                    p {{tr("Verify account, billing and quota in T3 Code. Axiom cannot send turns to linked environments. There is no local fallback.","Verifica account, costi e quota in T3 Code. Axiom non può inviare turni agli ambienti collegati. Non è previsto il ripiego locale.")}}
                    if let Some(check) = checks {
                        WorkerSetup { language, config:check.configuration.as_ref().clone(), revision:check.revision,
                            service:check.service, pending, can_start }
                    }
                }
                if let Some(check)=checks {
                    details {
                        summary {{tr("Local Codex model cache (last 24 hours)", "Cache locale dei modelli Codex (ultime 24 ore)")}}
                        p {{tr("Confirm access and remaining quota in T3 Code.", "Conferma accesso e quota residua in T3 Code.")}}
                        dl {id:"setup-models",
                            for (name,available) in [
                                ("GPT-6.2 Sol · Medium",check.configuration.advertised.map(|a|a.sol_medium)),
                                ("GPT-6.1 Terra · High",check.configuration.advertised.map(|a|a.terra_high)),
                            ] {
                                dt {"{name}"}
                                dd {{match available {
                                    Some(true)=>tr("Listed","In elenco"),
                                    Some(_)=>tr("Pair unavailable in cache","Combinazione assente nella cache"),
                                    None=>unknown
                                }}}
                            }
                        }
                    }
                }
            }
        }
    }
}

fn explain(language: Language, issue: ServiceFailure) -> &'static str {
    let tr = move |en, it| language.translated(en, it);
    use ServiceFailure::*;
    match issue {
        InvalidHome => tr(
            "Choose an absolute path under an existing directory, outside Git checkouts, Axiom and personal T3 and Codex folders. Check T3CODE_HOME for a conflicting override.",
            "Scegli un percorso assoluto in una directory esistente, separato dai repository Git, da Axiom e dalle cartelle personali di T3 e Codex. Controlla eventuali conflitti con T3CODE_HOME.",
        ),
        Occupied => tr(
            "Choose an unused directory. Never replace an existing profile or start a second server.",
            "Scegli una directory inutilizzata. Non sostituire un profilo esistente e non avviare un secondo server.",
        ),
        Permissions if cfg!(windows) => tr(
            "Choose a new private folder on a local disk under your account. Avoid shared folders and junctions.",
            "Scegli una nuova cartella privata sul disco locale del tuo account. Evita cartelle condivise e giunzioni.",
        ),
        Permissions => tr(
            "Use your own private directory with read, write and search access (0700). Avoid links and shared folders.",
            "Usa una tua directory privata con accesso in lettura, scrittura e ricerca (0700). Evita collegamenti e cartelle condivise.",
        ),
        Configuration => tr(
            "Cannot verify saved settings. Inspect the original profile and permissions. Existing files are preserved.",
            "Impossibile verificare le impostazioni salvate. Controlla profilo originale e permessi. I file esistenti sono conservati.",
        ),
        Codex if cfg!(windows) => tr(
            "Select the native codex.exe for Codex CLI 0.178.0.",
            "Seleziona il file nativo codex.exe per Codex CLI 0.178.0.",
        ),
        Codex => tr(
            "Codex CLI 0.178.0 is required. Check the executable and its runtime. Use the launcher named codex.",
            "Serve la CLI Codex 0.178.0. Verifica eseguibile e ambiente di esecuzione. Usa il comando denominato codex.",
        ),
        Login => tr(
            "ChatGPT sign-in was not confirmed. Verify the existing Codex login in T3 Code before restarting. API keys are unsupported.",
            "Accesso a ChatGPT non confermato. Verifica l’accesso Codex esistente in T3 Code prima di riavviare. Le chiavi API non sono supportate.",
        ),
        Isolation => tr(
            "Check Python 3.10+ and Bubblewrap with temporary overlays in /usr/bin. Keep OS protections enabled.",
            "Verifica Python 3.10+ e Bubblewrap con overlay temporanei in /usr/bin. Mantieni attive le protezioni del sistema.",
        ),
        Policy if !cfg!(target_os = "linux") => tr(
            "Cannot verify the administrator’s Codex requirements for MCP and delegation. Keep existing policies in place. Offline work and session checks remain available.",
            "Non è possibile verificare i requisiti Codex dell’amministratore per MCP e delega. Mantieni i criteri esistenti. Puoi lavorare offline e controllare le sessioni.",
        ),
        Policy => tr(
            "An incompatible system policy or launcher blocks workers. Keep managed policies in place.",
            "Criteri di sistema o comando incompatibili bloccano gli esecutori. Mantieni i criteri gestiti.",
        ),
        Pending => tr(
            "Inspect and reconcile pending operations in Inbox before changing the service.",
            "Controlla e riconcilia le operazioni in sospeso in Posta in arrivo prima di modificare il servizio.",
        ),
        Busy => tr(
            "Wait for active work and other setup requests to finish, then check again.",
            "Attendi la fine delle attività e delle altre richieste di configurazione, poi ripeti la verifica.",
        ),
        Stale => tr(
            "The service changed. Check its current state before continuing.",
            "Il servizio è cambiato. Controlla lo stato attuale prima di continuare.",
        ),
        Cli(DiscoveryError::InvalidPath) => tr(
            "Enter absolute paths to trusted executable files, or leave them blank for automatic discovery.",
            "Inserisci percorsi assoluti di file eseguibili attendibili o lasciali vuoti per il rilevamento automatico.",
        ),
        Cli(DiscoveryError::Failed) if cfg!(target_os = "linux") => tr(
            "Service unavailable. Check Bubblewrap permissions, dedicated profile settings and any running server before retrying.",
            "Servizio non disponibile. Controlla permessi di Bubblewrap, impostazioni del profilo dedicato ed eventuali server attivi prima di riprovare.",
        ),
        Cli(error) => language.error(error),
    }
}

#[component]
fn WorkerSetup(
    language: Language,
    config: Configuration,
    revision: RequestId,
    service: Service,
    pending: bool,
    can_start: bool,
) -> Element {
    let state = use_context::<State>();
    let tr = move |en, it| language.translated(en, it);
    let mut paths = use_signal(|| config.paths.clone());
    let saved = config.saved;
    let locked = pending || saved || service == Service::Owned;
    let auto = tr("Detect automatically", "Rileva automaticamente");
    let missing = tr("Missing or unreadable", "Assente o non leggibile");
    let codex = config.tools.codex.as_deref().unwrap_or(missing);
    let python = config.tools.python.as_deref().unwrap_or(missing);
    let overlay = if config.tools.overlay {
        tr("Supported", "Supportato")
    } else {
        missing
    };
    let overridden = config.overrides != WorkerPaths::default();
    let issue = config.problem.or_else(|| config.tools.problem());
    rsx! {
        dl {
            dt {"Codex CLI"} dd {id:"setup-version-codex","{codex}"}
            if cfg!(target_os="linux") {
                dt {"Python"} dd {"{python}"}
                dt {"Bubblewrap · --tmp-overlay"} dd {"{overlay}"}
            } else {
                dt {"Codex · requirements.toml"}
                dd {id:"setup-requirements", {if config.tools.system_policy {
                    tr("Found. Effective policy checked at start.", "Trovato. Verifica dei criteri effettivi all’avvio.")
                } else {tr("Missing or incompatible", "Assente o incompatibile")}}}
            }
            dt {"ChatGPT"} dd {{if service==Service::Owned {tr("Checked at startup","Verificato all’avvio")}else{tr("Checked when starting","Verifica all’avvio")}}}
        }
        if let Some(problem)=issue {
            p {id:"setup-issue",role:"status",class:"notice",{explain(language,problem)}}
        }
        if saved {
            p {id:"setup-saved",{tr("Saved for this workspace. The worker folder stays fixed for recovery.","Configurazione salvata per questa area. La cartella degli esecutori rimane fissa per il ripristino.")}}
        } else {
            p {{tr("For a new workspace, choose an unused private folder. Enter trusted absolute executable paths or leave them blank. Saving fixes these paths for recovery. No software is installed.","Per una nuova area, scegli una cartella privata inutilizzata. Inserisci percorsi assoluti di eseguibili attendibili o lasciali vuoti. Il salvataggio fissa i percorsi per il ripristino. Nessun programma verrà installato.")}}
        }
        if !cfg!(target_os="linux") && !config.overrides.codex.as_os_str().is_empty() {
            p {{tr("Quit the engine and remove AXIOM_CODEX_PATH before setup. A temporary override cannot be saved as the worker’s executable.","Esci dal motore e rimuovi AXIOM_CODEX_PATH prima della configurazione. Il percorso temporaneo non può essere salvato come eseguibile del profilo.")}}
        } else if overridden {
            p {{tr("Environment overrides take priority. Quit the engine to change them.","Le variabili d’ambiente hanno la precedenza. Esci dal motore per modificarle.")}}
        }
        div {class:"worker-paths",
            label {{tr("Dedicated worker folder","Cartella dedicata agli esecutori")}
                input {id:"setup-home", value:"{paths.read().home.display()}", disabled:locked || !config.overrides.home.as_os_str().is_empty(),
                    oninput:move |event|paths.write().home=event.value().into()}
            }
            label {"T3 Code · t3"
                input {id:"setup-t3", value:"{paths.read().t3.display()}", placeholder:auto, disabled:locked || !config.overrides.t3.as_os_str().is_empty(),
                    oninput:move |event|paths.write().t3=event.value().into()}
            }
            label {"Codex CLI · codex"
                input {id:"setup-codex",value:"{paths.read().codex.display()}", placeholder:auto, disabled:locked || !config.overrides.codex.as_os_str().is_empty(),
                    oninput:move |event|paths.write().codex=event.value().into()}
            }
        }
        if !saved && service!=Service::Owned {
            button {id:"setup-save", disabled:locked || paths.read().home.as_os_str().is_empty(),
                onclick:move |_|state.perform(revision,Action::Save(paths())),
                {tr("Create private profile and save paths","Crea profilo privato e salva percorsi")}
            }
        }
        if service==Service::CanStart {
            if !cfg!(target_os="linux") {
                p {{tr("The first start pins the selected Codex executable in the private T3 profile. Axiom checks existing machine policy and never installs it.", "Il primo avvio fissa l’eseguibile Codex scelto nel profilo T3 privato. Axiom controlla i criteri di sistema esistenti senza installarli.")}}
            }
            p {{tr("Start a local service on 127.0.0.1 with delegation and MCP disabled. It can access this machine and stays active when you close the window. No AI turn is requested.","Avvia un servizio locale su 127.0.0.1 con delega e MCP disabilitati. Può accedere al computer e resta attivo alla chiusura della finestra. Non viene richiesto alcun turno IA.")}}
            button { id:"setup-start", disabled:!can_start, onclick: move |_|state.perform(revision,Action::Start),
                {tr("Start dedicated T3 service","Avvia servizio T3 dedicato")}
            }
        }
        if service==Service::Owned {
            p {{tr("Finish active work first. Stopping this service cannot cancel submitted provider turns.","Completa prima le attività in corso. L’arresto del servizio non annulla i turni già inviati al fornitore.")}}
            button { id:"setup-stop", disabled:pending, onclick: move |_|state.perform(revision,Action::Stop),
                {tr("Stop dedicated T3 service","Arresta servizio T3 dedicato")}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_background::Error;

    #[test]
    fn explicit_refusal_is_distinct_from_a_missing_start_receipt() {
        assert_eq!(
            start_failure(Err(Error::Stale)),
            Some(StartFailure::Refused)
        );
        assert_eq!(
            start_failure(Err(Error::Paused)),
            Some(StartFailure::Refused)
        );
        assert_eq!(
            start_failure(Ok(Reply::Service(Err(ServiceFailure::Cli(
                DiscoveryError::Denied
            ))))),
            Some(StartFailure::Refused)
        );
        assert_eq!(
            start_failure(Ok(Reply::Service(Err(ServiceFailure::Cli(
                DiscoveryError::Missing
            ))))),
            Some(StartFailure::Unavailable(ServiceFailure::Cli(
                DiscoveryError::Missing
            )))
        );
        assert_eq!(
            start_failure(Err(Error::Uncertain)),
            Some(StartFailure::Unconfirmed)
        );
    }
}

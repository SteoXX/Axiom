//! Shared by the first empty Overview and Settings, including project Settings.
use crate::{discovery::Report, lifecycle, messages::Language};
use axiom_background::{
    setup::{Diagnostics, Service},
    workflows::{Command, Reply},
};
use axiom_engine::provider::{DiscoveryError, Readiness};
use dioxus::prelude::*;

#[derive(Clone, Copy, PartialEq, Debug)]
enum StartFailure {
    Refused,
    Unavailable(DiscoveryError),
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
        | Ok(Reply::Service(Err(DiscoveryError::Denied))) => Some(StartFailure::Refused),
        Ok(Reply::Service(Err(DiscoveryError::Timeout))) => Some(StartFailure::Unconfirmed),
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

pub(crate) fn title(language: Language) -> &'static str {
    language.translated("Setup and diagnostics", "Configurazione e diagnostica")
}

impl State {
    fn recheck(mut self) {
        self.report.clear();
        self.report.restart();
    }

    fn start(mut self) {
        if *self.starting.peek() {
            return;
        }
        self.starting.set(true);
        self.failed.set(None);
        crate::canvas::spawn_for_tool(self.starting, async move {
            let result = lifecycle::submit(Command::StartService).await;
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
                    } else {
                        p { {tr("You can save drafts and browse projects offline. Git enables local repository checks.","Puoi salvare bozze e consultare progetti offline. Git abilita le verifiche locali dei repository.")} }
                    }
                }
                section {class:"workspace-block",
                    h3 {"T3 Code" small {{tr("Optional","Facoltativo")}} }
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
                        } else if server==Readiness::NotReady && service!=Some(Service::CanStart) {
                            p {{msg.start_server}}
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
                } else if cfg!(target_os="linux") {
                    p {{tr("Planning, workers and review need a dedicated T3 server with a verified policy.","Pianificazione, esecutori e revisione richiedono un server T3 dedicato con criteri verificati.")}}
                } else {
                    p {{tr("The dedicated worker policy is supported only on Linux. Project agent starts are unavailable here.","I criteri degli esecutori dedicati sono supportati solo su Linux. Qui gli agenti di progetto non possono avviarsi.")}}
                }
                if service == Some(Service::Owned) {
                    p {{tr("Axiom owns this server. Stopping the engine also stops this server.","Axiom gestisce questo server. Arrestando il motore si arresta anche questo server.")}}
                }
                if (state.starting)() || service == Some(Service::Starting) {
                    p {role:"status",{tr("Starting the dedicated service…", "Avvio del servizio dedicato…")}}
                }
                if let Some(problem)=(state.failed)() {
                    p {role:"alert",class:"notice",
                        {match problem {
                            StartFailure::Refused => tr("Start refused. Check the engine state and dedicated profile.","Avvio negato. Verifica lo stato del motore e il profilo dedicato."),
                            StartFailure::Unavailable(DiscoveryError::Failed) => tr("Service unavailable. Check the dedicated profile and prerequisites below.","Servizio non disponibile. Verifica il profilo dedicato e i requisiti indicati sotto."),
                            StartFailure::Unavailable(cause) => language.error(cause),
                            StartFailure::Unconfirmed => tr("Start unconfirmed. Check the original server before trying again.","Avvio non confermato. Verifica il server originale prima di riprovare."),
                        }}
                    }
                }
                details { id:"setup-guide",
                    summary { {tr("Connect T3 Code", "Collega T3 Code")} }
                    p {{tr("Use the T3 Code 0.1.16 CLI on PATH or set AXIOM_T3_PATH to its absolute path. After environment changes, quit the engine from Settings and reopen Axiom.","Usa la CLI di T3 Code 0.1.16 nel PATH o imposta AXIOM_T3_PATH sul percorso assoluto. Dopo le modifiche all’ambiente, esci da Axiom da Impostazioni e riaprilo.")}}
                    p {{tr("Verify your subscription and models in T3 Code. Axiom cannot verify billing or quota here. Check linked targets in Linked environments. Axiom cannot dispatch to them or fall back locally.","Verifica abbonamento e modelli in T3 Code. Qui Axiom non può verificare fatturazione o quota. Controlla le destinazioni negli ambienti collegati. Axiom non può avviarvi attività né ripiegare sul computer locale.")}}
                    if cfg!(target_os="linux") {
                        p {{tr("For a new workspace, set T3CODE_HOME to a separate, empty, private absolute directory. Never switch profiles with existing work. Use Python 3.10+, Bubblewrap with temporary overlays, Codex CLI 0.178.0 with an existing ChatGPT sign-in and no system Codex policy.","Per una nuova area, imposta T3CODE_HOME su una directory separata, vuota e privata con percorso assoluto. Non cambiare profilo con lavori esistenti. Servono Python 3.10+, Bubblewrap con overlay temporanei, Codex CLI 0.178.0 con accesso ChatGPT già attivo e nessun criterio Codex di sistema.")}}
                        if service==Some(Service::NeedProfile) {
                            p {{tr("Quit Axiom from Settings. For a fresh profile, reopen from a terminal with this environment, then return here. Use the same path every time.","Esci da Axiom da Impostazioni. Per un nuovo profilo, riapri dal terminale con questo ambiente e torna qui. Usa sempre lo stesso percorso.")}}
                            code { r#"T3CODE_HOME="$HOME/.axiom-t3" axiom-desktop"# }
                        }
                        if service==Some(Service::CanStart) {
                            p {{tr("Start a local server on 127.0.0.1 with delegation and MCP disabled. It can access this machine. It stays running until the engine stops. No AI turn is requested.","Avvia un server locale su 127.0.0.1 con delega e MCP disabilitati. Può accedere al computer. Rimane attivo fino all’arresto del motore. Non viene richiesto alcun turno IA.")}}
                            button { id:"setup-start", disabled:!can_start, onclick: move |_|state.start(),
                                {tr("Start dedicated T3 service","Avvia servizio T3 dedicato")}
                            }
                        }
                    }
                }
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
            start_failure(Ok(Reply::Service(Err(DiscoveryError::Denied)))),
            Some(StartFailure::Refused)
        );
        assert_eq!(
            start_failure(Ok(Reply::Service(Err(DiscoveryError::Missing)))),
            Some(StartFailure::Unavailable(DiscoveryError::Missing))
        );
        assert_eq!(
            start_failure(Err(Error::Uncertain)),
            Some(StartFailure::Unconfirmed)
        );
    }
}

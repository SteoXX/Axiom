mod catalog;
mod delivery;
mod graph;
mod history;
mod implementation;
mod inbox;
pub(crate) mod pipeline;
mod planning;
mod workspace;

use axiom_engine::linked::{Access, Link, LinkError, Status};
use axiom_engine::provider::{DiscoveryError, Readiness, Support};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English,
    Italian,
}

pub struct Messages {
    pub code: &'static str,
    pub name: &'static str,
    pub projects: &'static str,
    pub checking: &'static str,
    pub fix_path: &'static str,
    pub setup: &'static str,
    pub start_server: &'static str,
    pub provider: &'static str,
    pub unavailable: &'static str,
    pub controls: &'static str,
    pub retry: &'static str,
    pub close: &'static str,
    pub linked: &'static str,
    pub links_help: &'static str,
    pub linked_dispatch: &'static str,
    pub check_links: &'static str,
    pub no_links: &'static str,
    pub select_link: &'static str,
    pub selected_link: &'static str,
    pub handoff: &'static str,
    pub link_denied: &'static str,
    pub link_missing: &'static str,
    pub link_unverified: &'static str,
    pub none: &'static str,
    pub link_settings: &'static str,
    pub local_project: &'static str,
    pub effort: &'static str,
    pub contacting: &'static str,
    pub send: &'static str,
    pub project_id: &'static str,
    pub access_warning: &'static str,
    pub start: &'static str,
    pub inspect: &'static str,
    pub request: &'static str,
    pub decision: &'static str,
    pub result: &'static str,
}

impl Language {
    pub fn from_locale(locale: Option<&str>) -> Self {
        match locale.and_then(|tag| tag.split('-').next()) {
            Some(code) if code.eq_ignore_ascii_case("it") => Self::Italian,
            _ => Self::English,
        }
    }

    pub fn other(self) -> Self {
        match self {
            Self::English => Self::Italian,
            Self::Italian => Self::English,
        }
    }

    pub fn translated(self, english: &'static str, italian: &'static str) -> &'static str {
        match self {
            Self::English => english,
            Self::Italian => italian,
        }
    }

    pub fn error(self, error: DiscoveryError) -> &'static str {
        match error {
            DiscoveryError::Denied => self.translated(
                "Permission denied. Check CLI permissions.",
                "Accesso negato. Verifica i permessi della CLI.",
            ),
            DiscoveryError::Missing => self.translated("CLI not found", "CLI non trovata"),
            DiscoveryError::InvalidPath => {
                self.translated("Invalid CLI path", "Percorso CLI non valido")
            }
            DiscoveryError::Timeout => {
                self.translated("Check timed out", "Tempo di verifica scaduto")
            }
            DiscoveryError::InvalidOutput => {
                self.translated("Unexpected CLI output", "Risposta CLI inattesa")
            }
            DiscoveryError::Failed | DiscoveryError::Launch => {
                self.translated("Cannot run the CLI", "Impossibile eseguire la CLI")
            }
        }
    }

    pub fn server(self, state: Readiness) -> &'static str {
        match state {
            Readiness::Ready => {
                self.translated("Local server reachable", "Server locale raggiungibile")
            }
            Readiness::NotReady => self.translated("Local server offline", "Server locale offline"),
            Readiness::Unverified => {
                self.translated("Local server unverified", "Server locale non verificato")
            }
        }
    }

    pub fn readiness(self, state: Readiness) -> &'static str {
        match state {
            Readiness::Ready => self.translated("Ready", "Disponibile"),
            Readiness::NotReady => self.translated("Unavailable", "Non disponibile"),
            Readiness::Unverified => self.translated("Unverified", "Non verificata"),
        }
    }

    pub fn support(self, state: Support) -> &'static str {
        match state {
            Support::Supported => self.translated("Supported", "Supportato"),
            Support::Unsupported => self.translated("Unsupported", "Non supportato"),
            Support::Unverified => self.translated("Unverified", "Non verificato"),
        }
    }

    pub fn messages(self) -> Messages {
        match self {
            Self::English => Messages {
                code: "en",
                name: "English",
                projects: "Projects",
                close: "Close Axiom",
                local_project: "Local project",
                linked: "Linked environments",
                links_help: "T3 Code checks its links when you request the list.",
                linked_dispatch: "Automatic dispatch is disabled. Axiom cannot guarantee a single child thread in T3 Code or resume tracking the original task after a disconnect.",
                check_links: "Check links",
                no_links: "No linked environments found.",
                select_link: "Select an environment by its T3 ID.",
                selected_link: "Selected environment",
                handoff: "In a T3 thread, verify this ID, the target project, permissions and billing before asking the agent to delegate there. Follow the child thread in T3.",
                link_denied: "Delegation unavailable. Check the link and its permissions in T3.",
                link_missing: "This ID is no longer listed.",
                link_unverified: "Link unverified",
                none: "None",
                link_settings: "In T3 Code, open Settings → Environments → Linked environments.",
                effort: "Medium effort",
                contacting: "Contacting T3…",
                send: "Send answer",
                project_id: "T3 project ID (UUID)",
                access_warning: "T3 may run with full access. Use only an isolated disposable project. Check Codex billing in T3.",
                start: "Start thread",
                inspect: "Check thread",
                request: "Request",
                decision: "Clarification",
                result: "Result",

                checking: "Checking local installation…",
                fix_path: "Set AXIOM_T3_PATH to the absolute path of the t3 command or remove it to search PATH, then restart Axiom.",
                setup: "In T3 Code, add the t3 command to PATH under Settings → About, then restart Axiom.",
                start_server: "Open T3 Code on this computer and check again.",
                provider: "Provider readiness",
                unavailable: "This adapter cannot stop or resume threads, report usage or run on a linked machine.",
                controls: "CLI commands with JSON output",
                retry: "Check again",
            },
            Self::Italian => Messages {
                code: "it",
                name: "Italiano",
                projects: "Progetti",
                close: "Chiudi Axiom",
                local_project: "Progetto locale",
                linked: "Ambienti collegati",
                links_help: "T3 Code verifica i collegamenti quando richiedi l’elenco.",
                linked_dispatch: "Avvio automatico disabilitato. Axiom non può garantire un unico thread figlio in T3 Code né riprendere il monitoraggio dell’attività originale dopo una disconnessione.",
                check_links: "Verifica collegamenti",
                no_links: "Nessun ambiente collegato trovato.",
                select_link: "Seleziona un ambiente tramite il suo ID T3.",
                selected_link: "Ambiente selezionato",
                handoff: "In un thread T3 verifica questo ID, il progetto di destinazione, i permessi e i costi prima di chiedere all’agente di delegare lì. Segui il thread figlio in T3.",
                link_denied: "Delega non disponibile. Verifica il collegamento e i permessi in T3.",
                link_missing: "Questo ID non è più in elenco.",
                link_unverified: "Collegamento non verificato",
                none: "Nessuno",
                link_settings: "In T3 Code apri Impostazioni → Ambienti → Ambienti collegati.",
                effort: "Impegno medio",
                contacting: "Connessione a T3…",
                send: "Invia risposta",
                project_id: "ID progetto T3 (UUID)",
                access_warning: "T3 può avere accesso completo. Usa solo un progetto di prova isolato. Verifica i costi di Codex in T3.",
                start: "Avvia thread",
                inspect: "Verifica thread",
                request: "Richiesta",
                decision: "Chiarimento",
                result: "Risultato",

                checking: "Verifica dell’installazione locale…",
                fix_path: "Imposta AXIOM_T3_PATH sul percorso assoluto del comando t3 o rimuovilo per cercare nel PATH, poi riavvia Axiom.",
                setup: "In T3 Code, aggiungi il comando t3 al PATH da Impostazioni → Informazioni, poi riavvia Axiom.",
                start_server: "Apri T3 Code su questo computer e ripeti la verifica.",
                provider: "Disponibilità del provider",
                unavailable: "Questo adattatore non può fermare o riprendere i thread, mostrare i consumi o eseguire attività su un computer collegato.",
                controls: "Comandi CLI con output JSON",
                retry: "Verifica di nuovo",
            },
        }
    }
}

impl Language {
    pub fn phase(self, phase: axiom_engine::clarification::Phase) -> &'static str {
        use axiom_engine::clarification::Phase::*;
        match phase {
            Rejected => self.translated(
                "Launch rejected. Check model access.",
                "Avvio rifiutato. Verifica l’accesso al modello.",
            ),
            InvalidReply => self.translated(
                "Turn completed with an invalid reply. Review it in T3.",
                "Turno concluso con risposta non valida. Controllala in T3.",
            ),
            Launching => self.translated("Launch unconfirmed", "Avvio da confermare"),
            Asking => self.translated("Preparing a question", "Preparazione della domanda"),
            Waiting => self.translated("Waiting for your answer", "In attesa della tua risposta"),
            Sending => self.translated("Answer unconfirmed", "Invio da confermare"),
            Finishing => self.translated("Processing your answer", "Elaborazione della risposta"),
            Completed => self.translated("Completed", "Completato"),
            Failed => self.translated(
                "Run failed. Check Codex in T3.",
                "Esecuzione non riuscita. Verifica Codex in T3.",
            ),
            Interrupted => self.translated("Interrupted", "Interrotto"),
        }
    }

    pub fn problem(self, error: axiom_engine::clarification::Error) -> &'static str {
        use axiom_engine::clarification::Error::*;
        match error {
            Limit => self.translated(
                "Agent limit reached. Wait for active work to finish before starting another turn.",
                "Limite di agenti raggiunto. Attendi la conclusione delle attività prima di avviare un altro turno.",
            ),
            Storage => self.translated(
                "Cannot read or save local state. Check storage and restart.",
                "Impossibile leggere o salvare i dati locali. Verifica lo spazio e riavvia.",
            ),
            NewerSchema => self.translated(
                "This profile requires a newer Axiom.",
                "Questo profilo richiede una versione più recente di Axiom.",
            ),
            InvalidInput => self.translated(
                "Check the project ID and text.",
                "Controlla l’ID progetto e il testo.",
            ),
            Stale => self.translated(
                "The thread changed. Check it again.",
                "Il thread è cambiato. Verificalo di nuovo.",
            ),
            Denied => self.error(DiscoveryError::Denied),
            ModelUnavailable => self.translated("The selected model is unavailable. Check Codex models in T3.", "Modello non disponibile. Controlla i modelli Codex in T3."),
            HistoryTooLarge => self.translated("Cannot read the project history. Check the original thread in T3.", "Impossibile leggere la cronologia del progetto. Controlla il thread originale in T3."),
            ProjectAmbiguous => self.translated("Cannot verify the project ID. Use a T3 launcher outside registered projects.", "Impossibile verificare l’ID progetto. Usa un eseguibile T3 esterno ai progetti registrati."),
            Unavailable => self.translated(
                "Check local T3 0.1.16 and Codex availability.",
                "Verifica la disponibilità di T3 locale 0.1.16 e Codex.",
            ),
            Missing => self.translated(
                "Project or thread missing. Check the original T3 profile.",
                "Progetto o thread assente. Verifica il profilo T3 originale.",
            ),
            Timeout => self.translated(
                "Timed out. Check the original thread.",
                "Tempo scaduto. Verifica il thread originale.",
            ),
            Uncertain => self.translated(
                "Outcome unknown. Check the original thread.",
                "Esito incerto. Verifica il thread originale.",
            ),
            NativeRequest => self.translated(
                "Handle pending work in T3, then check again.",
                "Gestisci le attività in sospeso in T3, poi verifica di nuovo.",
            ),
            Unexpected => self.translated(
                "Unexpected response. Inspect the thread in T3.",
                "Risposta inattesa. Controlla il thread in T3.",
            ),
        }
    }
}

impl Language {
    pub fn link_error(self, error: LinkError) -> &'static str {
        match error {
            LinkError::Discovery(DiscoveryError::Denied) => self.translated(
                "Permission denied. Check CLI and T3 access.",
                "Accesso negato. Verifica i permessi della CLI e di T3.",
            ),
            LinkError::Discovery(DiscoveryError::Failed) => self.translated(
                "T3 link check failed.",
                "Verifica dei collegamenti T3 non riuscita.",
            ),
            LinkError::Discovery(error) => self.error(error),
            LinkError::Unsupported => self.translated(
                "Requires T3 Code 0.1.16 with JSON link listing.",
                "È richiesto T3 Code 0.1.16 con elenco dei collegamenti in JSON.",
            ),
            LinkError::Unverified => self.translated(
                "Could not verify JSON link listing in T3.",
                "Impossibile verificare il supporto per l’elenco dei collegamenti T3 in JSON.",
            ),
            LinkError::ServerOffline => self.messages().start_server,
            LinkError::ServerUnverified => self.server(Readiness::Unverified),
        }
    }

    pub fn link_summary(self, link: Link) -> String {
        let status = match link.status {
            Status::Reachable => self.translated("Reachable", "Raggiungibile"),
            Status::Unreachable => self.translated("Unreachable", "Non raggiungibile"),
            Status::Expired => self.translated("Expired", "Scaduto"),
        };
        let access = match link.access {
            Access::ReadOnly => self.translated("Read only", "Sola lettura"),
            Access::ApprovalRequired => {
                self.translated("Approval required", "Approvazione richiesta")
            }
            Access::AutoAcceptEdits => {
                self.translated("Auto-accept edits", "Modifiche accettate automaticamente")
            }
            Access::Auto => self.translated("Auto", "Automatico"),
            Access::FullAccess => self.translated("Full access", "Accesso completo"),
        };
        format!("{status} · {access}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_confirmed_offline_links_suggest_starting_t3_in_both_languages() {
        let errors = [
            LinkError::ServerOffline,
            LinkError::ServerUnverified,
            LinkError::Unsupported,
            LinkError::Unverified,
            LinkError::Discovery(DiscoveryError::Failed),
            LinkError::Discovery(DiscoveryError::Denied),
            LinkError::Discovery(DiscoveryError::Timeout),
            LinkError::Discovery(DiscoveryError::InvalidOutput),
        ];
        for language in [Language::English, Language::Italian] {
            let messages = errors.map(|error| language.link_error(error));
            assert_eq!(messages[0], language.messages().start_server);
            assert_eq!(
                messages
                    .iter()
                    .collect::<std::collections::HashSet<_>>()
                    .len(),
                errors.len()
            );
            for error in errors {
                assert_ne!(
                    language.link_error(error),
                    language.other().link_error(error)
                );
            }
        }
    }

    #[test]
    fn recognizes_italian_and_falls_back_to_english() {
        for locale in ["it", "it-IT", "IT-CH"] {
            assert_eq!(Language::from_locale(Some(locale)), Language::Italian);
        }
        for locale in [None, Some(""), Some("en-US"), Some("itx"), Some("fr")] {
            assert_eq!(Language::from_locale(locale), Language::English);
        }
    }
}

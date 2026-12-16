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
    pub empty: &'static str,
    pub checking: &'static str,
    pub fix_path: &'static str,
    pub setup: &'static str,
    pub start_server: &'static str,
    pub provider: &'static str,
    pub unavailable: &'static str,
    pub controls: &'static str,
    pub retry: &'static str,
    pub close: &'static str,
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

    fn translated(self, english: &'static str, italian: &'static str) -> &'static str {
        match self {
            Self::English => english,
            Self::Italian => italian,
        }
    }

    pub fn error(self, error: DiscoveryError) -> &'static str {
        match error {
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
                empty: "No projects yet",
                close: "Close Axiom",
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
                empty: "Nessun progetto",
                close: "Chiudi Axiom",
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

#[cfg(test)]
mod tests {
    use super::Language;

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

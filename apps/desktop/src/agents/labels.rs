use super::*;

impl Language {
    pub(super) fn agent_role(self, role: Role) -> (&'static str, &'static str) {
        use Role::*;
        match (self, role) {
            (Self::English, Orchestrator) => (
                "Orchestrator",
                "Proposed decomposition, coordination rationale and escalation",
            ),
            (Self::English, ProductAnalyst) => (
                "Product Analyst",
                "Criteria, ambiguities and product decisions",
            ),
            (Self::English, Architect) => {
                ("Architect", "Contracts, dependencies and design tradeoffs")
            }
            (Self::English, Researcher) => (
                "Researcher",
                "Relevant repository context and source references",
            ),
            (Self::English, Developer) => ("Developer", "Scoped implementation and tests"),
            (Self::English, FrontendDeveloper) => {
                ("Frontend Developer", "UI changes and interaction evidence")
            }
            (Self::English, BackendDeveloper) => (
                "Backend Developer",
                "Domain and API changes with integration tests",
            ),
            (Self::English, UiUxDesigner) => (
                "UI/UX Designer",
                "Comparable layouts, states and design decisions",
            ),
            (Self::English, QaEngineer) => (
                "QA Engineer",
                "Reproduction, acceptance scenarios and evidence",
            ),
            (Self::English, CodeReviewer) => (
                "Code Reviewer",
                "Independent findings against a fixed candidate",
            ),
            (Self::English, Integrator) => (
                "Integrator",
                "Combined revision, conflicts and integration report",
            ),
            (Self::English, ReleaseManager) => {
                ("Release Manager", "Packaging and delivery proposal")
            }
            (Self::Italian, Orchestrator) => (
                "Orchestratore",
                "Suddivisione del lavoro, coordinamento e richieste di intervento",
            ),
            (Self::Italian, ProductAnalyst) => (
                "Analista di prodotto",
                "Criteri, ambiguità e decisioni di prodotto",
            ),
            (Self::Italian, Architect) => {
                ("Architetto", "Contratti, dipendenze e scelte progettuali")
            }
            (Self::Italian, Researcher) => (
                "Ricercatore",
                "Contesto del repository e riferimenti alle fonti",
            ),
            (Self::Italian, Developer) => (
                "Sviluppatore",
                "Implementazione e test nell’ambito assegnato",
            ),
            (Self::Italian, FrontendDeveloper) => (
                "Sviluppatore frontend",
                "Modifiche all’interfaccia e prove di interazione",
            ),
            (Self::Italian, BackendDeveloper) => (
                "Sviluppatore backend",
                "Modifiche al dominio e alle API con test di integrazione",
            ),
            (Self::Italian, UiUxDesigner) => (
                "Designer UI/UX",
                "Confronto di layout, stati e decisioni di design",
            ),
            (Self::Italian, QaEngineer) => (
                "Analista QA",
                "Riproduzione dei problemi, scenari di accettazione e prove",
            ),
            (Self::Italian, CodeReviewer) => (
                "Revisore del codice",
                "Verifica indipendente di una revisione specifica",
            ),
            (Self::Italian, Integrator) => (
                "Integratore",
                "Revisione combinata, conflitti e rapporto di integrazione",
            ),
            (Self::Italian, ReleaseManager) => (
                "Responsabile rilascio",
                "Preparazione dei pacchetti e proposta di consegna",
            ),
        }
    }

    pub(super) fn agent_name(self, profile: &Profile) -> String {
        if profile.builtin {
            self.agent_role(profile.role).0.into()
        } else {
            profile.definition.name.clone()
        }
    }

    pub(super) fn slot(self, slot: Slot) -> &'static str {
        match slot {
            Slot::Planner => self.translated("Planning", "Pianificazione"),
            Slot::Worker => self.translated("Implementation & fixes", "Sviluppo e correzioni"),
            Slot::Reviewer => self.translated("Independent review", "Revisione indipendente"),
        }
    }

    pub(super) fn tool(self, tool: Tool) -> &'static str {
        match tool {
            Tool::Read => self.translated("Read", "Lettura"),
            Tool::Write => self.translated("Write", "Scrittura"),
            Tool::Shell => "Shell",
            Tool::Network => self.translated("Network", "Rete"),
        }
    }

    pub(super) fn agent_error(self, error: Error) -> &'static str {
        match error {
            Error::Stale=>self.translated("Another window saved a newer revision. Copy your edits before refreshing.","Un’altra finestra ha salvato una nuova revisione. Copia le modifiche prima di aggiornare."),
            Error::Missing=>self.translated("The project or profile is no longer available.","Il progetto o il profilo non è più disponibile."),
            Error::Storage=>self.translated("Cannot confirm this revision. Refresh before trying again.","Impossibile confermare la revisione. Aggiorna prima di riprovare."),
            Error::Invalid=>self.translated("Check required fields, model choices, lengths and duplicate entries.","Controlla i campi obbligatori, i modelli, le lunghezze e le voci duplicate."),
            Error::Builtin=>self.translated("Duplicate this built-in profile to edit it.","Duplica il profilo predefinito per modificarlo."),
            Error::Unsupported=>self.translated("The current T3 adapter cannot enforce these settings. Launch is blocked.","L’adattatore T3 attuale non può applicare queste impostazioni. Avvio bloccato."),
            Error::Depth=>self.translated("Delegation depth reached.","Limite di delega raggiunto."),
            Error::Budget=>self.translated("No launches left.","Avvii esauriti."),
        }
    }
}

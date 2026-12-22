use super::Language;
use axiom_engine::{
    decisions::Autonomy,
    history::{Error, Status, Workflow},
    settings::{Flag, Invalid, Limit, Scope, Source},
};

#[derive(Clone, Copy)]
pub(crate) struct HistoryMessages {
    pub history: &'static str,
    pub settings: &'static str,
    pub preview: &'static str,
    pub automation: &'static str,
    pub empty: &'static str,
    pub no_match: &'static str,
    pub filter: &'static str,
    pub workflow: &'static str,
    pub status: &'static str,
    pub all: &'static str,
    pub policy: &'static str,
    pub legacy: &'static str,
    pub autonomy: &'static str,
    pub inherit: &'static str,
    pub inherited: &'static str,
    pub unset: &'static str,
    pub reset: &'static str,
    pub saved: &'static str,
    pub invalid: &'static str,
    pub capped: &'static str,
    pub zero_repairs: &'static str,
    pub zero_attempts: &'static str,
    pub guardrails: &'static str,
    pub evidence: &'static str,
    pub passed: &'static str,
    pub unverified: &'static str,
    pub request: &'static str,
    pub run: &'static str,
    pub details: &'static str,
    pub unsaved: &'static str,
}

impl Language {
    pub(crate) fn history(self) -> HistoryMessages {
        HistoryMessages {
            history: self.translated("History", "Cronologia"),
            settings: self.translated("Settings", "Impostazioni"),
            preview: self.translated("Next run · Preview", "Prossima esecuzione · Anteprima"),
            automation: self.translated("Automation & Quality", "Automazione e qualità"),
            empty: self.translated("No requests recorded for this project.", "Nessuna richiesta registrata per il progetto."),
            no_match: self.translated("No runs match these filters.", "Nessuna esecuzione corrisponde ai filtri."),
            filter: self.translated("Save filters", "Salva filtri"),
            workflow: self.translated("Workflow", "Flusso"),
            status: self.translated("Status", "Stato"),
            all: self.translated("All", "Tutti"),
            policy: self.translated("Settings revision", "Revisione impostazioni"),
            legacy: self.translated("This run predates recorded settings.", "Questa esecuzione precede il salvataggio delle impostazioni."),
            autonomy: self.translated("Autonomy", "Autonomia"),
            inherit: self.translated("Inherit", "Eredita"),
            inherited: self.translated("Inherited", "Ereditato"),
            unset: self.translated("No ceiling", "Nessun limite"),
            reset: self.translated("Clear overrides", "Rimuovi eccezioni"),
            saved: self.translated("Saved", "Salvato"),
            invalid: self.translated("Use whole numbers from 0 to 65535 (65534 for AI limits).", "Usa numeri interi da 0 a 65535 (65534 per i limiti IA)."),
            capped: self.translated("Limited to", "Limite applicato"),
            zero_repairs: self.translated("Automatic repair cycles are disabled. The initial review is still available.", "I cicli automatici di correzione sono disattivati. La revisione iniziale resta disponibile."),
            zero_attempts: self.translated("No automatic retries or fixes. The first task attempt is still available.", "Nessun nuovo tentativo o correzione automatica. Il primo tentativo dell’attività resta disponibile."),
            guardrails: self.translated("Application policy · Paid fallback is off. Publishing requires an authorized destination. Saving settings starts no work.", "Regole applicative · Il passaggio a servizi a pagamento è disattivato. La pubblicazione richiede una destinazione autorizzata. Salvare non avvia attività."),
            evidence: self.translated("Recorded evidence", "Verifiche registrate"),
            passed: self.translated("Passed at this revision", "Superata su questa revisione"),
            unverified: self.translated("No valid pass at this revision", "Nessuna verifica valida su questa revisione"),
            request: self.translated("Request", "Richiesta"),
            run: self.translated("Run", "Esecuzione"),
            details: self.translated("Run details", "Dettagli esecuzione"),
            unsaved: self.translated("Unsaved changes", "Modifiche non salvate"),
        }
    }

    pub(crate) fn history_error(self, error: Error) -> &'static str {
        match error {
            Error::Stale => self.translated(
                "Settings changed. Refresh and reapply your changes.",
                "Le impostazioni sono cambiate. Aggiorna e riapplica le modifiche.",
            ),
            Error::Unconfirmed => self.lifecycle().uncertain,
            Error::Missing => self.translated(
                "Project unavailable or archived.",
                "Progetto non disponibile o archiviato.",
            ),
            Error::Storage => self.translated(
                "Cannot read or save this profile.",
                "Impossibile leggere o salvare il profilo.",
            ),
            Error::NewerSchema => self.translated(
                "Update Axiom to open this profile.",
                "Aggiorna Axiom per aprire il profilo.",
            ),
            Error::Invalid(Invalid::ZeroConcurrency) => self.translated(
                "Concurrency must be at least one.",
                "La concorrenza deve essere almeno uno.",
            ),
            Error::Invalid(Invalid::InvalidScope) => self.translated(
                "Only numeric limits can have ceilings.",
                "I limiti massimi si applicano solo ai valori numerici.",
            ),
        }
    }

    pub(crate) fn workflow(self, workflow: Workflow) -> &'static str {
        match workflow {
            Workflow::Clarification => self.translated("Clarification", "Chiarimento"),
            Workflow::Implementation => self.translated("Implementation", "Implementazione"),
            Workflow::Planning => self.translated("Planning", "Pianificazione"),
        }
    }

    pub(crate) fn run_status(self, status: Status) -> &'static str {
        match status {
            Status::Active => self.translated("Active", "In corso"),
            Status::Waiting => self.translated("Waiting", "In attesa"),
            Status::Finished => self.translated("Finished", "Conclusa"),
            Status::Failed => self.translated("Failed or interrupted", "Non riuscita o interrotta"),
        }
    }

    pub(crate) fn scope(self, scope: Scope) -> &'static str {
        match scope {
            Scope::User => self.translated("User", "Utente"),
            Scope::Project => self.translated("Project", "Progetto"),
            Scope::NextRun => self.translated("Next run", "Prossima esecuzione"),
            Scope::Ceilings => self.translated("Hard ceilings", "Limiti massimi"),
        }
    }

    pub(crate) fn scope_hint(self, scope: Scope) -> &'static str {
        match scope {
            Scope::User => self.translated("Defaults for every project in this profile.", "Valori predefiniti per tutti i progetti del profilo."),
            Scope::Project => self.translated("Overrides for this project only. Automatic merge requires project opt-in.", "Eccezioni per questo progetto. L’unione automatica richiede il consenso del progetto."),
            Scope::NextRun => self.translated("Applies once to the next new run for this project, including planning or clarification.", "Vale una volta per la prossima esecuzione del progetto, inclusi pianificazione o chiarimento."),
            Scope::Ceilings => self.translated("Maximums across all projects. The default global ceiling is five agents. Zero disables retries or repairs.", "Valori massimi per tutti i progetti. Il limite globale predefinito è cinque agenti. Zero disattiva nuovi tentativi o correzioni."),
        }
    }

    pub(crate) fn source(self, source: Source) -> &'static str {
        match source {
            Source::BuiltIn => self.translated("Built-in", "Predefinito"),
            Source::User => self.scope(Scope::User),
            Source::Project => self.scope(Scope::Project),
            Source::Run => self.history().run,
            Source::Ceiling => self.translated("Hard ceiling", "Limite massimo"),
            Source::GlobalAgents => self.translated("Global concurrency", "Concorrenza globale"),
            Source::ProjectOptIn => {
                self.translated("Project opt-in required", "Serve il consenso del progetto")
            }
        }
    }

    pub(crate) fn limit_value(self, key: Limit, value: u16) -> String {
        if Limit::AI.contains(&key) && key.ai_value(value).is_none() {
            self.translated("Unset", "Non impostato").to_owned()
        } else {
            value.to_string()
        }
    }

    pub(crate) fn limit(self, limit: Limit) -> &'static str {
        match limit {
            Limit::GlobalAgents => {
                self.translated("Concurrent agents globally", "Agenti simultanei globali")
            }
            Limit::ProjectAgents => self.translated(
                "Concurrent agents per project",
                "Agenti simultanei per progetto",
            ),
            Limit::RepairCycles => {
                self.translated("Review and fix cycles", "Cicli di revisione e correzione")
            }
            Limit::Attempts => self.translated(
                "Consecutive attempts per problem",
                "Tentativi consecutivi per problema",
            ),
            Limit::AiStarts => self.translated("AI starts per run", "Avvii IA per esecuzione"),
            Limit::PlanningStarts => self.translated("Planning starts", "Avvii di pianificazione"),
            Limit::WorkerStarts => {
                self.translated("Implementation starts", "Avvii di implementazione")
            }
            Limit::RepairStarts => self.translated("Correction starts", "Avvii di correzione"),
            Limit::ReviewStarts => self.translated("Review starts", "Avvii di revisione"),
            Limit::ClarificationStarts => {
                self.translated("Clarification turns", "Turni di chiarimento")
            }
            Limit::AiMinutes => self.translated(
                "Start window (minutes from run creation)",
                "Finestra di avvio (minuti dalla creazione)",
            ),
            Limit::PromptKiB => self.translated(
                "Axiom prompt per turn (KiB)",
                "Prompt Axiom per turno (KiB)",
            ),
            Limit::TokenWarningK => {
                self.translated("Token alert (thousands)", "Avviso token (migliaia)")
            }
            Limit::Depth => self.translated("Delegation depth", "Profondità di delega"),
        }
    }

    pub(crate) fn flag(self, flag: Flag) -> &'static str {
        match flag {
            Flag::IndependentReview => self.translated(
                "Independent review of important changes",
                "Revisione indipendente delle modifiche importanti",
            ),
            Flag::CosmeticFixes => self.translated(
                "Automatic cosmetic fixes",
                "Correzioni estetiche automatiche",
            ),
            Flag::AutomaticMerge => self.translated("Automatic merge", "Unione automatica"),
            Flag::ConfirmEveryPlan => {
                self.translated("Always confirm plans", "Conferma sempre i piani")
            }
            Flag::RetainFailed => {
                self.translated("Retain failed worktrees", "Conserva worktree non riusciti")
            }
            Flag::RequireTokenAccounting => {
                self.translated("Require token accounting", "Richiedi conteggio token")
            }
            Flag::WaitForQuota => {
                self.translated("Wait for quota reset", "Attendi il rinnovo della quota")
            }
        }
    }

    pub(crate) fn enabled(self, value: bool) -> &'static str {
        if value {
            self.translated("On", "Sì")
        } else {
            self.translated("Off", "No")
        }
    }

    pub(crate) fn autonomy(self, mode: Autonomy) -> &'static str {
        match mode {
            Autonomy::Assisted => self.translated("Assisted", "Assistita"),
            Autonomy::Supervised => self.translated("Supervised", "Supervisionata"),
            Autonomy::Autonomous => self.translated("Autonomous", "Autonoma"),
            Autonomy::FullAutonomous => {
                self.translated("Full Autonomous", "Completamente autonoma")
            }
        }
    }
}

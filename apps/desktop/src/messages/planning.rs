use super::Language;
use axiom_engine::planning::{
    Error, Invalid, Model,
    review::{Disposition, Impact},
};

#[derive(Clone, Copy)]
pub(crate) struct PlanLabels {
    pub generate: &'static str,
    pub reopen: &'static str,
    pub outdated: &'static str,
    pub model: &'static str,
    pub billing: &'static str,
    pub grants: &'static str,
    pub scope_hint: &'static str,
    pub impact: &'static str,
    pub missing: &'static str,
    pub consent: &'static str,
    pub review: &'static str,
    pub approve: &'static str,
    pub decline: &'static str,
    pub inspect: &'static str,
    pub resume: &'static str,
    pub simple: &'static str,
    pub no_execution: &'static str,
    pub save: &'static str,
    pub change: &'static str,
    pub ask: &'static str,
    pub reason: &'static str,
    pub title: &'static str,
    pub objective: &'static str,
    pub waiting: &'static str,
    pub malformed: &'static str,
    pub failed: &'static str,
    pub legacy: &'static str,
    pub observed: &'static str,
    pub accepted: &'static str,
    pub pending: &'static str,
    pub policy: &'static str,
    pub projected: &'static str,
    pub changed: &'static str,
}

impl Language {
    pub(crate) fn plan(self) -> PlanLabels {
        let tr = |en, it| self.translated(en, it);
        PlanLabels {
            reopen: tr("Reopen last planning run", "Riapri l’ultima pianificazione"),
            outdated: tr(
                "This plan is read-only. The project or its registered permissions changed. Prior approvals cannot authorize work.",
                "Piano in sola lettura. Il progetto o i permessi registrati sono cambiati. Le approvazioni precedenti non autorizzano il lavoro.",
            ),
            generate: tr("Generate plan", "Genera piano"),
            model: tr("Planning model", "Modello di pianificazione"),
            billing: tr(
                "Billing unverified · Cost and remaining quota unavailable",
                "Fatturazione non verificata · Costo e quota residua non disponibili",
            ),
            grants: tr("Proposed permissions", "Permessi proposti"),
            scope_hint: tr(
                "One relative path per line for each selected repository. Use . for the entire repository. Leave write access empty for read-only work.",
                "Un percorso relativo per riga per ogni repository selezionato. Usa . per l’intero repository. Lascia vuota la scrittura per consentire solo la lettura.",
            ),
            impact: tr("Which changes apply?", "Quali modifiche sono previste?"),
            missing: tr(
                "Set the local T3 project ID in Projects and select only local repositories.",
                "Imposta l’ID progetto T3 locale in Progetti e seleziona solo repository locali.",
            ),
            consent: tr(
                "I checked this T3 project. I authorize one planning turn on my existing Codex account with no paid fallback. T3 may run with full access.",
                "Ho verificato il progetto T3. Autorizzo un turno di pianificazione con il mio account Codex esistente, senza alternative a pagamento. T3 può avere accesso completo.",
            ),
            review: tr("Plan review", "Revisione del piano"),
            approve: tr("Approve plan", "Approva piano"),
            decline: tr("Decline", "Rifiuta"),
            inspect: tr("Check original thread", "Controlla thread originale"),
            resume: tr("Update plan with answer", "Aggiorna piano con risposta"),
            simple: tr(
                "Simple · One repository, no consequential changes identified",
                "Semplice · Un repository, nessuna modifica rilevante individuata",
            ),
            no_execution: tr(
                "Planning only. Approval starts no worker or check.",
                "Solo pianificazione. L’approvazione non avvia agenti o verifiche.",
            ),
            save: tr("Save revision", "Salva revisione"),
            change: tr("Edit task", "Modifica attività"),
            ask: tr("Ask in Inbox", "Chiedi in Posta in arrivo"),
            reason: tr("Why this blocks the task", "Perché blocca l’attività"),
            title: tr("Title", "Titolo"),
            objective: tr("Objective", "Obiettivo"),
            waiting: tr(
                "Waiting for the original planning turn. Check again to load its result.",
                "In attesa del turno di pianificazione originale. Ricontrolla per caricare il risultato.",
            ),
            malformed: tr(
                "The reply does not match the planning format.",
                "La risposta non rispetta il formato del piano.",
            ),
            failed: tr(
                "The planning turn stopped. Inspect the original thread in T3.",
                "Il turno di pianificazione si è interrotto. Verifica il thread originale in T3.",
            ),
            legacy: tr(
                "This earlier run has no catalog permissions for review or continuation. Start a new request.",
                "Questa esecuzione non ha permessi di catalogo per la revisione o la continuazione. Crea una nuova richiesta.",
            ),
            observed: tr("Saved answer", "Risposta salvata"),
            accepted: tr("Task approved in", "Attività approvata in"),
            pending: tr("Task needs approval", "Attività da approvare"),
            policy: tr("Confirmation policy", "Regola di conferma"),
            projected: tr("Projected route", "Percorso previsto"),
            changed: tr(
                "Saving requires new approval for this task and all dependent tasks.",
                "Il salvataggio richiede una nuova approvazione per questa attività e per quelle dipendenti.",
            ),
        }
    }

    pub(crate) fn model(self, model: Model) -> &'static str {
        match model {
            Model::SolMedium => self.translated("gpt-6.2-sol · Medium", "gpt-6.2-sol · Medio"),
            Model::SolHigh => self.translated("gpt-6.2-sol · High", "gpt-6.2-sol · Alto"),
            Model::TerraHigh => self.translated("gpt-6.1-terra · High", "gpt-6.1-terra · Alto"),
            Model::AstraHigh => self.translated("gpt-6.3-astra · High", "gpt-6.3-astra · Alto"),
        }
    }

    pub(crate) fn impact(self, impact: Impact) -> &'static str {
        match impact {
            Impact::NewProduct => self.translated("New product", "Nuovo prodotto"),
            Impact::MultipleRepositories => {
                self.translated("Multiple repositories", "Più repository")
            }
            Impact::SharedContract => self.translated(
                "Shared contract affecting consumers",
                "Contratto condiviso con impatto sui componenti collegati",
            ),
            Impact::ConsequentialData => {
                self.translated("Consequential data changes", "Modifiche rilevanti ai dati")
            }
        }
    }

    pub(crate) fn disposition(self, status: Disposition) -> &'static str {
        match status {
            Disposition::Approved => self.translated("Approved", "Approvato"),
            Disposition::Automatic => self.translated("Accepted by policy", "Accettato per regola"),
            Disposition::Awaiting => self.translated("Approval required", "Approvazione richiesta"),
            Disposition::Declined => self.translated("Declined", "Rifiutato"),
        }
    }

    pub(crate) fn plan_error(self, e: &Error) -> &'static str {
        let tr = |a, b| self.translated(a, b);
        match e {
            Error::Stale => tr(
                "The plan, catalog or settings changed. Reload before continuing.",
                "Il piano, il catalogo o le impostazioni sono cambiati. Ricarica prima di continuare.",
            ),
            Error::Limit => tr(
                "Agent limit reached. Wait for an active turn to finish.",
                "Limite agenti raggiunto. Attendi la fine di un turno attivo.",
            ),
            Error::Provider(axiom_engine::clarification::Error::InvalidInput) => tr(
                "Shorten the request and context to fit the planning turn.",
                "Riduci la richiesta e il contesto per il turno di pianificazione.",
            ),
            Error::Provider(e) => self.problem(*e),
            Error::Storage => self.problem(axiom_engine::clarification::Error::Storage),
            Error::Invalid(i) => match i {
                Invalid::Cycle => tr(
                    "These dependencies create a cycle.",
                    "Queste dipendenze creano un ciclo.",
                ),
                Invalid::Dependency(_) => tr(
                    "Check missing or repeated prerequisites.",
                    "Controlla i prerequisiti mancanti o ripetuti.",
                ),
                Invalid::MissingJoin => tr(
                    "All tasks must lead to one final result.",
                    "Tutte le attività devono portare a un risultato finale.",
                ),
                Invalid::ConflictingScopes(..) => tr(
                    "Order tasks with overlapping writes.",
                    "Ordina le attività con scritture sovrapposte.",
                ),
                Invalid::Scope(_) | Invalid::Capability(_) | Invalid::Contradiction(_) => tr(
                    "Check read and write paths against the allowed scope and role.",
                    "Controlla i percorsi di lettura e scrittura rispetto ai permessi e al ruolo.",
                ),
                Invalid::ForeignProject | Invalid::UnsupportedTarget => self.plan().missing,
                Invalid::Repository(_) => tr(
                    "Check the registered checkout and commands.",
                    "Controlla la copia locale registrata e i comandi.",
                ),
                Invalid::WorkerContext(_) => tr(
                    "The worker brief is too large. Shorten the objective, paths or instructions, or split the task. Approval is blocked.",
                    "Le istruzioni per il worker sono troppo lunghe. Riduci obiettivo, percorsi o istruzioni oppure suddividi l’attività. Approvazione bloccata.",
                ),
                Invalid::Check(_) | Invalid::UncoveredCriterion(_) => tr(
                    "Every task and criterion needs an allowed check.",
                    "Ogni attività e criterio richiede una verifica autorizzata.",
                ),
                _ => tr(
                    "Check required fields and task IDs. Each text field allows up to 4,096 bytes.",
                    "Controlla campi obbligatori e ID attività. Ogni testo ammette fino a 4.096 byte.",
                ),
            },
        }
    }
}

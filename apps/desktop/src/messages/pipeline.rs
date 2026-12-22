use super::Language;
use axiom_engine::scheduler::{Blocked, TaskState};

pub(crate) fn label(l: Language, state: TaskState) -> &'static str {
    let tr = |en, it| l.translated(en, it);
    match state {
        TaskState::Queued(None) => tr("Ready", "Pronta"),
        TaskState::Queued(Some(b)) => match b {
            Blocked::Priority => tr(
                "Waiting for an earlier task",
                "In attesa di un’attività precedente",
            ),
            Blocked::Paused => tr("Paused", "In pausa"),
            Blocked::Dependency => tr("Waiting for dependencies", "In attesa di dipendenze"),
            Blocked::InvalidScope => tr(
                "Cannot verify scope. Submit a new request.",
                "Ambito non verificabile. Invia una nuova richiesta.",
            ),
            Blocked::Permission => tr("Permission required", "Servono permessi"),
            Blocked::PaidUsage => tr("Billing blocked", "Spesa bloccata"),
            Blocked::Capability => tr("Missing capability", "Funzione mancante"),
            Blocked::Opaque => tr("Delegation unbounded", "Deleghe senza limite"),
            Blocked::Depth => tr("Depth limit", "Limite di profondità"),
            Blocked::Attempts => tr("Attempt limit", "Limite di tentativi"),
            Blocked::Files => tr("Files in use", "File occupati"),
            Blocked::Unavailable => tr(
                "Worker profile unavailable",
                "Profilo worker non disponibile",
            ),
            Blocked::Resource => tr("Resource in use", "Risorsa occupata"),
            Blocked::Project => tr("Project limit", "Limite del progetto"),
            Blocked::Global => tr("Global limit", "Limite globale"),
            Blocked::Usage => tr(
                "AI usage limit. Check Analytics and settings.",
                "Limite di consumo IA. Controlla Analisi e impostazioni.",
            ),
            Blocked::Provider => tr("Provider limit", "Limite del provider"),
        },
        TaskState::Active(a) if a.invalid_scope => tr(
            "Scope changed. Reservation held. Inspect the recorded operation and any T3 turn before manual recovery.",
            "Ambito modificato. Prenotazione mantenuta. Controlla l’operazione registrata e l’eventuale turno T3 prima del recupero manuale.",
        ),
        TaskState::Active(a) if a.unknown => tr("Outcome unknown", "Esito incerto"),
        TaskState::Active(a) if a.cancel_requested => tr("Stop requested", "Arresto richiesto"),
        TaskState::Active(_) => tr("Running", "In esecuzione"),
        TaskState::Succeeded => tr("Verified", "Verificata"),
        TaskState::Failed => tr("Failed", "Non riuscita"),
        TaskState::Cancelled => tr("Cancelled", "Annullata"),
        TaskState::Superseded => tr("Superseded by recovery", "Sostituita dal recupero"),
    }
}

pub(crate) struct PipelineLabels {
    pub execution: &'static str,
    pub cancel_requested: &'static str,
    pub paused: &'static str,
    pub resume: &'static str,
    pub pause: &'static str,
    pub cancel: &'static str,
    pub inspect: &'static str,
    pub adapter: &'static str,
    pub profile: &'static str,
    pub consent: &'static str,
    pub checks_consent: &'static str,
    pub run: &'static str,
    pub resources: &'static str,
    pub retry: &'static str,
    pub local_suite: &'static str,
    pub conflict: &'static str,
    pub prerequisites: &'static str,
    pub history: &'static str,
}
impl Language {
    pub(crate) fn schedule_error(self, error: axiom_engine::scheduler::Error) -> &'static str {
        use axiom_engine::scheduler::Error::*;
        match error {
            Offline => self.translated(
                "T3 is unavailable or did not respond. Reconnect to the original profile before reconciling.",
                "T3 non è disponibile o non ha risposto. Riconnetti il profilo originale prima di riconciliare.",
            ),
            Paused => self.lifecycle().resume_hint,
            Unconfirmed => self.lifecycle().uncertain,
            Profile => self.pipeline().profile,
            RepairTooLarge => self.review_error(axiom_engine::feature::Error::RepairTooLarge),
            Worker => self.translated(
                "Check the original T3 thread, base branch and checkout before continuing.",
                "Controlla il thread T3, il ramo di base e il worktree originali prima di continuare.",
            ),
            Storage => self.implementation_messages().storage,
            Stale => self.implementation_messages().stale_run,
            Limit => self.translated(
                "The attempt limit has been reached. Inspect the last result.",
                "Limite di tentativi raggiunto. Controlla l’ultimo esito.",
            ),
            Confirmation | Unapproved => self.translated(
                "Review and approve this plan before starting.",
                "Rivedi e approva il piano prima dell’avvio.",
            ),
            Invalid => self.translated(
                "Check the plan, resource names and worker profile.",
                "Controlla piano, nomi delle risorse e profilo worker.",
            ),
        }
    }

    pub(crate) fn pipeline(self) -> PipelineLabels {
        let tr = |en, it| self.translated(en, it);
        PipelineLabels {
            execution: tr("Execution", "Esecuzione"),
            cancel_requested: tr(
                "Cancellation requested. T3 may still be working.",
                "Annullamento richiesto. T3 potrebbe essere ancora attivo.",
            ),
            paused: tr("New starts paused", "Nuovi avvii sospesi"),
            resume: tr("Resume scheduling", "Riprendi pianificazione"),
            pause: tr("Pause new starts", "Sospendi nuovi avvii"),
            cancel: tr("Request cancellation", "Richiedi annullamento"),
            inspect: tr("Reconcile and continue", "Riconcilia e continua"),
            adapter: tr(
                "Each writer needs one writable repository and one registered check. Other tasks can run read-only checks.",
                "Ogni worker può scrivere in un solo repository ed eseguire un comando registrato. Le altre attività possono eseguire verifiche in sola lettura.",
            ),
            profile: tr(
                "Check the original worker profile, server receipt, model access and delegation settings.",
                "Controlla il profilo worker originale, la ricevuta del server, l’accesso al modello e le impostazioni di delega.",
            ),
            consent: tr(
                "Authorize local Codex and the listed checks. Worktrees do not sandbox commands.",
                "Autorizzo Codex locale e le verifiche indicate. I worktree non isolano i comandi.",
            ),
            checks_consent: tr(
                "Authorize only the listed local checks. Worktrees do not sandbox commands.",
                "Autorizzo solo le verifiche locali indicate. I worktree non isolano i comandi.",
            ),
            run: tr("Run plan", "Esegui piano"),
            resources: tr(
                "Exclusive resources, separated by commas",
                "Risorse esclusive separate da virgole",
            ),
            retry: tr("Retry failed task", "Riprova attività non riuscita"),
            local_suite: tr("Local integrated checks", "Verifiche locali integrate"),
            conflict: tr(
                "Merge conflict. Both commits are retained.",
                "Conflitto di merge. Entrambi i commit sono conservati.",
            ),
            prerequisites: tr("Integrated dependencies", "Dipendenze integrate"),
            history: tr("Previous evidence", "Esito precedente"),
        }
    }
}

#[test]
fn changed_scope_requires_a_new_request_in_both_languages() {
    let state = TaskState::Queued(Some(Blocked::InvalidScope));
    assert!(label(Language::English, state).contains("new request"));
    assert!(label(Language::Italian, state).contains("nuova richiesta"));
}

#[test]
fn active_scope_mismatch_explains_manual_recovery() {
    let state = TaskState::Active(axiom_engine::scheduler::Lease {
        operation: axiom_engine::ids::OperationId::new(),
        slots: 1,
        cancel_requested: false,
        unknown: false,
        provider_capacity: 1,
        invalid_scope: true,
    });
    for language in [Language::English, Language::Italian] {
        let message = label(language, state);
        assert!(message.contains("T3") && message.contains("manual") && message.contains("oper"));
    }
}

use super::Language;
use axiom_infrastructure::recovery::{Cause, Target};

pub(crate) struct Recovery {
    pub checking: &'static str,
    pub checked: &'static str,
    pub failed: &'static str,
    pub check: &'static str,
    pub dismiss: &'static str,
    pub operation: &'static str,
    pub terminal: &'static str,
    pub cancel: &'static str,
}

impl Language {
    pub(crate) fn recovery(self) -> Recovery {
        Recovery {
            checking: self.translated(
                "Checking original status…",
                "Verifica dello stato originale…",
            ),
            checked: self.translated("Status check finished.", "Controllo dello stato terminato."),
            failed: self.translated(
                "The engine could not check this operation.",
                "Il motore non ha potuto controllare questa operazione.",
            ),
            check: self.translated("Check original status", "Controlla lo stato originale"),
            dismiss: self.translated("Dismiss notice", "Nascondi avviso"),
            operation: self.translated("Operation", "Operazione"),
            terminal: self.translated(
                "This attempt has ended. Dismissing the notice keeps the work and its recorded result.",
                "Il tentativo è terminato. Nascondere l’avviso conserva il lavoro e l’esito registrato.",
            ),
            cancel: self.translated("Cancellation requested", "Annullamento richiesto"),
        }
    }

    pub(crate) fn recovery_title(self, target: Target) -> &'static str {
        match target {
            Target::Clarification(..) => self.translated("Clarification", "Chiarimento"),
            Target::Planning(..) => self.translated("Plan generation", "Generazione del piano"),
            Target::Implementation(_) => self.translated("Implementation", "Implementazione"),
            Target::Draft(_) => self.translated("Draft pull request", "Bozza di pull request"),
            Target::Worker(..) => self.translated("Task recovery", "Ripristino dell’attività"),
            Target::Review(..) => self.translated("Independent review", "Revisione indipendente"),
            Target::Publication(..) => self.translated("Publication", "Pubblicazione"),
        }
    }

    pub(crate) fn recovery_guidance(self, cause: Cause) -> &'static str {
        let tr = |en, it| self.translated(en, it);
        match cause {
            Cause::ProviderUnavailable => tr(
                "Reconnect the original T3 profile, then check its recorded session.",
                "Riconnetti il profilo T3 originale, poi controlla la sessione registrata.",
            ),
            Cause::Timeout => tr(
                "The original session did not respond in time. Check its status again when T3 responds.",
                "La sessione originale non ha risposto in tempo. Controlla lo stato quando T3 risponde.",
            ),
            Cause::Quota => tr(
                "The provider reported exhausted quota. Wait for quota on the original route.",
                "Il provider ha segnalato che la quota è esaurita. Attendi che si ripristini sul percorso originale.",
            ),
            Cause::Capacity => tr(
                "The configured capacity is occupied. Inspect the recorded session before another attempt.",
                "La capacità configurata è occupata. Controlla la sessione registrata prima di un altro tentativo.",
            ),
            Cause::OriginalSession => tr(
                "Inspect the original thread and turn in T3, then check their status.",
                "Controlla il thread e il turno originali in T3, poi verifica lo stato.",
            ),
            Cause::LinkedTarget => tr(
                "Open the original linked environment in T3 to inspect its session.",
                "Apri l’ambiente collegato originale in T3 per controllarne la sessione.",
            ),
            Cause::CancelRequested => tr(
                "Check that the original turn has stopped in T3, then verify its status.",
                "Accertati in T3 che il turno originale si sia fermato, poi verifica lo stato.",
            ),
            Cause::CheckoutChanged => tr(
                "Inspect the original worktree and branch. Keep any external changes and review the recorded revision before retrying.",
                "Controlla il worktree e il branch originali. Conserva le modifiche esterne e riesamina la revisione registrata prima di riprovare.",
            ),
            Cause::InterruptedCheck => tr(
                "Check whether the original process has exited. Keep its worktree and outputs for inspection.",
                "Verifica se il processo originale è terminato. Conserva il worktree e i suoi risultati per poterli controllare.",
            ),
            Cause::UnconfirmedCommit => tr(
                "Inspect the original branch for the candidate commit, then check its recorded status.",
                "Cerca il commit candidato nel branch originale, poi verifica lo stato registrato.",
            ),
            Cause::WorkerReady => tr(
                "The original turn finished. Its slot stays reserved. Open the run and choose Reconcile and continue to finish local verification.",
                "Il turno originale è terminato. Lo slot resta riservato. Apri l’esecuzione e scegli Riconcilia e continua per completare la verifica locale.",
            ),
            Cause::VerificationReady => tr(
                "The original turn has stopped. Open Implementation to verify its candidate.",
                "Il turno originale è terminato. Apri Implementazione per verificare il candidato.",
            ),
            Cause::UnconfirmedPreparation => tr(
                "Inspect the original worktree and any T3 project before reconciling this attempt.",
                "Controlla il worktree originale e l’eventuale progetto T3 prima di riconciliare il tentativo.",
            ),
            Cause::UnconfirmedDelivery => tr(
                "Inspect the recorded branch and pull request on GitHub, then check the original delivery again.",
                "Controlla il branch e la pull request registrati su GitHub, poi verifica di nuovo la pubblicazione originale.",
            ),
            Cause::DeliveryReady => tr(
                "The original push is confirmed. Open Implementation to continue the draft explicitly.",
                "Il push originale è confermato. Apri Implementazione per proseguire esplicitamente con la bozza.",
            ),
        }
    }
}

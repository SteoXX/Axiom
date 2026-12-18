use super::Language;
use axiom_engine::decisions::Error;

pub(crate) struct InboxLabels {
    pub automatic_stop: &'static str,
    pub task_attempts: &'static str,
    pub budget_help: &'static str,
    pub stop_here: &'static str,
    pub manual: &'static str,
    pub open_run: &'static str,
    pub title: &'static str,
    pub project: &'static str,
    pub run: &'static str,
    pub pending: &'static str,
    pub planner: &'static str,
    pub task: &'static str,
    pub plan: &'static str,
    pub waiting: &'static str,
    pub empty: &'static str,
    pub loading: &'static str,
    pub refresh: &'static str,
    pub suggested: &'static str,
    pub answer: &'static str,
    pub custom: &'static str,
    pub help: &'static str,
    pub save: &'static str,
    pub saved: &'static str,
    pub native: &'static str,
    pub open: &'static str,
    pub fallback: &'static str,
    pub inspect: &'static str,
    pub back: &'static str,
    pub criteria: &'static str,
    pub checks: &'static str,
    pub outputs: &'static str,
    pub dependencies: &'static str,
    pub read: &'static str,
    pub write: &'static str,
    pub view_task: &'static str,
    pub original: &'static str,
    pub row: &'static str,
    pub stack: &'static str,
}

impl Language {
    pub(crate) fn inbox(self) -> InboxLabels {
        let tr = |a, b| self.translated(a, b);
        InboxLabels {
            automatic_stop: tr("Automatic work stopped", "Lavoro automatico interrotto"),
            task_attempts: tr("Task attempts", "Tentativi per attività"),
            budget_help: tr(
                "Review the run and handle unresolved work manually. Either choice keeps the limit in place and starts no work.",
                "Controlla l’esecuzione e gestisci manualmente il lavoro in sospeso. Entrambe le scelte mantengono il limite e non avviano attività.",
            ),
            stop_here: tr("Stop here", "Termina qui"),
            manual: tr("Handle manually", "Gestisci manualmente"),
            open_run: tr("View affected run", "Mostra esecuzione interessata"),
            title: tr("Inbox", "Posta in arrivo"),
            project: tr("Project", "Progetto"),
            run: tr("Run", "Esecuzione"),
            pending: tr(
                "Open Inbox to review this question.",
                "Apri Posta in arrivo per esaminare la domanda.",
            ),
            planner: tr("Planner", "Pianificazione"),
            task: tr("Task", "Attività"),
            plan: tr("Plan", "Piano"),
            waiting: tr("Needs input", "In attesa di risposta"),
            empty: tr("No decisions waiting.", "Nessuna decisione in sospeso."),
            loading: tr("Loading…", "Caricamento…"),
            refresh: tr("Refresh", "Aggiorna"),
            suggested: tr("Recommended", "Consigliata"),
            answer: tr("Your answer", "La tua risposta"),
            custom: tr("Another option", "Altra opzione"),
            help: tr(
                "Save your answer to this request. No work starts automatically.",
                "Salva la risposta per questa richiesta. Il lavoro non si avvia automaticamente.",
            ),
            save: tr("Save answer", "Salva risposta"),
            saved: tr(
                "Answer saved. The plan still needs to be updated.",
                "Risposta salvata. Occorre ancora aggiornare il piano.",
            ),
            native: tr(
                "T3 Code is waiting for input",
                "T3 Code attende una risposta",
            ),
            open: tr("Open in T3 Code", "Apri in T3 Code"),
            fallback: tr(
                "In T3 Code, use Ctrl/⌘ K to find this title. Verify the project and thread IDs before responding there. Then check again here.",
                "In T3 Code usa Ctrl/⌘ K per cercare questo titolo. Verifica gli ID del progetto e del thread prima di rispondere lì. Poi ricontrolla qui.",
            ),
            inspect: tr("Check original thread", "Controlla thread originale"),
            back: tr("Back to question", "Torna alla domanda"),
            criteria: tr("Acceptance criteria", "Criteri di accettazione"),
            checks: tr("Verification", "Verifica"),
            outputs: tr("Expected outputs", "Risultati attesi"),
            dependencies: tr("Prerequisites", "Prerequisiti"),
            read: tr("Read", "Lettura"),
            write: tr("Write", "Scrittura"),
            view_task: tr("View original task", "Mostra attività originale"),
            original: tr("View original request", "Mostra richiesta originale"),
            row: tr("Side by side", "Affiancati"),
            stack: tr("Stacked", "Sovrapposti"),
        }
    }

    pub(crate) fn decision_error(self, error: Error) -> &'static str {
        match error {
            Error::Stale => self.translated("The original request is no longer available here.", "La richiesta originale non è più disponibile qui."),
            Error::AlreadyAnswered => self.translated("This question has already been answered.", "Questa domanda ha già ricevuto una risposta."),
            Error::PlanChanged => self.translated("The plan revision changed. Review the updated plan.", "La revisione del piano è cambiata. Controlla il piano aggiornato."),
            Error::CandidateChanged => self.translated("The candidate commit changed. Review the new commit.", "Il commit candidato è cambiato. Controlla il nuovo commit."),
            Error::OwnerChanged => self.translated("The task or thread responsible for this decision changed.", "È cambiata l’attività o il thread responsabile della decisione."),
            Error::Replaced => self.translated("This question is no longer pending. Check the latest run state.", "Questa domanda non è più in sospeso. Controlla lo stato dell’esecuzione."),
            Error::Storage => self.translated("Cannot open or save this inbox. Check your profile and Axiom version.", "Impossibile aprire o salvare la posta. Verifica il profilo e la versione di Axiom."),
            Error::Invalid => self.translated("Check the question and answer. Use up to 4,096 bytes.", "Verifica la domanda e la risposta. Usa al massimo 4.096 byte."),
            Error::Native => self.inbox().native,
            Error::Unconfirmed => self.lifecycle().uncertain,
            Error::Unavailable => self.translated("Cannot reach the engine or the original T3 thread. Reconnect and check again.", "Motore o thread T3 originale non raggiungibile. Riconnettiti e ricontrolla."),
        }
    }
}

use super::Language;
use axiom_engine::decisions::Error;

pub(crate) struct InboxLabels {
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
    pub original: &'static str,
    pub row: &'static str,
    pub stack: &'static str,
}

impl Language {
    pub(crate) fn inbox(self) -> InboxLabels {
        let tr = |a, b| self.translated(a, b);
        InboxLabels {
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
            original: tr("View request and task", "Mostra richiesta e attività"),
            row: tr("Side by side", "Affiancati"),
            stack: tr("Stacked", "Sovrapposti"),
        }
    }

    pub(crate) fn decision_error(self, error: Error) -> &'static str {
        match error {
            Error::Stale => self.translated("The question was answered or the task, plan or candidate changed. Review the current request.", "La domanda ha già una risposta oppure sono cambiati attività, piano o commit. Rivedi la richiesta attuale."),
            Error::Storage => self.translated("Cannot open or save this inbox. Check your profile and Axiom version.", "Impossibile aprire o salvare la posta. Verifica il profilo e la versione di Axiom."),
            Error::Invalid => self.translated("Check the question and answer. Use up to 4,096 bytes.", "Verifica la domanda e la risposta. Usa al massimo 4.096 byte."),
            Error::Native => self.inbox().native,
            Error::Unavailable => self.translated("Cannot verify the original T3 thread. Reconnect and check again.", "Impossibile verificare il thread T3 originale. Riconnettiti e ricontrolla."),
        }
    }
}

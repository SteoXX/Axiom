use super::Language;
use crate::canvas::WorkspaceView;

#[derive(Clone, Copy)]
pub(crate) struct WorkspaceCopy {
    pub workspace: &'static str,
    pub delivery: &'static str,
    pub tools: &'static str,
    pub active_project: &'static str,
    pub all_projects: &'static str,
    pub first: &'static str,
    pub first_hint: &'static str,
    pub open: &'static str,
    pub waiting: &'static str,
    pub recent: &'static str,
    pub no_active: &'static str,
    pub no_repos: &'static str,
    pub local: &'static str,
    pub linked: &'static str,
    pub missing: &'static str,
    pub denied: &'static str,
    pub brief: &'static str,
    pub criteria: &'static str,
    pub conventions: &'static str,
    pub settings: &'static str,
    pub draft: &'static str,
    pub criteria_hint: &'static str,
    pub offline: &'static str,
    pub checks: &'static str,
    pub tasks: &'static str,
    pub depends: &'static str,
    pub proposed: &'static str,
    pub pending: &'static str,
    pub no_tasks: &'static str,
    pub selected: &'static str,
    pub destinations: &'static str,
    pub refresh: &'static str,
}

impl Language {
    pub(crate) fn view(self, view: WorkspaceView) -> &'static str {
        use WorkspaceView::*;
        match view {
            Defects => self.translated("Defects", "Difetti"),
            Analytics => self.translated("Analytics", "Analisi"),
            Agents => self.translated("Agents", "Agenti"),
            Overview => self.translated("Overview", "Panoramica"),
            Projects => self.messages().projects,
            Request => self.translated("New request", "Nuova richiesta"),
            Review => self.plan().review,
            Pipeline => self.translated("Pipeline", "Pipeline"),
            Changes => self.translated("Changes & delivery", "Modifiche e consegna"),
            Runs => self.translated("Runs", "Esecuzioni"),
            History => self.history().history,
            Settings => self.history().settings,
            Inbox => self.inbox().title,
            Clarification => self.translated("Clarification", "Chiarimento"),
            Implementation => self.implementation_messages().tab,
            Linked => self.messages().linked,
        }
    }

    pub(crate) fn workspace(self) -> WorkspaceCopy {
        WorkspaceCopy {
            workspace: self.translated("Workspace", "Area di lavoro"),
            delivery: self.translated("Delivery", "Consegna"),
            tools: self.translated("Local tools", "Strumenti locali"),
            active_project: self.translated("Active project", "Progetto attivo"),
            all_projects: self.translated("All projects", "Tutti i progetti"),
            first: self.translated("Set up your workspace", "Configura l’area di lavoro"),
            first_hint: self.translated("Create a project to group repositories, save verification commands and track requests. You can start offline.", "Crea un progetto per raggruppare repository, salvare comandi di verifica e seguire le richieste. Puoi iniziare offline."),
            open: self.translated("Open runs", "Esecuzioni aperte"),
            waiting: self.translated("Needs your input", "Richiede il tuo intervento"),
            recent: self.translated("Recent results", "Risultati recenti"),
            no_active: self.translated("No active runs for this project.", "Nessuna esecuzione attiva per questo progetto."),
            no_repos: self.translated("No repositories attached.", "Nessun repository collegato."),
            local: self.translated("Local", "Locale"),
            linked: self.translated("T3 linked", "Collegato via T3"),
            missing: self.translated("Folder missing · Reattach in Projects", "Cartella mancante · Ricollega in Progetti"),
            denied: self.translated("Permission denied · Check folder access", "Accesso negato · Verifica i permessi della cartella"),
            brief: self.translated("Brief", "Descrizione"),
            criteria: self.translated("Acceptance criteria", "Criteri di accettazione"),
            conventions: self.translated("Repository conventions", "Convenzioni dei repository"),
            settings: self.translated("Run settings", "Impostazioni esecuzione"),
            draft: self.translated("Draft kept for this project until Axiom closes.", "Bozza conservata per questo progetto fino alla chiusura di Axiom."),
            criteria_hint: self.translated("One criterion per line", "Un criterio per riga"),
            offline: self.translated("T3 Code unavailable · Drafts and saved runs are available offline.", "T3 Code non disponibile · Bozze ed esecuzioni salvate sono disponibili offline."),
            checks: self.translated("Checks", "Verifiche"),
            tasks: self.translated("Tasks", "Attività"),
            depends: self.translated("Requires", "Richiede"),
            proposed: self.translated("Proposed tasks · Execution has not started", "Attività proposte · Esecuzione non avviata"),
            pending: self.translated("Waiting for the original planning turn.", "In attesa del turno di pianificazione originale."),
            no_tasks: self.translated("No tasks recorded for this run.", "Nessuna attività registrata per questa esecuzione."),
            selected: self.translated("Selected task", "Attività selezionata"),
            destinations: self.translated("Repositories in scope", "Repository inclusi"),
            refresh: self.translated("Refresh", "Aggiorna"),
        }
    }
}

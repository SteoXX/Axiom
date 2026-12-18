use super::Language;

pub(crate) struct Live {
    pub duration: &'static str,
    pub machine: &'static str,
    pub provider: &'static str,
    pub effort: &'static str,
    pub model: &'static str,
    pub agent: &'static str,
    pub cost: &'static str,
    pub usage: &'static str,
    pub unknown: &'static str,
    pub profile: &'static str,
    pub events: &'static str,
    pub attempts: &'static str,
    pub review: &'static str,
    pub open_task: &'static str,
    pub archive: &'static str,
    pub unassigned: &'static str,
    pub revised: &'static str,
    pub interrupted: &'static str,
    pub expired: &'static str,
    pub resolved: &'static str,
    pub priority: &'static str,
    pub no_changes: &'static str,
    pub pan: &'static str,
    pub switch: &'static str,
    pub worktree: &'static str,
    pub proposed: &'static str,
    pub unavailable: &'static str,
    pub actions: &'static str,
}

impl Language {
    pub(crate) fn live(self) -> Live {
        let tr = |a, b| self.translated(a, b);
        Live {
            duration: tr("Duration", "Durata"),
            machine: tr("Machine", "Computer"),
            provider: tr("Provider", "Fornitore"),
            effort: tr("Effort", "Impegno"),
            model: tr("Model", "Modello"),
            agent: tr("Agent", "Agente"),
            cost: tr("Observed cost", "Costo rilevato"),
            usage: tr("Token usage", "Token utilizzati"),
            unknown: tr("Unknown", "Sconosciuto"),
            profile: tr("Requested profile", "Profilo richiesto"),
            events: tr("Activity log", "Registro attività"),
            attempts: tr("Attempts", "Tentativi"),
            review: tr("Review decision", "Esamina decisione"),
            open_task: tr("Open task in Pipeline", "Apri attività nella pipeline"),
            archive: tr("Previous decisions", "Decisioni precedenti"),
            unassigned: tr(
                "Recover this project in Projects to open its pipeline.",
                "Recupera il progetto in Progetti per aprire la pipeline.",
            ),
            revised: tr(
                "Expired · Plan revision changed",
                "Scaduta · Revisione del piano cambiata",
            ),
            interrupted: tr(
                "Expired · Original turn stopped",
                "Scaduta · Turno originale interrotto",
            ),
            expired: tr(
                "Expired · Question replaced",
                "Scaduta · Domanda sostituita",
            ),
            resolved: tr("Resolved", "Risolta"),
            priority: tr("Blocking", "Bloccante"),
            no_changes: tr(
                "No recorded changes for this task.",
                "Nessuna modifica registrata per questa attività.",
            ),
            pan: tr(
                "Drag the background to pan. Use arrow keys, Home and End on a task.",
                "Trascina lo sfondo per spostarti. Usa le frecce, Inizio e Fine su un’attività.",
            ),
            switch: tr("Select run", "Seleziona esecuzione"),
            worktree: tr("Worktree", "Albero di lavoro"),
            proposed: tr("Proposed", "Proposta"),
            unavailable: tr("No recorded evidence", "Nessuna verifica registrata"),
            actions: tr("Navigate", "Vai a"),
        }
    }
}

impl Language {
    /// Never render provider output or an arbitrary journal payload in the log.
    pub(crate) fn activity(self, kind: &str) -> &'static str {
        let tr = |en, it| self.translated(en, it);
        match kind {
            "Grant" => tr("Attempt reserved", "Tentativo prenotato"),
            "Running" => tr("Running", "In esecuzione"),
            "Succeeded" => tr("Verified", "Verificata"),
            "Failed" => tr("Failed", "Non riuscita"),
            "Cancelled" => tr("Cancelled", "Annullata"),
            "RecoverPrelaunch" => tr("Reservation reconciled", "Prenotazione riconciliata"),
            "InvalidateWorker" => tr("Evidence invalidated", "Verifica invalidata"),
            "ExhaustedRetry" => tr("Attempt limit reached", "Limite tentativi raggiunto"),
            "Retry" => tr("Retry requested", "Nuovo tentativo richiesto"),
            _ => tr("Outcome unconfirmed", "Esito da confermare"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activity_only_renders_known_labels() {
        for language in [Language::Italian, Language::English] {
            assert_eq!(
                language.activity("private diagnostic"),
                language.activity("Unknown")
            );
            assert_ne!(language.activity("Succeeded"), language.activity("Unknown"));
            assert!(!language.live().unknown.contains('0'));
        }
    }
}

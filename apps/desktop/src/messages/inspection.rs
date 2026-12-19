use super::Language;
use axiom_engine::{
    clarification::Error as Provider,
    feature::Error,
    inspection::{Disposition, Severity},
};
use axiom_infrastructure::inspection::Stage;

pub(crate) struct ReviewLabels {
    pub title: &'static str,
    pub review: &'static str,
    pub checks_only: &'static str,
    pub checks_help: &'static str,
    pub automatic: &'static str,
    pub inspect: &'static str,
    pub repair: &'static str,
    pub instructions: &'static str,
    pub batch: &'static str,
    pub ready: &'static str,
    pub checking: &'static str,
    pub clear: &'static str,
    pub dispute: &'static str,
    pub previous: &'static str,
    pub attempts: &'static str,
    pub cycles: &'static str,
    pub evidence: &'static str,
    pub files: &'static str,
    pub coverage: &'static str,
    pub integrated: &'static str,
    pub input: &'static str,
    pub findings: &'static str,
    pub owner: &'static str,
    pub impact: &'static str,
    pub confirm: &'static str,
    pub dismiss: &'static str,
    pub unmet: &'static str,
    pub met: &'static str,
    pub exit: &'static str,
    pub blocked: &'static str,
    pub decision: &'static str,
}

impl Language {
    pub(crate) fn inspection(self) -> ReviewLabels {
        let tr = |a, b| self.translated(a, b);
        ReviewLabels {
            title: tr("Independent review", "Revisione indipendente"),
            review: tr("Review only", "Solo revisione"),
            checks_only: tr("Run missing checks", "Esegui verifiche mancanti"),
            checks_help: tr(
                "Only run missing checks on the integrated commits. Preview delivery to check the result. No AI review will start.",
                "Esegui solo le verifiche mancanti sui commit integrati. Controlla il risultato nell’anteprima di consegna. Nessuna revisione AI verrà avviata.",
            ),
            automatic: tr("Review and repair", "Rivedi e correggi"),
            inspect: tr("Check original review", "Controlla revisione originale"),
            repair: tr("Repair and recheck", "Correggi e verifica"),
            instructions: tr(
                "One T3 Codex turn reviews the complete diff and checks together. Cost is unknown. Repair also authorizes the original workers to make scoped fixes, rerun checks and repeat review within these limits.",
                "Un turno T3 Codex esamina insieme tutte le modifiche e le verifiche. Costo sconosciuto. La correzione autorizza anche i worker originali a intervenire nel proprio ambito, rieseguire le verifiche e ripetere la revisione entro questi limiti.",
            ),
            batch: tr(
                "Authorize one batch of fixes, checks and a new independent review.",
                "Autorizza un ciclo di correzioni, verifiche e una nuova revisione indipendente.",
            ),
            ready: tr("Ready for review", "Pronto per la revisione"),
            checking: tr("Checking progress…", "Controllo in corso…"),
            clear: tr("No blocking findings", "Nessun problema bloccante"),
            dispute: tr(
                "Resolve disputed findings in Inbox.",
                "Risolvi le contestazioni in Posta in arrivo.",
            ),
            previous: tr("Previous revision", "Revisione precedente"),
            attempts: tr("Attempts per problem", "Tentativi per problema"),
            cycles: tr("Repair cycles", "Cicli di correzione"),
            evidence: tr("Review evidence", "Evidenze della revisione"),
            files: tr("Files", "File"),
            coverage: tr("Review scope", "Ambito della revisione"),
            integrated: tr("Integration assessment", "Valutazione dell’integrazione"),
            input: tr("Input", "Dati inviati"),
            findings: tr("Findings", "Problemi rilevati"),
            owner: tr("Owner", "Responsabile"),
            impact: tr("Impact", "Impatto"),
            confirm: tr("Confirm finding", "Conferma problema"),
            dismiss: tr("Dismiss finding", "Respingi segnalazione"),
            unmet: tr(
                "Required criterion unmet",
                "Criterio obbligatorio non soddisfatto",
            ),
            met: tr("Met", "Soddisfatto"),
            exit: tr("Exit code", "Codice di uscita"),
            blocked: tr("Delivery blocked", "Consegna bloccata"),
            decision: tr(
                "Decide each disputed finding. This does not start repairs.",
                "Valuta ogni contestazione. La decisione non avvia correzioni.",
            ),
        }
    }

    pub(crate) fn review_stage(self, stage: Stage) -> &'static str {
        use Stage::*;
        match stage {
            Launching => self.translated(
                "Launch unconfirmed. Check the original review.",
                "Avvio da confermare. Controlla la revisione originale.",
            ),
            Running => self.translated("Review in progress", "Revisione in corso"),
            Unsent => self.translated(
                "No review was sent. You can start it again.",
                "Revisione non inviata. Puoi avviarla di nuovo.",
            ),
            Failed => self.translated(
                "Review failed or coverage is incomplete. Check the original session in T3.",
                "Revisione non riuscita o copertura incompleta. Controlla la sessione originale in T3.",
            ),
            Stale => self.translated(
                "Candidate changed. Review evidence is out of date.",
                "Candidato cambiato. Le evidenze non sono aggiornate.",
            ),
            Reviewed => self.translated("Review complete", "Revisione completata"),
            Repairing => self.translated("Repairs requested", "Correzioni richieste"),
            Exhausted => self.translated(
                "Repair limit reached. See Inbox.",
                "Limite di correzioni raggiunto. Consulta Posta in arrivo.",
            ),
        }
    }

    pub(crate) fn severity(self, level: Severity) -> &'static str {
        use Severity::*;
        match level {
            Critical => self.translated("Critical", "Critica"),
            High => self.translated("High", "Alta"),
            Medium => self.translated("Medium", "Media"),
            Low => self.translated("Low", "Bassa"),
            Suggestion => self.translated("Suggestion", "Suggerimento"),
            Cosmetic => self.translated("Cosmetic", "Estetica"),
        }
    }

    pub(crate) fn finding_state(self, disposition: Disposition) -> &'static str {
        use Disposition::*;
        match disposition {
            Confirmed => self.translated("Confirmed", "Confermato"),
            Disputed => self.translated("Disputed", "Contestato"),
            Informational => self.translated("Informational", "Informativo"),
            Resolved => self.translated("Resolved", "Risolto"),
            Dismissed => self.translated("Dismissed", "Respinto"),
        }
    }

    pub(crate) fn review_error(self, error: Error) -> &'static str {
        match error {
            Error::Stale | Error::InvalidCandidate => self.review_stage(Stage::Stale),
            Error::Storage => self.problem(Provider::Storage),
            Error::Busy => self.problem(Provider::Limit),
            Error::Provider(Provider::ProjectAmbiguous) => self.pipeline().profile,
            Error::ReviewTooLarge => self.translated(
                "Review could not start. Split the work into smaller changes. The full input must fit 128 KiB and the selected model’s context.",
                "Revisione non avviata. Dividi il lavoro in modifiche più piccole. Il contenuto completo deve rientrare in 128 KiB e nel contesto del modello selezionato."
            ),
            Error::UnsupportedPatch => self.translated(
                "Review stopped. Binary changes, submodules and non-UTF-8 patches require manual inspection.",
                "Revisione interrotta. Modifiche binarie, sottomoduli e patch non UTF-8 richiedono un controllo manuale."
            ),
            Error::PatchTooLarge => self.translated(
                "The Git patch exceeds 1 MiB. Keep the original branch and split the work.",
                "La patch Git supera 1 MiB. Conserva il ramo originale e suddividi il lavoro."
            ),
            Error::ArchiveTooLarge => self.translated(
                "The ZIP exceeds 16 MiB. No archive was written. Keep the product checkout and package it manually.",
                "Il file ZIP supera 16 MiB. Nessun archivio creato. Conserva la copia del prodotto e crea il pacchetto manualmente."
            ),
            Error::RepairTooLarge => self.translated(
                "The complete repair brief exceeds the worker limit. No repair was queued. Inspect the findings manually.",
                "Le istruzioni complete superano il limite del worker. Nessuna correzione in coda. Controlla manualmente i problemi."
            ),
            Error::InvalidInput | Error::Provider(Provider::InvalidInput) => self.translated(
                "Check the candidate and review evidence.",
                "Controlla il candidato e le evidenze della revisione."
            ),
            Error::Provider(e) => self.problem(e),
            _ => self.translated(
                "Review stopped. Check the original session, changes and local checks before continuing.",
                "Revisione interrotta. Controlla la sessione originale, le modifiche e le verifiche locali prima di proseguire."
            ),
        }
    }
}

#[test]
fn review_controls_states_and_findings_are_localized() {
    let en = Language::English;
    let it = Language::Italian;
    let labels = |l: Language| {
        let c = l.inspection();
        [
            c.title,
            c.checks_only,
            c.checks_help,
            c.automatic,
            c.review,
            c.repair,
            c.inspect,
            c.dispute,
            c.confirm,
            c.dismiss,
            c.instructions,
            c.batch,
        ]
    };
    for (a, b) in labels(en).into_iter().zip(labels(it)) {
        assert!(!a.is_empty() && !b.is_empty() && a != b);
    }
    for language in [en, it] {
        let warning = language.review_error(Error::ReviewTooLarge);
        assert!(warning.contains("128 KiB"));
    }
    use Stage::*;
    for stage in [
        Launching, Running, Reviewed, Repairing, Stale, Unsent, Failed, Exhausted,
    ] {
        assert_ne!(en.review_stage(stage), it.review_stage(stage));
    }
    use Severity::*;
    for severity in [Critical, High, Medium, Low, Suggestion, Cosmetic] {
        assert_ne!(en.severity(severity), it.severity(severity));
    }
    use Disposition::*;
    for status in [Confirmed, Disputed, Informational, Resolved, Dismissed] {
        assert_ne!(en.finding_state(status), it.finding_state(status));
    }
}

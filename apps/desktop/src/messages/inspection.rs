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
                "Send the diff and checks to a new T3 Codex session. Repair also authorizes the original workers to make scoped fixes, rerun checks and repeat review within these limits.",
                "Invia le modifiche e le verifiche a una nuova sessione T3 Codex. La correzione autorizza anche i worker originali a intervenire nel proprio ambito, rieseguire le verifiche e ripetere la revisione entro questi limiti.",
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
                "Review failed. Check the original session in T3.",
                "Revisione non riuscita. Controlla la sessione originale in T3.",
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
                "Review could not start. Split the work into smaller changes. The complete input must fit 16 KiB, or 32 KiB for a new product.",
                "Revisione non avviata. Dividi il lavoro in modifiche più piccole. Il limite totale è di 16 KiB, o 32 KiB per un nuovo prodotto."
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
        assert!(warning.contains("16 KiB") && warning.contains("32 KiB"));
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

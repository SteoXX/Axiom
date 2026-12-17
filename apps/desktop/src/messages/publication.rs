use super::Language;
use axiom_engine::{
    delivery::publication::{Block, Ci, Effect, PullState},
    feature::Error,
};
use axiom_infrastructure::publication::State;

pub(crate) struct PublicationLabels {
    pub title: &'static str,
    pub preview: &'static str,
    pub help: &'static str,
    pub refresh: &'static str,
    pub recorded: &'static str,
    pub candidate: &'static str,
    pub sequence: &'static str,
    pub publish: &'static str,
    pub authorization: &'static str,
    pub automatic: &'static str,
    pub manual: &'static str,
    pub required: &'static str,
    pub optional: &'static str,
    pub pending: &'static str,
    pub working: &'static str,
    pub invalid: &'static str,
    pub authorized: &'static str,
    pub denied: &'static str,
    pub remote: &'static str,
}

impl Language {
    pub(crate) fn publication(self) -> PublicationLabels {
        let tr = |en, it| self.translated(en, it);
        PublicationLabels {
            title: tr("GitHub delivery", "Consegna su GitHub"),
            preview: tr("Preview locally", "Anteprima locale"),
            help: tr(
                "Check the integrated commits locally. Publish each repository separately. Refresh only reads GitHub.",
                "Verifica i commit integrati in locale. Pubblica ogni repository separatamente. L’aggiornamento consulta GitHub senza apportare modifiche.",
            ),
            refresh: tr("Refresh from GitHub", "Aggiorna da GitHub"),
            recorded: tr("Last recorded delivery", "Ultima consegna registrata"),
            candidate: tr("Local candidate", "Candidato locale"),
            sequence: tr("Schedule revision", "Revisione del piano di esecuzione"),
            publish: tr("Publish", "Pubblica"),
            authorization: tr(
                "I authorize pushing this commit and opening or updating the pull request for this repository and base.",
                "Autorizzo la pubblicazione di questo commit e l’apertura o l’aggiornamento della pull request per questo repository e branch di destinazione.",
            ),
            automatic: tr(
                "I also authorize automatic merge when CI and repository rules pass.",
                "Autorizzo anche il merge automatico se la CI e le regole del repository lo consentono.",
            ),
            manual: tr(
                "Merge requires a person.",
                "Il merge richiede un intervento manuale.",
            ),
            required: tr(
                "Independent review required",
                "Revisione indipendente obbligatoria",
            ),
            optional: tr(
                "Independent review optional",
                "Revisione indipendente facoltativa",
            ),
            pending: tr(
                "Refresh the original operation before continuing. No automatic retry.",
                "Aggiorna l’operazione originale prima di continuare. Nessun tentativo automatico.",
            ),
            working: tr("Contacting GitHub…", "Connessione a GitHub…"),
            invalid: tr(
                "Enter owner/repo and a single-line title of up to 200 bytes.",
                "Inserisci proprietario/repo e un titolo su una sola riga di massimo 200 byte.",
            ),
            authorized: tr("Authorized destination", "Destinazione autorizzata"),
            denied: tr("Destination not authorized", "Destinazione non autorizzata"),
            remote: tr("Recorded GitHub branch", "Branch GitHub registrato"),
        }
    }

    pub(crate) fn delivery_block(self, reason: Block) -> &'static str {
        use Block::*;
        let tr = |en, it| self.translated(en, it);
        match reason {
            Stale => tr(
                "Revision or destination changed. Check the original branch and preview again.",
                "Revisione o destinazione cambiata. Controlla il branch originale e ripeti l’anteprima.",
            ),
            Permission => tr(
                "Check authorization and GitHub permissions.",
                "Verifica l’autorizzazione e i permessi GitHub.",
            ),
            Review => tr(
                "Review this candidate before publishing.",
                "Rivedi questo candidato prima di pubblicare.",
            ),
            Findings => tr(
                "Resolve blocking findings before publishing.",
                "Risolvi i problemi bloccanti prima di pubblicare.",
            ),
            Checks => tr(
                "Required checks are missing or outdated.",
                "Verifiche obbligatorie mancanti o non aggiornate.",
            ),
            Ci => tr(
                "Waiting for passing CI on the exact commit.",
                "In attesa che la CI passi sul commit esatto.",
            ),
            Rules => tr(
                "GitHub has not confirmed that repository rules allow merge.",
                "GitHub non ha confermato che le regole del repository consentono il merge.",
            ),
            Policy => tr(
                "Automatic merge needs Full Autonomous and explicit project approval.",
                "Il merge automatico richiede autonomia completa e approvazione esplicita del progetto.",
            ),
            Draft => tr(
                "The pull request is still a draft.",
                "La pull request è ancora in bozza.",
            ),
            Closed => tr(
                "The pull request was closed. No replacement will be opened.",
                "La pull request è stata chiusa. Non ne verrà aperta un’altra.",
            ),
            Unknown => tr(
                "An operation is unresolved. Check its original result.",
                "Un’operazione è in sospeso. Controlla il risultato originale.",
            ),
        }
    }

    pub(crate) fn publication_state(self, state: State) -> &'static str {
        use State::*;
        match state {
            Pending(Effect::Push) => self.delivery_messages().push_unconfirmed,
            Pending(Effect::Create) => {
                self.translated("Pull request unconfirmed", "Pull request da confermare")
            }
            Pending(Effect::Merge) => self.translated("Merge unconfirmed", "Merge da confermare"),
            Observed(Effect::Push) => {
                self.translated("Push confirmed", "Pubblicazione del branch confermata")
            }
            Observed(Effect::Create) => {
                self.translated("Pull request confirmed", "Pull request confermata")
            }
            Merged | Observed(Effect::Merge) => self.translated("Merged", "Merge completato"),
            Blocked(reason) => self.delivery_block(reason),
        }
    }

    pub(crate) fn ci(self, ci: Ci) -> &'static str {
        match ci {
            Ci::Passed => self.translated("CI passed", "CI superata"),
            Ci::Failed => self.translated("CI failed", "CI non superata"),
            Ci::Pending => self.translated("CI pending", "CI in corso"),
            Ci::Unavailable => self.translated("CI unavailable", "CI non disponibile"),
        }
    }

    pub(crate) fn pull_state(self, pr: PullState) -> &'static str {
        match pr {
            PullState::Draft => self.translated("Draft", "Bozza"),
            PullState::Open => self.translated("Open", "Aperta"),
            PullState::Closed => self.translated("Closed", "Chiusa"),
            PullState::Merged => self.publication_state(State::Merged),
        }
    }

    pub(crate) fn publication_error(self, error: Error) -> &'static str {
        match error {
            Error::Destination => self.delivery_messages().destination_error,
            Error::Forge => self.delivery_messages().forge_error,
            Error::Uncertain | Error::Busy => self.publication().pending,
            Error::Storage => self.implementation_messages().storage,
            Error::Stale | Error::Dirty | Error::Git | Error::InvalidCandidate => {
                self.delivery_block(Block::Stale)
            }
            Error::NoChanges => {
                self.translated("No changes to publish.", "Nessuna modifica da pubblicare.")
            }
            _ => self.delivery_block(Block::Checks),
        }
    }
}

#[test]
fn publication_states_distinguish_blockers_and_scoped_consent_in_both_languages() {
    let en = Language::English;
    let it = Language::Italian;
    use Block::*;
    for block in [
        Stale, Permission, Review, Findings, Checks, Ci, Rules, Policy, Draft, Closed, Unknown,
    ] {
        assert_ne!(en.delivery_block(block), it.delivery_block(block));
    }
    for effect in [Effect::Push, Effect::Create, Effect::Merge] {
        assert_ne!(
            en.publication_state(State::Pending(effect)),
            it.publication_state(State::Pending(effect))
        );
        for lang in [en, it] {
            assert_ne!(
                lang.publication_state(State::Pending(effect)),
                lang.publication_state(State::Observed(effect))
            );
        }
    }
    for lang in [en, it] {
        let copy = lang.publication();
        assert_ne!(copy.automatic, copy.manual);
        assert_ne!(copy.publish, copy.refresh);
    }
}

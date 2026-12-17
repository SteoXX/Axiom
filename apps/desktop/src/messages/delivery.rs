use super::Language;

pub(crate) struct DeliveryMessages {
    pub heading: &'static str,
    pub repository: &'static str,
    pub base: &'static str,
    pub head_branch: &'static str,
    pub head_commit: &'static str,
    pub note: &'static str,
    pub title: &'static str,
    pub invalid_fields: &'static str,
    pub authorization: &'static str,
    pub publish: &'static str,
    pub publishing: &'static str,
    pub push_unconfirmed: &'static str,
    pub creation_unconfirmed: &'static str,
    pub pending_help: &'static str,
    pub reconcile: &'static str,
    pub reconciling: &'static str,
    pub opened: &'static str,
    pub destination_error: &'static str,
    pub forge_error: &'static str,
    pub unconfirmed_error: &'static str,
}

impl Language {
    pub(crate) fn delivery_messages(self) -> DeliveryMessages {
        DeliveryMessages {
            heading: self.translated("Draft pull request", "Pull request in bozza"),
            repository: self.translated("GitHub repository (owner/repo)", "Repository GitHub (proprietario/repo)"),
            base: self.translated("Base branch", "Branch di destinazione"),
            head_branch: self.translated("Head branch", "Branch di origine"),
            head_commit: self.translated("Verified commit", "Commit verificato"),
            note: self.translated("Verification notes to publish (optional, up to 1,024 bytes)", "Note di verifica da pubblicare (facoltative, fino a 1.024 byte)"),
            title: self.translated("Pull request title", "Titolo della pull request"),
            invalid_fields: self.translated(
                "Enter a GitHub owner/repo, a valid base branch and a single-line title. Check the note length.",
                "Inserisci proprietario/repo su GitHub, un branch di destinazione valido e un titolo su una sola riga. Verifica la lunghezza delle note.",
            ),
            authorization: self.translated(
                "I reviewed the diff and acceptance criteria for this commit. I authorize publishing the code in this branch and opening a draft pull request in this repository against the selected base. The draft includes the title, criteria, revision, test outcome and any verification notes.",
                "Ho esaminato il diff e i criteri di accettazione di questo commit. Autorizzo la pubblicazione del codice di questo branch e l’apertura di una pull request in bozza in questo repository verso il branch di destinazione. La bozza include titolo, criteri, revisione, esito del test ed eventuali note di verifica.",
            ),
            publish: self.translated("Push & open draft PR", "Pubblica il branch e apri la bozza"),
            publishing: self.translated("Publishing the verified candidate", "Pubblicazione del candidato verificato"),
            push_unconfirmed: self.translated("Branch push unconfirmed", "Pubblicazione del branch da confermare"),
            creation_unconfirmed: self.translated("Draft pull request unconfirmed", "Pull request in bozza da confermare"),
            pending_help: self.translated(
                "Reconcile the saved operation to check its original branch and pull request. Axiom may finish the draft using the saved authorization once it confirms the push.",
                "Verifica l’operazione salvata per controllare il branch e la pull request originali. Una volta confermata la pubblicazione del branch, Axiom può completare la bozza con l’autorizzazione salvata.",
            ),
            reconcile: self.translated("Reconcile delivery", "Verifica la pubblicazione"),
            reconciling: self.translated("Checking the original delivery", "Controllo della pubblicazione originale"),
            opened: self.translated("Draft pull request opened", "Pull request in bozza aperta"),
            destination_error: self.translated(
                "GitHub repository, branch or commit could not be confirmed. Check the original destination and any existing pull request.",
                "Non è stato possibile confermare il repository GitHub, il branch o il commit. Controlla la destinazione originale e l’eventuale pull request esistente.",
            ),
            forge_error: self.translated(
                "Could not access GitHub. Check that the GitHub CLI is available, signed in and authorized for this repository.",
                "Impossibile accedere a GitHub. Controlla che la CLI di GitHub sia disponibile, autenticata e autorizzata per questo repository.",
            ),
            unconfirmed_error: self.translated(
                "GitHub did not confirm the result. Reconcile this delivery to check the original destination.",
                "GitHub non ha confermato il risultato. Verifica questa pubblicazione per controllare la destinazione originale.",
            ),
        }
    }
}

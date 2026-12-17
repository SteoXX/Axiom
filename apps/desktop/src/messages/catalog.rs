use super::Language;
use axiom_engine::catalog::Error;

impl Language {
    pub(crate) fn catalog_error(self, error: Error) -> &'static str {
        match error {
            Error::Name => self.translated("Enter a short project name.", "Inserisci un nome breve per il progetto."),
            Error::Reference => self.translated("Check the T3 reference or local project UUID.", "Verifica il riferimento T3 o l’UUID del progetto locale."),
            Error::Duplicate => self.translated("This name, T3 ID or repository is already registered. Check archived projects too.", "Questo nome, ID T3 o repository è già registrato. Controlla anche i progetti archiviati."),
            Error::Base => self.translated("Enter a valid base branch name.", "Inserisci un nome valido per il branch di base."),
            Error::Checks => self.translated("Enter 1–32 commands with balanced quotes, one per line.", "Inserisci da 1 a 32 comandi con virgolette bilanciate, uno per riga."),
            Error::Checkout => self.translated("Enter an absolute path to a Git checkout and check that Git is available.", "Inserisci il percorso assoluto di un checkout Git e verifica che Git sia disponibile."),
            Error::Busy => self.translated("Active work blocks this change. Refresh and reopen the run.", "Il lavoro in corso impedisce la modifica. Aggiorna e riapri l’esecuzione."),
            Error::Archived => self.translated("Restore this project to edit it.", "Ripristina il progetto per modificarlo."),
            Error::Stale => self.translated("The workspace changed. Refresh before editing.", "L’area di lavoro è cambiata. Aggiorna prima di modificare."),
            Error::Storage => self.translated("Cannot read or save the catalog. Check the local profile.", "Impossibile leggere o salvare il catalogo. Controlla il profilo locale."),
            Error::NewerSchema => self.translated("This profile needs a newer Axiom version.", "Questo profilo richiede una versione più recente di Axiom."),
        }
    }
}

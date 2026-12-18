use super::*;

impl Language {
    pub(crate) fn routing_mode(self, mode: Mode) -> &'static str {
        match mode {
            Mode::Automatic => self.translated("Automatic", "Automatico"),
            Mode::Economy => self.translated("Economy", "Risparmio"),
            Mode::Balanced => self.translated("Balanced", "Bilanciato"),
            Mode::Performance => self.translated("Performance", "Prestazioni"),
            Mode::MaximumQuality => self.translated("Maximum quality", "Massima qualità"),
            Mode::Custom => self.translated("Custom", "Personalizzato"),
        }
    }

    pub(super) fn strategy(self, mode: Mode) -> &'static str {
        match mode {
            Mode::Automatic => self.translated("Adapt to the task. Give quality more weight for reviews and fixes.", "Adatta la scelta all’attività. Dai più peso alla qualità per revisioni e correzioni."),
            Mode::Economy => self.translated("Prefer lower comparable costs, then reliability.", "Privilegia i costi inferiori se confrontabili, poi l’affidabilità."),
            Mode::Balanced => self.translated("Give cost, time and successful outcomes equal weight.", "Dai lo stesso peso a costo, tempo e risultati positivi."),
            Mode::Performance => self.translated("Prefer faster results, then reliability.", "Privilegia i risultati più rapidi, poi l’affidabilità."),
            Mode::MaximumQuality => self.translated("Prefer proven success, then shorter times.", "Privilegia i successi documentati, poi i tempi più brevi."),
            Mode::Custom => self.translated("Only listed choices are eligible, in priority order. Explicit selections still apply.", "Sono ammesse solo le opzioni elencate, in ordine di priorità. Le scelte esplicite restano vincolanti."),
        }
    }

    pub(super) fn route_reason(self, reason: Reason) -> &'static str {
        use Reason::*;
        match reason {
            Explicit => self.translated("Selected in the request", "Scelto nella richiesta"),
            Preferred => self.translated(
                "Preferred by the agent profile",
                "Preferito dal profilo agente",
            ),
            Fallback => self.translated(
                "Allowed alternative after the preferred route was excluded",
                "Alternativa autorizzata dopo l’esclusione del modello preferito",
            ),
            Ranked => self.translated(
                "First eligible choice by score and stable order",
                "Prima scelta idonea per punteggio e ordine stabile",
            ),
            LowerRank => {
                self.translated("Eligible, ranked later", "Idoneo, con priorità inferiore")
            }
            NoEligible => self.translated("No eligible model", "Nessun modello idoneo"),
            Target => self.translated(
                "Different or unresolved target",
                "Destinazione diversa o non risolta",
            ),
            Adapter => self.translated(
                "Adapter unavailable for this target",
                "Adattatore non disponibile per la destinazione",
            ),
            Tools => self.translated(
                "Cannot enforce required permissions",
                "Impossibile applicare i permessi richiesti",
            ),
            Context => self.translated(
                "Context capacity insufficient or unknown",
                "Contesto insufficiente o sconosciuto",
            ),
            Access => self.translated("Model access denied", "Accesso al modello negato"),
            Billing => self.translated("Different billing class", "Tipo di fatturazione diverso"),
            Consent => {
                self.translated("Paid use not authorized", "Uso a pagamento non autorizzato")
            }
            Capacity => self.translated(
                "No free capacity or launch budget",
                "Capacità o budget di avvio esaurito",
            ),
            Quota => self.translated("Reported quota exhausted", "Quota dichiarata esaurita"),
            Policy => self.translated(
                "Excluded by policy or explicit selection",
                "Escluso dalle regole o dalla scelta esplicita",
            ),
            Unsupported => {
                self.translated("Unsupported for this role", "Non supportato per il ruolo")
            }
        }
    }

    pub(super) fn routing_error(self, error: Error) -> &'static str {
        match error {
            Error::Stale => self.translated(
                "Policy changed in another window. Refresh to load it.",
                "Regole modificate in un’altra finestra. Aggiorna per ricaricarle.",
            ),
            Error::Invalid => self.translated(
                "Add at least one model to the ordered list.",
                "Aggiungi almeno un modello all’elenco ordinato.",
            ),
            Error::Missing => {
                self.translated("The project is unavailable.", "Progetto non disponibile.")
            }
            Error::Storage => self.translated(
                "Cannot verify the routing data.",
                "Impossibile verificare i dati di instradamento.",
            ),
        }
    }

    pub(super) fn measure(self, metric: Option<Measurement>, unit: &str) -> String {
        match metric {
            Some(m) => {
                let origin = match m.source {
                    Source::Provider => self.translated("provider", "fornitore"),
                    Source::History => self.translated("history", "cronologia"),
                    Source::Project => self.translated("project", "progetto"),
                };
                let age = match m.age_secs {
                    Some(age) => format!(
                        "{age} s {}",
                        self.translated("old at selection", "di età alla scelta")
                    ),
                    None => self.translated("Age unknown", "Età sconosciuta").to_owned(),
                };
                format!("{} {unit} · {origin} · {age}", m.value)
            }
            None => self.route_unknown().into(),
        }
    }

    pub(super) fn route_unknown(self) -> &'static str {
        self.translated("Unknown", "Sconosciuto")
    }
    pub(super) fn availability(self, value: Option<bool>) -> &'static str {
        match value {
            Some(true) => self.translated("Available", "Disponibile"),
            Some(false) => self.translated("Unavailable", "Non disponibile"),
            None => self.route_unknown(),
        }
    }
}

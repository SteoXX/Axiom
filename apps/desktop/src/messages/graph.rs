use super::Language;
use axiom_engine::planning::Role;

pub(crate) struct GraphLabels {
    pub graph: &'static str,
    pub list: &'static str,
    pub fit: &'static str,
    pub zoom_in: &'static str,
    pub zoom_out: &'static str,
    pub after: &'static str,
    pub first: &'static str,
    pub invalid: &'static str,
}

impl Language {
    pub(crate) fn graph(self) -> GraphLabels {
        let tr = |a, b| self.translated(a, b);
        GraphLabels {
            graph: tr("Graph", "Grafo"),
            list: tr("Task list", "Elenco attività"),
            fit: tr("Fit", "Adatta"),
            zoom_in: tr("Zoom in", "Ingrandisci"),
            zoom_out: tr("Zoom out", "Riduci"),
            after: tr("After", "Dopo"),
            first: tr("No dependencies", "Nessuna dipendenza"),
            invalid: tr(
                "Resolve dependencies to view the graph.",
                "Correggi le dipendenze per visualizzare il grafo.",
            ),
        }
    }

    pub(crate) fn graph_role(self, role: Role) -> &'static str {
        match role {
            Role::Developer => self.translated("Developer", "Sviluppo"),
            Role::Integrator => self.translated("Integrator", "Integrazione"),
            Role::Verifier => self.translated("Verifier", "Verifica"),
        }
    }
}

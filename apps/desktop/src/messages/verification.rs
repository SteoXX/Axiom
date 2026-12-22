use super::Language;
use axiom_infrastructure::verification::{Block, Failure, ResultKind, Stage};

pub(crate) struct Labels {
    pub title: &'static str,
    pub opt_in: &'static str,
    pub revoke_help: &'static str,
    pub authorize: &'static str,
    pub offline: &'static str,
    pub authorization: &'static str,
    pub submitting: &'static str,
    pub accepted: &'static str,
    pub action_error: &'static str,
    pub limits: &'static str,
    pub limits_help: &'static str,
    pub used: &'static str,
    pub remaining: &'static str,
    pub retained: &'static str,
    pub recheck: &'static str,
    pub retry: &'static str,
    pub verifier_attempts: &'static str,
    pub control: &'static str,
    pub diagnostic: &'static str,
}

impl Language {
    pub(crate) fn verification(self) -> Labels {
        let tr = |a, b| self.translated(a, b);
        Labels {
            title: tr("Repair verification", "Verifica della correzione"),
            opt_in: tr(
                "Also authorize automatic corrections after failed integrated checks, using this write scope and the limits below.",
                "Autorizza anche correzioni automatiche dopo verifiche integrate fallite, entro questo ambito di scrittura e i limiti indicati.",
            ),
            revoke_help: tr(
                "Includes rechecks and independent review. Revoke in Pipeline.",
                "Include nuove verifiche e revisione indipendente. Puoi revocare il consenso in Pipeline.",
            ),
            offline: tr(
                "Recovery requires an available T3 Code worker.",
                "Il recupero richiede un worker T3 Code disponibile.",
            ),
            authorize: tr("Authorize recovery", "Autorizza recupero"),
            authorization: tr(
                "Authorize corrections via T3 Code on this retained candidate, within the original write scope and remaining limits. Axiom reruns the registered checks and requests independent review. Delivery requires separate approval.",
                "Autorizza correzioni tramite T3 Code sul candidato conservato, entro l’ambito di scrittura originale e i limiti residui. Axiom riesegue le verifiche registrate e richiede una revisione indipendente. La consegna richiede un’autorizzazione separata.",
            ),
            submitting: tr(
                "Following recovery in Pipeline…",
                "Recupero in corso in Pipeline…",
            ),
            accepted: tr(
                "See the latest recovery status in Pipeline.",
                "Consulta lo stato aggiornato del recupero in Pipeline.",
            ),
            action_error: tr(
                "Check the original run and its latest evidence before taking another action.",
                "Controlla l’esecuzione originale e le evidenze aggiornate prima di procedere.",
            ),
            limits: tr("Recovery limits", "Limiti di recupero"),
            limits_help: tr(
                "Recovery after failed integrated checks uses the repair cycle limit and the attempt limit for each problem.",
                "Il recupero dopo verifiche integrate fallite usa il limite di cicli di correzione e quello di tentativi per ogni problema.",
            ),
            used: tr("used", "utilizzati"),
            remaining: tr("remaining", "residui"),
            retained: tr("Candidate revision", "Revisione del candidato"),
            recheck: tr(
                "Check worker availability",
                "Verifica disponibilità del worker",
            ),
            retry: tr("Retry integrated checks", "Riprova verifiche integrate"),
            verifier_attempts: tr("Verifier attempts", "Tentativi del verificatore"),
            control: tr("Registered check", "Verifica registrata"),
            diagnostic: tr("Check output", "Output della verifica"),
        }
    }

    pub(crate) fn worker_claim(
        self,
        claim: axiom_engine::defects::WorkerDisposition,
    ) -> &'static str {
        use axiom_engine::defects::WorkerDisposition::*;
        match claim {
            Addressed => self.translated(
                "Worker reports a fix",
                "Il worker dichiara di aver corretto il difetto",
            ),
            Unresolved => self.translated(
                "Worker reports an unresolved defect",
                "Il worker segnala un difetto irrisolto",
            ),
            Unverified => self.translated("Unverified by the worker", "Non verificato dal worker"),
        }
    }

    pub(crate) fn verification_stage(self, stage: Stage) -> &'static str {
        let tr = |a, b| self.translated(a, b);
        match stage {
            Stage::Worker => tr("Worker", "Worker"),
            Stage::WorkerComplete => tr("Worker completed", "Worker completato"),
            Stage::TaskCheck => tr("Task verification", "Verifica dell’attività"),
            Stage::Integrated => tr("Integrated verification", "Verifica integrata"),
            Stage::Failed => tr("Verification failed", "Verifica fallita"),
            Stage::CorrectionPlanned => tr("Correction planned", "Correzione pianificata"),
            Stage::Correcting => tr("Correction in progress", "Correzione in corso"),
            Stage::Review => self.inspection().title,
            Stage::Intervention => tr("Intervention required", "Intervento necessario"),
            Stage::Exhausted => tr("Budget exhausted", "Budget esaurito"),
            Stage::Ready => tr("Deliverable candidate", "Candidato consegnabile"),
        }
    }

    pub(crate) fn verification_failure(self, failure: Failure) -> &'static str {
        let tr = |a, b| self.translated(a, b);
        match failure {
            Failure::Environment => tr(
                "Environment or infrastructure problem",
                "Problema di ambiente o infrastruttura",
            ),
            Failure::Transient => tr("Transient problem", "Problema transitorio"),
            Failure::Functional => tr(
                "Reproduced functional defect",
                "Difetto funzionale riprodotto",
            ),
            Failure::Regression => tr(
                "Previously passing check now fails",
                "Errore in una verifica già superata",
            ),
            Failure::Inconclusive => tr(
                "Inconclusive or invalid assertion",
                "Asserzione inconcludente o non valida",
            ),
            Failure::Build => tr(
                "Build, lint or test failure",
                "Errore di compilazione, lint o test",
            ),
            Failure::Uncertain => tr(
                "Uncertain outcome. Inspect the original operation.",
                "Esito incerto. Controlla l’operazione originale.",
            ),
        }
    }

    pub(crate) fn verification_block(self, block: Block) -> &'static str {
        let tr = |a, b| self.translated(a, b);
        match block {
            Block::ProfileBudget => tr(
                "The agent profile has insufficient budget for another correction and review.",
                "Il budget del profilo agente non basta per un’altra correzione e revisione.",
            ),
            Block::Budget => self.verification_stage(Stage::Exhausted),
            Block::Revoked => tr(
                "Recovery authorization was revoked.",
                "L’autorizzazione al recupero è stata revocata.",
            ),
            Block::Expired => tr(
                "Recovery authorization expired.",
                "L’autorizzazione al recupero è scaduta.",
            ),
            Block::Stale => tr(
                "The candidate revision or evidence changed.",
                "La revisione del candidato o le evidenze sono cambiate.",
            ),
            Block::Policy => tr(
                "Recovery is blocked by the current policy or profile.",
                "I criteri o il profilo attuali bloccano il recupero.",
            ),
            Block::Evidence => tr(
                "Inspect the original check evidence before continuing.",
                "Controlla le evidenze della verifica originale prima di continuare.",
            ),
            Block::Paused => tr("New starts are paused.", "I nuovi avvii sono sospesi."),
            Block::Cancelled => tr("The run was cancelled.", "L’esecuzione è stata annullata."),
            Block::Context => tr(
                "The complete context does not fit the worker request.",
                "Il contesto completo supera i limiti della richiesta al worker.",
            ),
        }
    }

    pub(crate) fn verification_result(self, outcome: ResultKind) -> &'static str {
        match outcome {
            ResultKind::Passed => self.translated("Passed", "Superata"),
            ResultKind::Failed(failure) => self.verification_failure(failure),
            ResultKind::Unverified => self.translated("Unverified", "Non verificata"),
        }
    }
}

#[test]
fn verification_localizes_recovery_and_candidate_states() {
    let en = Language::English;
    let it = Language::Italian;
    for stage in [
        Stage::WorkerComplete,
        Stage::TaskCheck,
        Stage::Integrated,
        Stage::Failed,
        Stage::CorrectionPlanned,
        Stage::Correcting,
        Stage::Review,
        Stage::Intervention,
        Stage::Exhausted,
        Stage::Ready,
    ] {
        assert_ne!(en.verification_stage(stage), it.verification_stage(stage));
    }
    for failure in [
        Failure::Environment,
        Failure::Transient,
        Failure::Functional,
        Failure::Regression,
        Failure::Inconclusive,
        Failure::Build,
        Failure::Uncertain,
    ] {
        assert_ne!(
            en.verification_failure(failure),
            it.verification_failure(failure)
        );
    }
}

impl Language {
    pub(crate) fn profile_control_title(self, id: &axiom_engine::planning::TaskId) -> &'static str {
        if id.to_string().starts_with("verify-integrated-") {
            self.translated("Verify integrated profile", "Verifica il profilo integrato")
        } else {
            self.translated(
                "Verify affected component",
                "Verifica il componente interessato",
            )
        }
    }

    /// The persisted scanner keeps source paths and diagnostics in one string.
    /// Translate the known description while retaining every path verbatim.
    pub(crate) fn discovery_detail(self, value: &str) -> std::borrow::Cow<'_, str> {
        use std::borrow::Cow;

        let Some((origin, detail)) = value.rsplit_once(": ") else {
            return Cow::Borrowed(value);
        };
        if self == Self::English {
            return Cow::Borrowed(value);
        }
        let label = match detail {
            "Cargo manifest" => "manifest Cargo",
            "package manifest" => "manifest del pacchetto",
            ".NET project" => "progetto .NET",
            ".NET solution" => "soluzione .NET",
            "lockfile" => "file di blocco delle dipendenze",
            "test directory" => "directory dei test",
            "desktop application" => "applicazione desktop",
            "backend component" => "componente backend",
            "frontend component" => "componente frontend",
            "JavaScript workspace" => "area di lavoro JavaScript",
            "GitHub Actions workflow" => "workflow GitHub Actions",
            "nested repository" => "repository annidato",
            "unreadable directory" => "directory non leggibile",
            "entry limit" => "limite di elementi raggiunto",
            "unreadable directory entry" => "elemento della directory non leggibile",
            "unsupported path" => "percorso non supportato",
            "path limit" => "limite di lunghezza del percorso raggiunto",
            "depth limit" => "limite di profondità raggiunto",
            "unavailable directory" => "directory non disponibile",
            "symlink or special file" => "collegamento simbolico o file speciale",
            "unavailable entry" => "elemento non disponibile",
            "unreadable or oversized input" => "file non leggibile o troppo grande",
            "unsupported encoding" => "codifica non supportata",
            "unsupported command" => "comando non supportato",
            "proposal limit" => "limite di proposte raggiunto",
            "ambiguous command identity" => "identità del comando ambigua",
            "unavailable verification input" => "file richiesto per la verifica non disponibile",
            "no local checks identified" => "nessuna verifica locale individuata",
            "invalid Cargo manifest" => "manifest Cargo non valido",
            "invalid package manifest" => "manifest del pacchetto non valido",
            "invalid Python manifest" => "manifest Python non valido",
            "unresolved inherited dependency" => "dipendenza ereditata non risolta",
            "unsupported workspace membership" => "appartenenza all’area di lavoro non supportata",
            "unsupported workspace member pattern" => {
                "schema dei membri dell’area di lavoro non supportato"
            }
            "unresolved local dependency" => "dipendenza locale non risolta",
            "MSBuild dependencies may be dynamic" => {
                "le dipendenze MSBuild potrebbero essere dinamiche"
            }
            "invalid MSBuild project" => "progetto MSBuild non valido",
            "invalid XML solution" => "soluzione XML non valida",
            "unresolved solution projects" => "progetti della soluzione non risolti",
            "unresolved workspace dependency" => "dipendenza dell’area di lavoro non risolta",
            "unsupported package script name" => "nome dello script del pacchetto non supportato",
            "placeholder verification script" => "script di verifica segnaposto",
            "dynamic or unsupported workflow steps" => {
                "passaggi del workflow dinamici o non supportati"
            }
            _ => return Cow::Borrowed(value),
        };
        Cow::Owned(format!("{origin} · {label}"))
    }

    pub(crate) fn profile_prerequisite(self, value: &str) -> std::borrow::Cow<'_, str> {
        use std::borrow::Cow;

        if self == Self::English {
            return Cow::Borrowed(value);
        }
        if value == "package dependencies" {
            return Cow::Borrowed("dipendenze del pacchetto");
        }
        if let Some(tool) = value.strip_suffix(" (native executable required; shell shim found)") {
            return Cow::Owned(format!(
                "{tool} (serve un eseguibile nativo, rilevato uno script di avvio)"
            ));
        }
        self.discovery_detail(value)
    }

    pub(crate) fn profile_check_name(self, check: &axiom_engine::checks::Definition) -> &str {
        if check.name.is_empty() {
            return &check.command;
        }
        if self == Self::English || check.origin == "operator" {
            return &check.name;
        }
        let origin = check.origin.split(", ").next().unwrap_or_default();
        let file = origin.rsplit('/').next().unwrap_or_default();
        match (check.name.as_str(), file) {
            ("Cargo format", "Cargo.toml") => "Formattazione con Cargo",
            ("Cargo Clippy", "Cargo.toml") => "Lint con Clippy",
            ("Cargo tests", "Cargo.toml") => "Test con Cargo",
            ("Cargo build", "Cargo.toml") => "Compilazione con Cargo",
            ("JavaScript or TypeScript syntax", _)
                if [".js", ".cjs", ".mjs", ".ts", ".cts", ".mts"]
                    .iter()
                    .any(|ext| origin.ends_with(ext)) =>
            {
                "Sintassi JavaScript o TypeScript"
            }
            (name, _)
                if [".sln", ".slnx", ".csproj", ".fsproj", ".vbproj"]
                    .iter()
                    .any(|ext| file.ends_with(ext)) =>
            {
                match name {
                    ".NET build" => "Compilazione .NET",
                    ".NET tests" => "Test .NET",
                    ".NET format" => "Formattazione .NET",
                    _ => name,
                }
            }
            (name, _)
                if origin.starts_with(".github/workflows/")
                    && name == format!("{:?}", check.kind) =>
            {
                self.check_kind(check.kind)
            }
            (name, _) => name,
        }
    }
}

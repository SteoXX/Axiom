//! Fast feedback never discharges a different criterion, candidate or input.
use super::*;
use crate::planning::contains;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    Preflight,
    Task,
    Final,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    NotApproved,
    Platform,
    Unrelated,
    Deferred,
    Prerequisite,
    Conservative,
    Affected,
    Dependency,
    Criterion,
    Regression,
    Required,
    FullSuite,
    Ui,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Coverage {
    Passed,
    Failed,
    NotRun,
    NotApplicable,
    MissingPrerequisite,
    Insufficient,
    Inconclusive,
    Stale,
}

#[derive(Default)]
pub struct Selection<'a> {
    /// Git supplies both names of a rename as deletion plus addition.
    pub paths: &'a [String],
    pub criteria: &'a [String],
    pub criterion_commands: &'a [String],
    pub regressions: &'a [String],
    pub failures: &'a [String],
}

impl Selection<'_> {
    pub fn ui(&self) -> bool {
        self.paths.iter().any(|path| {
            let path = path.to_ascii_lowercase();
            path.split('/').any(|p| {
                matches!(
                    p,
                    "desktop" | "ui" | "views" | "frontend" | "web" | "components" | "locales"
                )
            }) || path.rsplit_once('.').is_some_and(|(_, ext)| {
                matches!(
                    ext,
                    "css"
                        | "html"
                        | "tsx"
                        | "jsx"
                        | "vue"
                        | "svelte"
                        | "js"
                        | "ts"
                        | "mjs"
                        | "xaml"
                        | "razor"
                )
            })
        }) || self.criteria.iter().any(|c| {
            c.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .any(|s| {
                    matches!(
                        s,
                        "ui" | "layout"
                            | "keyboard"
                            | "accessibility"
                            | "localization"
                            | "webview"
                            | "desktop"
                    )
                })
        })
    }
}

impl Definition {
    pub fn interactive(&self) -> bool {
        matches!(self.kind, Kind::Functional | Kind::Ui | Kind::NativeSmoke)
    }

    pub fn applies_to(&self, paths: &[String]) -> bool {
        self.paths.is_empty()
            || self
                .paths
                .iter()
                .any(|a| paths.iter().any(|b| overlaps(a, b)))
    }

    fn fast(&self) -> bool {
        matches!(
            self.kind,
            Kind::StaticAnalysis | Kind::Formatting | Kind::Lint | Kind::Unit
        )
    }
}

fn overlaps(a: &str, b: &str) -> bool {
    contains(a, b) || contains(b, a)
}

impl Profile {
    /// The empty set means that narrowing is unsafe.
    fn affected(&self, paths: &[String]) -> BTreeSet<&str> {
        let mut affected = BTreeSet::new();
        if self.incomplete || self.components.is_empty() || !self.partial.is_empty() {
            return affected;
        }
        for path in paths {
            if path == "."
                || self.inputs.contains_key(path)
                || path.ends_with(".lock")
                || path.ends_with("lock.json")
                || path.ends_with("lock.yaml")
                || path.ends_with("Cargo.toml")
                || path.ends_with("package.json")
                || path.ends_with("pyproject.toml")
                || path.ends_with(".csproj")
                || path.ends_with(".sln")
                || path.ends_with(".props")
                || path.ends_with(".targets")
                || path.starts_with(".github/")
                || path.starts_with("shared/")
            {
                return BTreeSet::new();
            }
            let Some(root) = self
                .components
                .keys()
                .filter(|c| contains(c, path))
                .max_by_key(|c| c.len())
            else {
                return BTreeSet::new();
            };
            if root == "." && self.components.len() > 1 {
                return BTreeSet::new();
            }
            affected.insert(root.as_str());
        }
        loop {
            let count = affected.len();
            for (root, deps) in &self.components {
                if deps.iter().any(|d| !self.components.contains_key(d)) {
                    return BTreeSet::new();
                }
                if deps.iter().any(|d| affected.contains(d.as_str())) {
                    affected.insert(root.as_str());
                }
            }
            if affected.len() == count {
                return affected;
            }
        }
    }

    pub fn select(&self, stage: Stage, input: &Selection<'_>) -> Vec<(bool, Reason)> {
        use Reason::*;
        let affected = self.affected(input.paths);
        let ui = input.ui();
        let mut needs: BTreeSet<&CheckId> = BTreeSet::new();
        let mut rows = vec![];
        for c in self.checks.iter().rev() {
            let direct = c.applies_to(input.paths);
            let dependent = c
                .paths
                .iter()
                .any(|a| affected.iter().any(|b| *b != "." && overlaps(a, b)));
            let reason = if !c.approved {
                NotApproved
            } else if !c.compatible() {
                Platform
            } else if needs.contains(&c.id) {
                Prerequisite
            } else if input.failures.contains(&c.command) || input.regressions.contains(&c.command)
            {
                Regression
            } else if input.criterion_commands.contains(&c.command) {
                Criterion
            } else if stage == Stage::Final && c.required {
                Required
            } else if ui && c.interactive() && (direct || dependent || affected.is_empty()) {
                Ui
            } else if affected.is_empty() {
                Conservative
            } else if direct {
                Affected
            } else if dependent {
                Dependency
            } else if stage == Stage::Final {
                FullSuite
            } else {
                Unrelated
            };
            let reason = if stage == Stage::Task
                && !c.fast()
                && matches!(reason, Affected | Dependency | Ui | Conservative)
            {
                Deferred
            } else {
                reason
            };
            let selected = !matches!(reason, NotApproved | Platform | Unrelated | Deferred);
            if selected {
                needs.extend(c.dependencies.iter());
            }
            rows.push((selected, reason));
        }
        rows.reverse();
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mixed() -> Profile {
        let mut p = Profile {
            components: BTreeMap::from([
                ("core".into(), vec![]),
                ("web".into(), vec!["core".into()]),
                ("api".into(), vec!["core".into()]),
                ("docs".into(), vec![]),
            ]),
            ..Default::default()
        };
        for root in p.components.keys() {
            p.checks.push(Definition {
                id: CheckId(root.clone()),
                name: root.clone(),
                origin: "operator".into(),
                command: format!("verify {root}"),
                cwd: root.clone(),
                paths: vec![root.clone()],
                prerequisites: vec![],
                platforms: vec![],
                kind: Kind::Unit,
                dependencies: vec![],
                timeout_secs: 60,
                approved: true,
                required: true,
                availability: Availability::Available,
            });
        }
        p
    }

    #[test]
    fn deleted_and_renamed_paths_include_dependents_without_shrinking_the_final_suite() {
        let mut p = mixed();
        let select = |p: &Profile, paths: &[&str], stage| {
            let paths = paths.iter().map(|s| s.to_string()).collect::<Vec<_>>();
            p.select(
                stage,
                &Selection {
                    paths: &paths,
                    ..Default::default()
                },
            )
            .iter()
            .zip(&p.checks)
            .filter(|((yes, _), _)| *yes)
            .map(|(_, c)| c.name.clone())
            .collect::<Vec<_>>()
        };
        assert_eq!(select(&p, &["api/gone"], Stage::Task), ["api"]);
        assert_eq!(
            select(&p, &["api/old", "web/new"], Stage::Task),
            ["api", "web"]
        );
        assert_eq!(
            select(&p, &["core/file"], Stage::Task),
            ["api", "core", "web"]
        );
        assert_eq!(select(&p, &["api/file"], Stage::Final).len(), 4);
        for path in [
            "unknown",
            "api/Cargo.toml",
            "api/pnpm-lock.yaml",
            "shared/config",
            ".github/workflows/test.yml",
        ] {
            assert_eq!(select(&p, &[path], Stage::Task).len(), 4);
        }
        p.components.get_mut("web").unwrap().push("unknown".into());
        assert_eq!(select(&p, &["api/file"], Stage::Task).len(), 4);
    }

    #[test]
    fn previous_failures_and_criteria_have_priority_but_grant_no_execution_rights() {
        let mut p = mixed();
        p.checks[0].kind = Kind::Compilation;
        p.checks[3].kind = Kind::Ui;
        p.checks[3].dependencies.push(CheckId("api".into()));
        let input = Selection {
            paths: &["docs/readme".into()],
            criteria: &["keyboard layout".into()],
            criterion_commands: &["verify docs".into()],
            failures: &["verify web".into()],
            regressions: &["verify core".into()],
        };
        assert!(input.ui());
        assert_eq!(
            p.select(Stage::Task, &input),
            [
                (true, Reason::Prerequisite),
                (true, Reason::Regression),
                (true, Reason::Criterion),
                (true, Reason::Regression)
            ]
        );
        p.checks[3].approved = false;
        assert!(!p.valid());
        p.checks[3].required = false;
        p.checks[1].platforms.push("other".into());
        let rows = p.select(Stage::Final, &input);
        assert_eq!(rows[1], (false, Reason::Platform));
        assert_eq!(rows[3], (false, Reason::NotApproved));
        assert!(p.valid());
        p.incomplete = true;
        assert!(!p.valid());
    }
}

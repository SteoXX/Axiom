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

use super::*;
use crate::implementation::TestCommand;
use petgraph::{Direction, algo::toposort, graph::DiGraph};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Invalid {
    Input,
    InvalidChoices,
    ForeignProject,
    UnsupportedTarget,
    Repository(RepositoryId),
    Scope(RepositoryId),
    Capability(RepositoryId),
    EmptyField,
    TaskCount,
    WorkerContext(TaskId),
    DuplicateTask(TaskId),
    Dependency(TaskId),
    Cycle,
    MissingJoin,
    ConflictingScopes(TaskId, TaskId),
    Contradiction(TaskId),
    Check(TaskId),
    UncoveredCriterion(u16),
}

fn unique<T: Ord>(items: &[T]) -> bool {
    items.len() == items.iter().collect::<BTreeSet<_>>().len()
}

// A scope is a portable repository-relative prefix, never a host path or
// glob. At execution time a worker still needs real checkout containment.
pub(crate) fn area(path: &str) -> bool {
    path == "."
        || (valid_input(path)
            && path.split('/').all(|part| {
                !part.is_empty()
                    && !part.ends_with(['.', ' '])
                    && !part.eq_ignore_ascii_case(".git")
                    && !part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
                    && !part.contains(char::is_control)
            }))
}

pub(crate) fn contains(root: &str, path: &str) -> bool {
    root == "." || root == path || path.strip_prefix(root).is_some_and(|s| s.starts_with('/'))
}

fn permitted(roots: &[String], paths: &[String]) -> bool {
    unique(paths)
        && paths
            .iter()
            .all(|p| area(p) && roots.iter().any(|r| contains(r, p)))
}

pub(crate) fn collides(a: &Scope, b: &Scope) -> bool {
    a.repository == b.repository
        && a.write.iter().any(|x| {
            b.write.iter().chain(&b.read).any(|y| {
                let (x, y) = (x.to_lowercase(), y.to_lowercase());
                contains(&x, &y) || contains(&y, &x)
            })
        })
}

impl Input {
    pub fn validate(&self) -> Result<(), Invalid> {
        use Capability::*;
        if ProjectId::parse(&self.project.to_string()).is_err()
            || !valid_input(&self.brief)
            || self.criteria.is_empty()
            || self.criteria.len() > u16::MAX as usize
            || self.criteria.iter().any(|c| !valid_input(c))
            || self.repositories.is_empty()
        {
            return Err(Invalid::Input);
        }
        let mut ids = BTreeSet::new();
        for r in &self.repositories {
            if r.project != self.project {
                return Err(Invalid::ForeignProject);
            }
            if r.target != Target::Local {
                return Err(Invalid::UnsupportedTarget);
            }
            if !ids.insert(r.id)
                || !valid_input(&r.conventions)
                || r.commands.iter().any(|s| TestCommand::parse(s).is_err())
            {
                return Err(Invalid::Repository(r.id));
            }
            if r.read.is_empty()
                || !unique(&r.read)
                || !r.read.iter().all(|s| area(s))
                || !permitted(&r.read, &r.write)
            {
                return Err(Invalid::Scope(r.id));
            }
            if !unique(&r.capabilities)
                || !r.capabilities.contains(&Read)
                || (!r.write.is_empty() && !r.capabilities.contains(&Write))
            {
                return Err(Invalid::Capability(r.id));
            }
        }
        Ok(())
    }

    pub(super) fn repository(&self, id: RepositoryId) -> Result<&Repository, Invalid> {
        self.repositories
            .iter()
            .find(|r| r.id == id)
            .ok_or(Invalid::Repository(id))
    }
}

impl Task {
    fn validate(&self, input: &Input, covered: &mut [bool]) -> Result<(), Invalid> {
        use Capability::*;
        if !valid_input(&self.title)
            || !valid_input(&self.objective)
            || self.outputs.is_empty()
            || self.outputs.iter().any(|o| !valid_input(o))
        {
            return Err(Invalid::EmptyField);
        }
        if self.project != input.project {
            return Err(Invalid::ForeignProject);
        }
        if self.target != Target::Local {
            return Err(Invalid::UnsupportedTarget);
        }
        let writes = self.scopes.iter().any(|s| !s.write.is_empty());
        if self.scopes.is_empty()
            || !unique(&self.capabilities)
            || !self.capabilities.contains(&Read)
            || !self.capabilities.contains(&Check)
            || self.capabilities.contains(&Write) != writes
            || (self.role == Role::Verifier && writes)
            || (self.role == Role::Developer && !writes)
        {
            return Err(Invalid::Contradiction(self.id.clone()));
        }
        let mut repos = BTreeSet::new();
        for scope in &self.scopes {
            let repo = input.repository(scope.repository)?;
            if !repos.insert(repo.id)
                || scope.read.is_empty()
                || !permitted(&repo.read, &scope.read)
                || !permitted(&repo.write, &scope.write)
                || !permitted(&scope.read, &scope.write)
            {
                return Err(Invalid::Scope(repo.id));
            }
        }
        if self.checks.is_empty() {
            return Err(Invalid::Check(self.id.clone()));
        }
        for check in &self.checks {
            let index = usize::from(check.criterion.get() - 1);
            if !repos.contains(&check.repository) || index >= covered.len() {
                return Err(Invalid::Check(self.id.clone()));
            }
            let repo = input.repository(check.repository)?;
            if !repo.capabilities.contains(&Check) {
                return Err(Invalid::Capability(repo.id));
            }
            if !repo.commands.contains(&check.command) {
                return Err(Invalid::Check(self.id.clone()));
            }
            covered[index] = true;
        }
        Ok(())
    }
}

impl Proposal {
    pub fn validate(&self, input: &Input) -> Result<(), Invalid> {
        input.validate()?;
        let (rationale, tasks) = match self {
            Self::Options(q) => {
                return if q.valid() && !q.choices.is_empty() {
                    Ok(())
                } else {
                    Err(Invalid::InvalidChoices)
                };
            }
            Self::Clarify { question, reason } => {
                return if valid_input(question) && valid_input(reason) {
                    Ok(())
                } else {
                    Err(Invalid::EmptyField)
                };
            }
            Self::Plan { rationale, tasks }
            | Self::Assessed {
                rationale, tasks, ..
            } => (rationale, tasks),
        };
        if !valid_input(rationale) {
            return Err(Invalid::EmptyField);
        }
        if !(1..=64).contains(&tasks.len()) || (input.single_task && tasks.len() != 1) {
            return Err(Invalid::TaskCount);
        }
        let mut covered = vec![false; input.criteria.len()];
        let mut graph = DiGraph::new();
        let mut indices = BTreeMap::new();
        for task in tasks {
            if indices.insert(&task.id, graph.add_node(task)).is_some() {
                return Err(Invalid::DuplicateTask(task.id.clone()));
            }
            task.validate(input, &mut covered)?;
        }
        if let Some(i) = covered.iter().position(|ok| !ok) {
            return Err(Invalid::UncoveredCriterion((i + 1) as u16));
        }
        for task in tasks {
            if !unique(&task.dependencies) {
                return Err(Invalid::Dependency(task.id.clone()));
            }
            for dep in &task.dependencies {
                let from = indices
                    .get(dep)
                    .ok_or_else(|| Invalid::Dependency(dep.clone()))?;
                graph.add_edge(*from, indices[&task.id], ());
            }
        }
        let order = toposort(&graph, None).map_err(|_| Invalid::Cycle)?;
        // One final result. Every node of a finite DAG with one sink reaches it.
        if graph.externals(Direction::Outgoing).count() != 1 {
            return Err(Invalid::MissingJoin);
        }
        // A 64-task cap makes transitive ordering fit in one mask per node.
        let mut ancestors = vec![0_u64; tasks.len()];
        for node in order {
            for dep in graph.neighbors_directed(node, Direction::Incoming) {
                ancestors[node.index()] |= ancestors[dep.index()] | (1 << dep.index());
            }
        }
        for (i, a) in tasks.iter().enumerate() {
            for (j, b) in tasks.iter().enumerate().take(i) {
                if ancestors[i] & (1 << j) == 0
                    && ancestors[j] & (1 << i) == 0
                    && a.scopes
                        .iter()
                        .any(|x| b.scopes.iter().any(|y| collides(x, y) || collides(y, x)))
                {
                    return Err(Invalid::ConflictingScopes(a.id.clone(), b.id.clone()));
                }
            }
        }
        Ok(())
    }
}

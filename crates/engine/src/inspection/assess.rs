use super::*;
use std::collections::BTreeSet;

impl Candidate {
    /// Infrastructure also revalidates the live Git sources, checked copies
    /// and schedule. This verifies the links inside the frozen packet.
    pub fn validate(&self) -> Result<(), Error> {
        use planning::review::Disposition::{Approved, Automatic};
        self.plan
            .validate(&self.input)
            .map_err(|_| Error::InvalidCandidate)?;
        if self.run != self.input.run
            || self.sequence <= 0
            || !matches!(self.plan.disposition, Approved | Automatic)
            || self.changes.values().all(|c| c.diff.is_empty())
            || self
                .vector
                .keys()
                .any(|id| !self.input.repositories.iter().any(|r| r.id == *id))
        {
            return Err(Error::InvalidCandidate);
        }
        for task in &self.plan.tasks {
            if !self.operations.contains_key(&task.id)
                || !self.plan.endorsements.contains_key(&task.id)
                || task.scopes.iter().any(|scope| {
                    !scope.write.is_empty() && !self.changes.contains_key(&scope.repository)
                })
                || task.checks.iter().any(|check| {
                    !self
                        .checks
                        .iter()
                        .any(|c| c.owner == task.id && &c.check == check)
                })
            {
                return Err(Error::InvalidCandidate);
            }
        }
        for result in &self.checks {
            let task = self.task(&result.owner)?;
            if result.exit != 0
                || !task.checks.contains(&result.check)
                || result.vector.len() != task.scopes.len()
                || task.scopes.iter().any(|s| {
                    !result.vector.contains_key(&s.repository)
                        || self.vector.get(&s.repository) != result.vector.get(&s.repository)
                })
            {
                return Err(Error::InvalidCandidate);
            }
        }
        for (repo, change) in &self.changes {
            let tip = self.vector.get(repo).ok_or(Error::InvalidCandidate)?;
            if &change.base == tip
                || change.commits.last() != Some(tip)
                || change.diff.is_empty() != change.owners.is_empty()
                || (change.diff.is_empty() && change.commits.len() < 2)
            {
                return Err(Error::InvalidCandidate);
            }
            let headers = change
                .diff
                .lines()
                .filter(|line| line.starts_with("diff --git "))
                .collect::<BTreeSet<_>>();
            if headers.len() != change.owners.len() {
                return Err(Error::InvalidCandidate);
            }
            for (path, owner) in &change.owners {
                let allowed = self.task(owner)?.scopes.iter().any(|scope| {
                    scope.repository == *repo
                        && scope.write.iter().any(|r| planning::contains(r, path))
                });
                if !allowed
                    || path.contains(char::is_control)
                    || path.split('/').any(|p| matches!(p, "" | "." | ".."))
                    || !headers.contains(header(path).as_str())
                {
                    return Err(Error::InvalidCandidate);
                }
            }
        }
        Ok(())
    }

    fn task(&self, id: &TaskId) -> Result<&planning::Task, Error> {
        self.plan
            .tasks
            .iter()
            .find(|t| t.id == *id)
            .ok_or(Error::InvalidCandidate)
    }

    fn decisions(&self, report: &Report) -> Result<BTreeSet<u16>, Error> {
        if report.vector != self.vector {
            return Err(Error::Stale);
        }
        let count = self.input.criteria.len();
        let mut seen = BTreeSet::new();
        let mut unmet = BTreeSet::new();
        for d in &report.criteria {
            if !seen.insert(d.criterion)
                || !self.checks.iter().any(|c| {
                    c.check.criterion.get() == d.criterion && c.check.command == d.evidence
                })
            {
                return Err(Error::InvalidInput);
            }
            if !d.met {
                unmet.insert(d.criterion);
            }
        }
        if seen.len() != count {
            return Err(Error::InvalidInput);
        }
        Ok(unmet)
    }

    fn finding(&self, item: Observation, unmet: &BTreeSet<u16>) -> Result<Finding, Error> {
        let change = self
            .changes
            .get(&item.repository)
            .ok_or(Error::InvalidInput)?;
        let owner = change.owners.get(&item.path).ok_or(Error::InvalidInput)?;
        if !planning::valid_input(&item.description)
            || !planning::valid_input(&item.impact)
            || !change.cites(&item.path, &item.evidence)
            || item
                .criterion
                .is_some_and(|n| n == 0 || usize::from(n) > self.input.criteria.len())
        {
            return Err(Error::InvalidInput);
        }
        let unmet = item.criterion.is_some_and(|n| unmet.contains(&n));
        let disposition = if !unmet && item.severity < Severity::Medium {
            Disposition::Informational
        } else if item.disputed {
            Disposition::Disputed
        } else {
            Disposition::Confirmed
        };
        // One repair unit per behavior class and acceptance scenario in a
        // changed file. Only frozen input identifiers and enum values enter
        // the key. Zero denotes a regression outside the numbered criteria.
        let key = ProblemId::parse(&format!(
            "{} · {} · {:?} · {}",
            item.repository,
            item.path,
            item.kind,
            item.criterion.unwrap_or(0)
        ))
        .map_err(|_| Error::InvalidInput)?;
        Ok(Finding {
            key,
            severity: item.severity,
            description: item.description,
            impact: item.impact,
            evidence: item.evidence,
            repository: item.repository,
            path: item.path,
            owner: owner.clone(),
            sha: self.vector[&item.repository].clone(),
            criterion: item.criterion,
            kind: item.kind,
            unmet,
            disposition,
        })
    }
}

fn header(path: &str) -> String {
    format!("diff --git a/{path} b/{path}")
}

impl Change {
    fn hunk_lines(&self, path: &str) -> impl Iterator<Item = &str> {
        let expected = header(path);
        self.diff
            .lines()
            .skip_while(move |line| *line != expected)
            .skip(1)
            .take_while(|line| !line.starts_with("diff --git "))
            .skip_while(|line| !line.starts_with("@@ "))
            .filter(|line| line.starts_with(['+', '-', ' ']))
    }

    fn cites(&self, path: &str, evidence: &str) -> bool {
        planning::valid_input(evidence)
            && evidence.starts_with(['+', '-'])
            && self.hunk_lines(path).any(|line| line == evidence)
    }
}

impl Finding {
    fn cites_repair(&self, previous: &Change, current: &Change, evidence: &str) -> bool {
        // Deleting an earlier addition can leave no new +/- line in the
        // cumulative patch. Accept its inverse only for an unambiguous prior
        // citation, with no surviving copy in the current text hunks.
        if let Some(text) = evidence.strip_prefix('-')
            && self
                .evidence
                .lines()
                .any(|line| line.strip_prefix('+') == Some(text))
        {
            let mut matches = previous
                .hunk_lines(&self.path)
                .filter(|line| &line[1..] == text);
            let mut now = current.hunk_lines(&self.path).peekable();
            return matches.next().is_some_and(|line| line.starts_with('+'))
                && matches.next().is_none()
                && now.peek().is_some()
                && !now.any(|line| !line.starts_with('-') && &line[1..] == text);
        }
        current.cites(&self.path, evidence) && !previous.cites(&self.path, evidence)
    }

    fn merge(&mut self, other: Self) {
        // The budget counts one unit, but the owner needs every reproduction
        // and its corresponding impact and citation in the same order.
        if other.disposition == Disposition::Confirmed {
            self.disposition = Disposition::Confirmed;
        }
        self.severity = self.severity.max(other.severity);
        for (field, extra) in [
            (&mut self.description, other.description),
            (&mut self.impact, other.impact),
            (&mut self.evidence, other.evidence),
        ] {
            field.push('\n');
            field.push_str(&extra);
        }
    }

    fn resolve(&self, packet: &Packet, evidence: String) -> Result<Self, Error> {
        let candidate = &packet.candidate;
        let previous = packet
            .prior_changes
            .get(&self.repository)
            .filter(|c| c.commits.last() == Some(&self.sha) && c.owners.contains_key(&self.path))
            .ok_or(Error::InvalidInput)?;
        let sha = candidate
            .vector
            .get(&self.repository)
            .ok_or(Error::InvalidCandidate)?;
        let change = candidate
            .changes
            .get(&self.repository)
            .ok_or(Error::InvalidInput)?;
        if change.base != previous.base {
            return Err(Error::InvalidInput);
        }
        // Both patches are relative to the original base. A different SHA
        // does not establish that the quoted line was part of the repair.
        let cited = if change.owners.contains_key(&self.path) {
            self.cites_repair(previous, change, &evidence)
        } else {
            candidate.checks.iter().any(|c| {
                c.check.command == evidence
                    && c.vector.get(&self.repository) == Some(sha)
                    && self.criterion.is_none_or(|n| c.check.criterion.get() == n)
            })
        };
        if !cited || sha == &self.sha {
            return Err(Error::InvalidInput);
        }
        Ok(Self {
            sha: sha.clone(),
            disposition: Disposition::Resolved,
            evidence,
            unmet: false,
            ..self.clone()
        })
    }
}

/// Only the contested observations are subject to a human decision.
/// After confirmation both sets can share one repair brief and one charge.
pub fn decide_finding(
    findings: &mut Vec<Finding>,
    key: &ProblemId,
    confirm: bool,
) -> Result<(), Error> {
    let index = findings
        .iter()
        .position(|f| &f.key == key && f.disposition == Disposition::Disputed)
        .ok_or(Error::Stale)?;
    if !confirm {
        if findings[index].unmet {
            return Err(Error::InvalidInput);
        }
        findings[index].disposition = Disposition::Dismissed;
        return Ok(());
    }
    let mut confirmed = findings.remove(index);
    confirmed.disposition = Disposition::Confirmed;
    if let Some(previous) = findings.iter_mut().find(|f| {
        &f.key == key
            && matches!(
                f.disposition,
                Disposition::Confirmed | Disposition::Informational
            )
    }) {
        if confirmed.severity > previous.severity {
            std::mem::swap(previous, &mut confirmed);
        }
        previous.merge(confirmed);
    } else {
        findings.insert(index, confirmed);
    }
    Ok(())
}

impl Packet {
    pub fn assess(&self, report: Report) -> Result<Vec<Finding>, Error> {
        self.candidate.validate()?;
        let unmet = self.candidate.decisions(&report)?;
        // The dispute has its own evidence and decision, but the same budget key.
        let mut findings = BTreeMap::<(ProblemId, bool), Finding>::new();
        let mut observations = report.findings;
        observations.sort_unstable();
        observations.dedup();
        // Put the highest-severity reproductions first in bounded worker briefs.
        for item in observations.into_iter().rev() {
            let finding = self.candidate.finding(item, &unmet)?;
            let key = (
                finding.key.clone(),
                finding.disposition == Disposition::Disputed,
            );
            if let Some(first) = findings.get_mut(&key) {
                first.merge(finding);
            } else {
                findings.insert(key, finding);
            }
        }
        if unmet
            .iter()
            .any(|n| !findings.values().any(|f| f.criterion == Some(*n)))
        {
            return Err(Error::InvalidInput);
        }
        for resolution in report.resolutions {
            let prior = self
                .prior
                .iter()
                .filter(|f| {
                    f.key == resolution.key
                        && !matches!(
                            f.disposition,
                            Disposition::Resolved | Disposition::Dismissed
                        )
                })
                .max_by_key(|f| (f.blocking(), f.severity))
                .ok_or(Error::InvalidInput)?;
            if findings.keys().any(|(key, _)| *key == resolution.key)
                || prior.criterion.is_some_and(|n| unmet.contains(&n))
            {
                return Err(Error::InvalidInput);
            }
            findings.insert(
                (resolution.key, false),
                prior.resolve(self, resolution.evidence)?,
            );
        }
        // A dispute alone cannot replace a confirmed blocker. Keep the highest
        // severity until a verified fix, even when a repeat is rated lower.
        for prior in self.prior.iter().filter(|f| f.blocking()) {
            let next = findings
                .get_mut(&(prior.key.clone(), false))
                .ok_or(Error::InvalidInput)?;
            if !next.blocking() && next.disposition != Disposition::Resolved {
                return Err(Error::InvalidInput);
            }
            next.severity = next.severity.max(prior.severity);
        }
        Ok(findings.into_values().collect())
    }
}

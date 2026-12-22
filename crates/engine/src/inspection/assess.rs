use super::*;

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
            if change.diff.contains('\0')
                || change.diff.lines().any(|line| {
                    line.starts_with("Binary files ")
                        || line == "GIT binary patch"
                        || line.starts_with("Submodule ")
                        || matches!(
                            line,
                            "old mode 160000"
                                | "new mode 160000"
                                | "new file mode 160000"
                                | "deleted file mode 160000"
                        )
                        || line.starts_with("index ") && line.ends_with(" 160000")
                })
            {
                return Err(Error::UnsupportedPatch);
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
                    !self.plan.independent_control(&c.owner, &c.check)
                        && c.check.criterion.get() == d.criterion
                        && c.check.command == d.evidence
                        && self
                            .plan
                            .repair_criteria
                            .as_ref()
                            .is_none_or(|criteria| criteria.iter().any(|row| row.check == c.check))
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
            blocking_evidence: BTreeSet::new(),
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

pub(super) fn header(path: &str) -> String {
    format!("diff --git a/{path} b/{path}")
}

pub(super) fn mode_line(evidence: &str) -> bool {
    matches!(
        evidence.rsplit_once(' '),
        Some((
            "old mode" | "new mode" | "new file mode" | "deleted file mode",
            "100644" | "100755" | "120000"
        ))
    )
}

impl Change {
    fn file_lines(&self, path: &str) -> impl Iterator<Item = &str> {
        let expected = header(path);
        self.diff
            .lines()
            .skip_while(move |line| *line != expected)
            .skip(1)
            .take_while(|line| !line.starts_with("diff --git "))
    }

    fn hunk_lines(&self, path: &str) -> impl Iterator<Item = &str> {
        self.file_lines(path)
            .skip_while(|line| !line.starts_with("@@ "))
            .filter(|line| line.starts_with(['+', '-', ' ']))
    }

    fn cites(&self, path: &str, evidence: &str) -> bool {
        if !planning::valid_input(evidence) {
            return false;
        }
        if evidence.starts_with(['+', '-']) {
            return self.hunk_lines(path).any(|line| line == evidence);
        }
        // A permission change or an empty file can have no text hunk.
        // Match only the exact Git operation, never an index or file header.
        mode_line(evidence)
            && self
                .file_lines(path)
                .take_while(|line| !line.starts_with("@@ "))
                .any(|line| line == evidence)
    }
}

impl Finding {
    fn blocking_citations(&self) -> BTreeSet<String> {
        if !self.blocking() {
            BTreeSet::new()
        } else if self.blocking_evidence.is_empty() {
            self.evidence.lines().map(String::from).collect()
        } else {
            self.blocking_evidence.clone()
        }
    }

    fn inverse(&self, evidence: &str) -> Option<String> {
        let prior = format!("+{}", evidence.strip_prefix('-')?);
        self.evidence
            .lines()
            .any(|line| line == prior)
            .then_some(prior)
    }

    fn cites_repair(&self, previous: &Change, current: &Change, evidence: &str) -> bool {
        // Deleting an earlier addition can leave no new +/- line in the
        // cumulative patch. Accept its inverse only for an unambiguous prior
        // citation, with no surviving copy in the current text hunks.
        if self.inverse(evidence).is_some() {
            let text = &evidence[1..];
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
        if self.blocking_evidence.is_empty() {
            self.blocking_evidence = self.blocking_citations();
        }
        self.blocking_evidence.extend(other.blocking_citations());
        debug_assert!(self.group() == other.group());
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

    /// Account for every distinct blocker before replacing the prior unit.
    /// A repeat can change its citation if the old line left the patch.
    /// A deletion, in contrast, proves only the removal of its exact inverse.
    fn covered(&self, current: &Change, repeat: Option<&Self>, repairs: Option<&str>) -> bool {
        let text = |line: &str| line.starts_with(['+', '-']);
        let prior = self.blocking_citations();
        if prior.is_empty() {
            return repeat.is_none()
                && repairs.is_some_and(|s| {
                    !s.contains('\n') && (text(s) || self.evidence.lines().all(mode_line))
                });
        }
        // Even a single surviving citation must be accounted for. A
        // different line cannot silently replace it and later be deleted
        // as proof that the original blocker was fixed.
        let repeated = repeat.map(Self::blocking_citations).unwrap_or_default();
        // A single replacement line can fix one reproduction and still
        // contain another. Count it only as a repeat. The original must
        // have left the patch and resolve() still checks the new citation.
        if prior.len() == 1
            && repeated.len() == 1
            && repairs.is_some_and(|line| repeated.contains(line))
        {
            return prior.iter().all(|line| {
                !current.cites(&self.path, line) && (!text(line) || repairs.is_some_and(text))
            });
        }
        let mut pending: BTreeSet<_> = prior.difference(&repeated).collect();
        let mut fresh = BTreeSet::new();
        for line in repairs.into_iter().flat_map(|s| s.split('\n')) {
            if let Some(prior) = self.inverse(line) {
                if !pending.remove(&prior) {
                    return false;
                }
            } else if repeated.contains(line) || !fresh.insert(line) {
                return false;
            }
        }
        // Each fresh mode citation can answer only one outstanding mode
        // defect. Match surviving citations first, since only vanished
        // citations may move to another line in a repeated finding.
        for _ in fresh.iter().filter(|line| !text(line)) {
            let Some(mode) = pending
                .iter()
                .copied()
                .filter(|line| !text(line))
                .max_by_key(|line| current.cites(&self.path, line))
            else {
                return false;
            };
            pending.remove(mode);
        }
        let fresh_text = fresh.iter().filter(|line| text(line)).count();
        let moved = repeated.difference(&prior).count();
        let surviving = pending
            .iter()
            .filter(|line| current.cites(&self.path, line))
            .count();
        fresh_text <= pending.len()
            && fresh_text >= surviving
            && fresh_text + moved >= pending.len()
    }

    fn resolve(
        &self,
        packet: &Packet,
        evidence: String,
        repeat: Option<&Self>,
    ) -> Result<Self, Error> {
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
            self.covered(change, repeat, Some(&evidence))
                && evidence
                    .split('\n')
                    .all(|line| self.cites_repair(previous, change, line))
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
            blocking_evidence: BTreeSet::new(),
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
    if let Some(previous) = findings
        .iter_mut()
        .find(|f| &f.key == key && f.disposition == Disposition::Confirmed)
    {
        if confirmed.severity > previous.severity {
            std::mem::swap(previous, &mut confirmed);
        }
        previous.merge(confirmed);
    } else {
        findings.insert(index, confirmed);
    }
    Ok(())
}

// Cosmetic fixes have their own opt-in. A Low or Suggestion on the
// same repair key must neither mask that option nor become an edit.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    ByDisposition(Disposition),
    Cosmetic,
}

impl Finding {
    fn group(&self) -> Group {
        if self.cosmetic_note() {
            Group::Cosmetic
        } else {
            Group::ByDisposition(self.disposition)
        }
    }
}

fn single_blocker(findings: &[Finding]) -> Option<&Finding> {
    let mut blockers = findings.iter().filter(|f| f.blocking());
    let first = blockers.next()?;
    blockers.next().is_none().then_some(first)
}

impl Packet {
    pub fn has_one_prior_blocker(&self) -> bool {
        single_blocker(&self.prior).is_some()
    }

    /// The only legacy failure recoverable by explicit inspection is a
    /// confirmed partial repair. Notes and repeated wording of the same
    /// citation do not change the number of blocking problems.
    pub fn recovers_blocker(&self, report: &Report, findings: &[Finding]) -> bool {
        let (Some(prior), Some(next), [resolution]) = (
            single_blocker(&self.prior),
            single_blocker(findings),
            report.resolutions.as_slice(),
        ) else {
            return false;
        };
        next.key == prior.key
            && next.key == resolution.key
            && next.disposition == Disposition::Confirmed
            && next.blocking_citations() == BTreeSet::from([resolution.evidence.clone()])
    }

    pub fn assess(&self, report: Report) -> Result<Vec<Finding>, Error> {
        self.candidate.validate()?;
        let unmet = self.candidate.decisions(&report)?;
        // Share the budget key without mixing optional edits into a confirmed
        // repair brief or a dispute awaiting a decision.
        let mut findings = BTreeMap::<(ProblemId, Group), Finding>::new();
        let mut observations = report.findings;
        observations.sort_unstable();
        observations.dedup();
        // Put the highest-severity reproductions first in bounded worker briefs.
        for item in observations.into_iter().rev() {
            let finding = self.candidate.finding(item, &unmet)?;
            let key = (finding.key.clone(), finding.group());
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
        let mut resolutions = BTreeMap::new();
        for resolution in report.resolutions {
            if resolutions
                .insert(resolution.key, resolution.evidence)
                .is_some()
            {
                return Err(Error::InvalidInput);
            }
        }
        // A resolution belongs to the blocker first, regardless of the order
        // of the saved observations. A purely optional fix can also be verified.
        let blockers = self.prior.iter().filter(|f| f.blocking());
        let cosmetics = self.prior.iter().filter(|f| f.group() == Group::Cosmetic);
        let advice = self
            .prior
            .iter()
            .filter(|f| f.group() == Group::ByDisposition(Disposition::Informational));
        for prior in blockers.chain(cosmetics).chain(advice) {
            let key = (
                prior.key.clone(),
                Group::ByDisposition(Disposition::Confirmed),
            );
            let resolution = resolutions.remove(&prior.key);
            if !prior.blocking() && resolution.is_none() {
                continue;
            }
            if resolution.is_some()
                && findings.contains_key(&(
                    prior.key.clone(),
                    Group::ByDisposition(Disposition::Disputed),
                ))
            {
                return Err(Error::InvalidInput);
            }
            if let Some(next) = findings.get_mut(&key) {
                // A partial repair keeps the shared key and its entire streak.
                // Neither a dispute nor an informational repeat can replace it.
                if !prior.blocking() || !next.blocking() {
                    return Err(Error::InvalidInput);
                }
                if let Some(evidence) = resolution {
                    prior.resolve(self, evidence, Some(next))?;
                } else if !prior.covered(
                    self.candidate
                        .changes
                        .get(&prior.repository)
                        .ok_or(Error::InvalidInput)?,
                    Some(next),
                    None,
                ) {
                    return Err(Error::InvalidInput);
                }
                next.severity = next.severity.max(prior.severity);
            } else {
                if prior.criterion.is_some_and(|n| unmet.contains(&n))
                    || (!prior.blocking()
                        && findings.contains_key(&(prior.key.clone(), prior.group())))
                {
                    return Err(Error::InvalidInput);
                }
                let evidence = resolution.ok_or(Error::InvalidInput)?;
                findings.insert(
                    (
                        prior.key.clone(),
                        Group::ByDisposition(Disposition::Resolved),
                    ),
                    prior.resolve(self, evidence, None)?,
                );
            }
        }
        if !resolutions.is_empty() {
            return Err(Error::InvalidInput);
        }
        Ok(findings.into_values().collect())
    }
}

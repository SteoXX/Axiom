use super::*;
use crate::{
    ids::RequestId,
    linked::Target,
    planning::{Capability, Repository},
};
use serde_json::json;

const FILE: &str = "src/café au lait";
const COMMAND: &str = "cargo test";
const PATCH: &str = "diff --git a/src/café au lait b/src/café au lait
--- a/src/café au lait
+++ b/src/café au lait
@@ -1 +1,2 @@
-old
+first
+second
diff --git a/src/other b/src/other
@@ -0,0 +1 @@
+other";

fn commit(letter: &str) -> CommitId {
    letter.repeat(40).try_into().unwrap()
}

fn packet() -> Packet {
    let run = RunId::new();
    let project = ProjectId::parse(&uuid::Uuid::new_v4().to_string()).unwrap();
    let id = RepositoryId::new();
    let writer = TaskId::try_from("writer".to_owned()).unwrap();
    let check = Check {
        criterion: 1.try_into().unwrap(),
        repository: id,
        command: COMMAND.into(),
    };
    let capabilities = vec![Capability::Read, Capability::Write, Capability::Check];
    let input = Input {
        project,
        request: RequestId::new(),
        run,
        brief: "Merge lists".into(),
        criteria: vec!["Preserve order".into()],
        single_task: true,
        repositories: vec![Repository {
            id,
            project,
            target: Target::Local,
            conventions: "Use stable sort".into(),
            read: vec!["src".into()],
            write: vec!["src".into()],
            capabilities: capabilities.clone(),
            commands: vec![COMMAND.into(), "/private/unused".into()],
        }],
    };
    let plan = serde_json::from_value(json!({
        "rationale":"One writer", "impacts":[], "disposition":"Approved",
        "endorsements":{"writer":{"revision":1,"verified_head":null}},
        "tasks":[{"id":writer,"title":"Merge","objective":"Preserve sorting","role":"Developer",
            "dependencies":[],"project":project,"target":"Local","capabilities":capabilities,
            "scopes":[{"repository":id,"read":["src"],"write":["src"]}],
            "outputs":["Merged list"],"checks":[check]}]
    }))
    .unwrap();
    let vector = Vector::from([(id, commit("b"))]);
    let changes = [(
        id,
        Change {
            base: commit("a"),
            diff: PATCH.into(),
            owners: [
                (FILE.into(), writer.clone()),
                ("src/other".into(), writer.clone()),
            ]
            .into(),
            commits: vec![commit("b")],
        },
    )]
    .into();
    let checks = vec![CheckResult {
        owner: writer.clone(),
        check,
        vector: vector.clone(),
        exit: 0,
        duration_ms: 10,
    }];
    Packet {
        candidate: Candidate {
            run,
            sequence: 4,
            input,
            plan,
            vector,
            changes,
            checks,
            operations: [(writer, OperationId::new())].into(),
        },
        prior: vec![],
        prior_changes: BTreeMap::new(),
    }
}

fn report(p: &Packet) -> Report {
    Report {
        coverage: None,
        vector: p.candidate.vector.clone(),
        criteria: vec![Decision {
            criterion: 1,
            met: true,
            evidence: COMMAND.into(),
        }],
        findings: vec![Observation {
            severity: Severity::High,
            kind: Kind::Behavior,
            disputed: false,
            path: FILE.into(),
            repository: p.candidate.checks[0].check.repository,
            description: "Second item drops out at line 2".into(),
            impact: "Merging two items loses data".into(),
            evidence: "+first".into(),
            criterion: Some(1),
        }],
        resolutions: vec![],
    }
}

fn advance(p: &mut Packet) {
    p.prior_changes = p.candidate.changes.clone();
    let c = &mut p.candidate;
    let id = c.checks[0].check.repository;
    c.vector.insert(id, commit("c"));
    c.checks[0].vector.insert(id, commit("c"));
    let change = c.changes.get_mut(&id).unwrap();
    change.commits.push(commit("c"));
    change.diff = PATCH
        .replace("@@ -1 +1,2", "@@ -8 +8,2")
        .replace("+second", "+fixed");
}

#[test]
fn one_clean_review_needs_all_approved_current_checks_and_decisions() {
    let p = packet();
    let mut clean = report(&p);
    clean.findings.clear();
    assert_eq!(p.assess(clean.clone()), Ok(vec![]));
    for mutate in [
        |c: &mut Candidate| c.checks[0].exit = 1,
        |c: &mut Candidate| c.checks.clear(),
        |c: &mut Candidate| {
            c.checks[0]
                .vector
                .values_mut()
                .for_each(|v| *v = commit("a"))
        },
        |c: &mut Candidate| c.checks[0].check.command = "another".into(),
        |c: &mut Candidate| c.changes.clear(),
        |c: &mut Candidate| c.plan.endorsements.clear(),
        |c: &mut Candidate| c.operations.clear(),
    ] {
        let mut bad = p.clone();
        mutate(&mut bad.candidate);
        assert_eq!(bad.assess(clean.clone()), Err(Error::InvalidCandidate));
    }
    for mutate in [
        |r: &mut Report| r.criteria.clear(),
        |r: &mut Report| r.criteria.push(r.criteria[0].clone()),
        |r: &mut Report| r.criteria[0].evidence = "unapproved".into(),
        |r: &mut Report| r.criteria[0].met = false,
        |r: &mut Report| r.criteria[0].criterion = 0,
    ] {
        let mut bad = clean.clone();
        mutate(&mut bad);
        assert_eq!(p.assess(bad), Err(Error::InvalidInput));
    }
    clean.vector.clear();
    assert_eq!(p.assess(clean), Err(Error::Stale));
}

#[test]
fn reject_cross_file_or_invented_citations_and_reviewer_authority() {
    let p = packet();
    for citation in [
        "+other",
        "+invented",
        "+++",
        "+++ b/src/café au lait",
        "first",
        "",
    ] {
        let mut bad = report(&p);
        bad.findings[0].evidence = citation.into();
        assert_eq!(p.assess(bad), Err(Error::InvalidInput));
    }
    let mut malformed = json!(report(&p));
    malformed["findings"][0]["owner"] = json!("foreign");
    assert!(serde_json::from_value::<Report>(malformed).is_err());
    let mut bad = report(&p);
    bad.findings[0].path = "src/unmodified".into();
    assert_eq!(p.assess(bad), Err(Error::InvalidInput));
}

#[test]
fn one_stable_problem_across_order_wording_citations_revisions_and_reassignment() {
    let mut p = packet();
    let mut r = report(&p);
    let mut duplicate = r.findings[0].clone();
    duplicate.description = "Merge truncates the result at line 88".into();
    duplicate.evidence = "+second".into();
    duplicate.severity = Severity::Medium;
    duplicate.disputed = true;
    r.findings.push(duplicate);
    let first = p.assess(r.clone()).unwrap();
    r.findings.reverse();
    assert_eq!(p.assess(r).unwrap(), first);
    assert_eq!(first.len(), 2);
    assert_eq!(first[0].key, first[1].key);
    assert_eq!(first[0].severity, Severity::High);
    assert_eq!(first[0].disposition, Disposition::Confirmed);
    assert_eq!(first[0].evidence, "+first");
    assert_eq!(first[1].severity, Severity::Medium);
    assert_eq!(first[1].disposition, Disposition::Disputed);
    assert_eq!(first[1].evidence, "+second");
    assert!(first[1].blocking());
    assert!(!first[1].actionable(true));

    let mut confirmed = first.clone();
    decide_finding(&mut confirmed, &first[0].key, true).unwrap();
    assert_eq!(confirmed.len(), 1);
    assert_eq!(confirmed[0].evidence, "+first\n+second");
    assert!(confirmed[0].actionable(false));

    p.prior = first.clone();
    decide_finding(&mut p.prior, &first[0].key, false).unwrap();
    assert_eq!(p.prior[1].disposition, Disposition::Dismissed);
    assert!(p.prior[0].blocking() && p.prior[0].actionable(false));
    assert_eq!(
        decide_finding(&mut p.prior, &first[0].key, false),
        Err(Error::Stale)
    );
    advance(&mut p);
    let c = &mut p.candidate;
    let new_owner = TaskId::try_from("successor".to_owned()).unwrap();
    c.operations = [(new_owner.clone(), OperationId::new())].into();
    let endorsement = c.plan.endorsements.pop_first().unwrap().1;
    c.plan.endorsements.insert(new_owner.clone(), endorsement);
    c.plan.tasks[0].id = new_owner.clone();
    c.checks[0].owner = new_owner.clone();
    for owner in c.changes.values_mut().next().unwrap().owners.values_mut() {
        *owner = new_owner.clone();
    }
    let mut r = report(&p);
    r.findings[0].description = "Only one entry survives".into();
    r.findings[0].evidence = "+fixed".into();
    r.findings[0].severity = Severity::Medium;
    r.findings[0].disputed = true;
    assert_eq!(p.assess(r.clone()), Err(Error::InvalidInput));
    r.findings[0].disputed = false;
    assert_eq!(p.assess(r.clone()), Err(Error::InvalidInput));
    // The reporter can move a citation when the old line actually left
    // the patch. A new task or wording alone cannot replace live evidence.
    p.candidate.changes.values_mut().next().unwrap().diff = PATCH.replace("+first", "+fixed");
    let next = p.assess(r).unwrap();
    assert_eq!(next[0].severity, Severity::High);
    assert_eq!(next[0].key, p.prior[0].key);
    assert_eq!(next[0].owner, new_owner);
    assert_eq!(next[0].sha, commit("c"));

    p.prior.reverse();
    let mut resolved = report(&p);
    resolved.findings.clear();
    resolved.resolutions.push(Resolution {
        key: first[0].key.clone(),
        evidence: "+fixed".into(),
    });
    let result = p.assess(resolved).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].disposition, Disposition::Resolved);
    assert_eq!(result[0].description, first[0].description);
}

#[test]
fn every_unmet_criterion_blocks_even_if_cosmetic_or_dismissed() {
    let p = packet();
    for severity in [
        Severity::Cosmetic,
        Severity::Suggestion,
        Severity::Low,
        Severity::Medium,
        Severity::High,
        Severity::Critical,
    ] {
        let mut r = report(&p);
        r.findings[0].severity = severity;
        let f = &p.assess(r.clone()).unwrap()[0];
        assert_eq!(f.blocking(), severity >= Severity::Medium);
        assert_eq!(f.actionable(false), f.blocking());
        assert_eq!(
            f.actionable(true),
            severity == Severity::Cosmetic || f.blocking()
        );
        r.criteria[0].met = false;
        let mut f = p.assess(r).unwrap().remove(0);
        assert!(f.blocking() && f.actionable(false));
        f.disposition = Disposition::Dismissed;
        assert!(f.blocking() && !f.actionable(false));
    }
}

#[test]
fn only_explicit_current_resolution_clears_a_blocker() {
    let mut p = packet();
    p.prior = p.assess(report(&p)).unwrap();
    let mut r = report(&p);
    r.findings.clear();
    r.resolutions.push(Resolution {
        key: p.prior[0].key.clone(),
        evidence: "+second".into(),
    });
    assert!(p.assess(r.clone()).is_err());
    advance(&mut p);
    r.vector = p.candidate.vector.clone();
    for citation in ["+first", "+second", "+other"] {
        r.resolutions[0].evidence = citation.into();
        assert!(p.assess(r.clone()).is_err());
    }
    r.resolutions[0].evidence = "+fixed".into();
    let resolved = p.assess(r.clone()).unwrap();
    assert_eq!(resolved[0].disposition, Disposition::Resolved);
    assert!(!resolved[0].blocking());
    assert_eq!(resolved[0].sha, commit("c"));
    r.resolutions.clear();
    assert!(p.assess(r.clone()).is_err());
    r.findings = report(&p).findings;
    r.findings[0].severity = Severity::Suggestion;
    assert!(p.assess(r).is_err());
}

#[test]
fn bounded_prompt_only_exposes_review_context() {
    let mut packet = packet();
    packet.prior = packet.assess(report(&packet)).unwrap();
    advance(&mut packet);
    let mut job = Job {
        context: None,
        agent: None,
        routing: None,
        id: OperationId::new(),
        project: packet.candidate.input.project,
        packet,
    };
    let prompt = job.prompt().unwrap();
    assert!(prompt.starts_with(&job.title()));
    for expected in [
        "Merge lists",
        "Preserve order",
        "Use stable sort",
        "One writer",
        "+first",
        "Second item drops out",
        COMMAND,
        &commit("b").to_string(),
    ] {
        assert!(prompt.contains(expected));
    }
    for private in [
        job.project.to_string(),
        job.packet.candidate.run.to_string(),
        job.packet
            .candidate
            .operations
            .values()
            .next()
            .unwrap()
            .to_string(),
        "/private/unused".into(),
        "+second".into(),
    ] {
        assert!(!prompt.contains(&private));
    }
    job.packet
        .candidate
        .changes
        .values_mut()
        .next()
        .unwrap()
        .diff = "x".repeat(16 * 1024);
    job.packet.candidate.plan.impacts.clear();
    assert_eq!(job.prompt(), Err(Error::ReviewTooLarge));
    job.packet
        .candidate
        .plan
        .impacts
        .insert(planning::review::Impact::NewProduct);
    let remaining = (32 * 1024) - job.prompt().unwrap().len();
    job.packet
        .candidate
        .changes
        .values_mut()
        .next()
        .unwrap()
        .diff
        .push_str(&"x".repeat(remaining));
    assert_eq!(job.prompt().unwrap().len(), (32 * 1024));
    job.packet
        .candidate
        .changes
        .values_mut()
        .next()
        .unwrap()
        .diff
        .push('x');
    assert_eq!(job.prompt(), Err(Error::ReviewTooLarge));
}

#[test]
fn sibling_edits_and_reused_lines_do_not_verify_a_fix() {
    let mut p = packet();
    p.prior = p.assess(report(&p)).unwrap();
    advance(&mut p);
    let mut r = report(&p);
    r.findings.clear();
    r.resolutions.push(Resolution {
        key: p.prior[0].key.clone(),
        evidence: "+second".into(),
    });
    let repo = p.prior[0].repository;
    for patch in [
        PATCH.replace("+other", "+sibling edit"),
        PATCH.replace("+first", "+first modified"),
    ] {
        p.candidate.changes.get_mut(&repo).unwrap().diff = patch;
        assert_eq!(p.assess(r.clone()), Err(Error::InvalidInput));
    }
}

#[test]
fn distinct_reproductions_survive_one_shared_repair_unit() {
    let p = packet();
    let mut r = report(&p);
    let first = r.findings[0].clone();
    let second = Observation {
        description: "Merge duplicate names".into(),
        impact: "Duplicates get sorted in reverse order".into(),
        evidence: "+second".into(),
        severity: Severity::Medium,
        ..first.clone()
    };
    r.findings.extend([second.clone(), first.clone()]);
    let merged = p.assess(r.clone()).unwrap();
    assert_eq!(merged.len(), 1);
    let unit = &merged[0];
    assert_eq!(unit.severity, Severity::High);
    assert!(unit.actionable(false));
    for f in [first, second] {
        assert_eq!(unit.description.matches(&f.description).count(), 1);
        assert!(unit.impact.contains(&f.impact));
        assert_eq!(
            unit.evidence
                .lines()
                .filter(|line| *line == f.evidence)
                .count(),
            1
        );
    }
    r.findings.reverse();
    assert_eq!(p.assess(r).unwrap(), merged);
}

fn grouped(first: Severity, second: Severity) -> Packet {
    let mut p = packet();
    let mut r = report(&p);
    r.findings[0].severity = first;
    r.findings.push(Observation {
        severity: second,
        description: "Merge duplicate names".into(),
        impact: "Duplicates get sorted in reverse order".into(),
        evidence: "+second".into(),
        ..r.findings[0].clone()
    });
    p.prior = p.assess(r).unwrap();
    advance(&mut p);
    p
}

fn resolution(p: &Packet, citation: &str) -> Report {
    let mut r = report(p);
    r.findings.clear();
    r.resolutions.push(Resolution {
        key: p.prior[0].key.clone(),
        evidence: citation.into(),
    });
    r
}

#[test]
fn grouped_instructions_preserve_earlier_launch_receipts() {
    let packet = grouped(Severity::High, Severity::High);
    let mut job = Job {
        context: None,
        agent: None,
        routing: None,
        id: OperationId::new(),
        project: packet.candidate.input.project,
        packet,
    };
    let prompt = job.prompt().unwrap();
    assert!(prompt.contains("distinct repair line per fixed blocker"));
    job.packet.prior[0].blocking_evidence.clear();
    let legacy = job.prompt().unwrap();
    assert!(!legacy.contains("blocking_evidence"));
    assert!(legacy.contains("No extra fields.\nPacket:\n"));
}

#[test]
fn shared_blockers_need_independent_repairs_even_after_restart() {
    let mut p = grouped(Severity::High, Severity::High);
    let repo = p.prior[0].repository;
    p.candidate.changes.get_mut(&repo).unwrap().diff =
        PATCH.replace("+first\n", "").replace("+1,2 @@", "+1 @@");
    let partial = resolution(&p, "-first");
    assert_eq!(p.assess(partial.clone()), Err(Error::InvalidInput));
    let mut old = json!(p);
    old["prior"][0]
        .as_object_mut()
        .unwrap()
        .remove("blocking_evidence");
    let legacy: Packet = serde_json::from_value(old).unwrap();
    assert_eq!(legacy.assess(partial.clone()), Err(Error::InvalidInput));

    let mut remaining = report(&p);
    remaining.findings[0].evidence = "+second".into();
    assert_eq!(p.assess(remaining.clone()), Err(Error::InvalidInput));
    remaining.resolutions = partial.resolutions;
    remaining.criteria[0].met = false;
    let active = p.assess(remaining).unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].key, p.prior[0].key);
    assert_eq!(active[0].evidence, "+second");
    assert!(active[0].actionable(false));

    p.candidate.changes.get_mut(&repo).unwrap().diff = PATCH
        .replace("+first\n+second", "+fixed")
        .replace("+1,2 @@", "+1 @@");
    for bad in [
        "-first",
        "+fixed",
        "-first\n-first",
        "+fixed\n+fixed",
        "-first\n+other",
    ] {
        assert_eq!(p.assess(resolution(&p, bad)), Err(Error::InvalidInput));
    }
    for evidence in ["-first\n-second", "+fixed\n-second"] {
        let resolved = p.assess(resolution(&p, evidence)).unwrap();
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].disposition, Disposition::Resolved);
        assert_eq!(resolved[0].evidence, evidence);
    }
}

#[test]
fn a_repeat_cannot_drop_or_downgrade_a_shared_blocker() {
    let mut p = grouped(Severity::High, Severity::High);
    let repo = p.prior[0].repository;
    p.candidate.changes.get_mut(&repo).unwrap().diff = PATCH.into();
    let mut r = report(&p);
    assert_eq!(p.assess(r.clone()), Err(Error::InvalidInput));
    r.findings.push(Observation {
        description: "Reworded first issue".into(),
        ..r.findings[0].clone()
    });
    assert_eq!(p.assess(r.clone()), Err(Error::InvalidInput));
    r.findings[1].evidence = "+second".into();
    r.findings[1].severity = Severity::Low;
    assert_eq!(p.assess(r.clone()), Err(Error::InvalidInput));
    r.findings[1].severity = Severity::Medium;
    let active = p.assess(r).unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].blocking_evidence.len(), 2);
    assert_eq!(active[0].severity, Severity::High);
}

#[test]
fn informational_lines_and_rewording_do_not_add_blockers() {
    let mut p = grouped(Severity::Cosmetic, Severity::High);
    assert!(p.prior[0].blocking());
    assert_eq!(p.prior[0].evidence, "+second");
    assert_eq!(p.prior[0].description, "Merge duplicate names");
    assert_eq!(p.prior[1].disposition, Disposition::Informational);
    assert!(p.assess(resolution(&p, "-second")).is_ok());
    p.candidate.changes.values_mut().next().unwrap().diff =
        PATCH.replace("+first\n", "").replace("+1,2 @@", "+1 @@");
    assert_eq!(p.assess(resolution(&p, "-first")), Err(Error::InvalidInput));

    let mut p = packet();
    let mut r = report(&p);
    r.findings.push(Observation {
        description: "Reworded first issue".into(),
        ..r.findings[0].clone()
    });
    p.prior = p.assess(r).unwrap();
    advance(&mut p);
    assert!(p.assess(resolution(&p, "+fixed")).is_ok());
}

#[test]
fn deletion_only_fix_must_remove_the_unique_cited_addition_in_this_file() {
    let mut p = packet();
    p.prior = p.assess(report(&p)).unwrap();
    advance(&mut p);
    let mut r = report(&p);
    r.findings.clear();
    let repo = p.prior[0].repository;
    r.resolutions.push(Resolution {
        key: p.prior[0].key.clone(),
        evidence: "-first".into(),
    });
    let removed = PATCH.replace("+first\n", "").replace("+1,2 @@", "+1 @@");
    p.candidate.changes.get_mut(&repo).unwrap().diff = removed.clone();
    let verified = p.assess(r.clone()).unwrap();
    assert_eq!(verified[0].disposition, Disposition::Resolved);
    assert_eq!(verified[0].evidence, "-first");
    for patch in [
        PATCH.to_owned(),
        PATCH.replace("+other", "+sibling edit"),
        PATCH.replace("+first", " first"),
        PATCH.replace("+second", "+first"),
    ] {
        p.candidate.changes.get_mut(&repo).unwrap().diff = patch;
        assert_eq!(p.assess(r.clone()), Err(Error::InvalidInput));
    }
    p.candidate.changes.get_mut(&repo).unwrap().diff = removed;
    p.prior_changes.get_mut(&repo).unwrap().diff = PATCH.replace("+second", "+first");
    assert_eq!(p.assess(r), Err(Error::InvalidInput));
}

#[test]
fn reverted_repository_needs_its_own_current_check_and_the_remaining_patch() {
    let mut p = packet();
    let c = &mut p.candidate;
    let original = c.checks[0].check.repository;
    let other = RepositoryId::new();
    let mut repo = c.input.repositories[0].clone();
    repo.id = other;
    repo.commands = vec!["cargo check".into()];
    c.input.repositories.push(repo);
    c.input.single_task = false;

    let mut task = c.plan.tasks[0].clone();
    task.dependencies = vec![task.id.clone()];
    task.id = "sibling".to_owned().try_into().unwrap();
    task.scopes[0].repository = other;
    task.checks[0].repository = other;
    task.checks[0].command = "cargo check".into();
    c.operations.insert(task.id.clone(), OperationId::new());
    c.plan.endorsements.insert(
        task.id.clone(),
        c.plan.endorsements[&task.dependencies[0]].clone(),
    );
    c.vector.insert(other, commit("d"));
    let mut patch = c.changes[&original].clone();
    patch.commits = vec![commit("d")];
    patch
        .owners
        .values_mut()
        .for_each(|owner| *owner = task.id.clone());
    c.changes.insert(other, patch);
    c.checks.push(CheckResult {
        owner: task.id.clone(),
        check: task.checks[0].clone(),
        vector: [(other, commit("d"))].into(),
        exit: 0,
        duration_ms: 10,
    });
    c.plan.tasks.push(task);
    p.prior = p.assess(report(&p)).unwrap();
    advance(&mut p);
    let reverted = p.candidate.changes.get_mut(&original).unwrap();
    reverted.owners.clear();
    reverted.diff.clear();

    let mut r = report(&p);
    r.findings.clear();
    r.resolutions.push(Resolution {
        key: p.prior[0].key.clone(),
        evidence: COMMAND.into(),
    });
    let resolved = p.assess(r.clone()).unwrap();
    assert_eq!(resolved[0].sha, commit("c"));
    assert_eq!(resolved[0].disposition, Disposition::Resolved);
    for evidence in ["cargo check", "-first"] {
        let mut bad = r.clone();
        bad.resolutions[0].evidence = evidence.into();
        assert_eq!(p.assess(bad), Err(Error::InvalidInput));
    }
    let mut stale = p.clone();
    stale.candidate.checks[0]
        .vector
        .insert(original, commit("b"));
    assert_eq!(stale.assess(r.clone()), Err(Error::InvalidCandidate));
    let mut missing = p.clone();
    missing.candidate.changes.remove(&original);
    assert_eq!(missing.assess(r.clone()), Err(Error::InvalidCandidate));
    let unchanged = p.candidate.changes.get_mut(&other).unwrap();
    unchanged.commits.insert(0, commit("e"));
    unchanged.owners.clear();
    unchanged.diff.clear();
    assert_eq!(p.assess(r), Err(Error::InvalidCandidate));
}

#[test]
fn dropping_a_replacement_citation_cannot_clear_a_surviving_blocker() {
    for mut p in [grouped(Severity::High, Severity::Cosmetic), {
        let mut p = packet();
        p.prior = p.assess(report(&p)).unwrap();
        advance(&mut p);
        p
    }] {
        let id = p.prior[0].repository;
        let mut r = report(&p);
        r.findings[0].evidence = "+fixed".into();
        r.findings[0].description = "Different reproduction at another site".into();
        assert_eq!(p.assess(r.clone()), Err(Error::InvalidInput));
        // Repeating both is valid. Removing only the new one on the
        // second pass must still leave the first one blocking.
        r.findings.push(report(&p).findings.remove(0));
        p.prior = p.assess(r).unwrap();
        p.prior_changes = p.candidate.changes.clone();
        p.candidate.vector.insert(id, commit("d"));
        p.candidate.checks[0].vector.insert(id, commit("d"));
        let c = p.candidate.changes.get_mut(&id).unwrap();
        c.commits.push(commit("d"));
        c.diff = PATCH.replace("+second\n", "").replace("+1,2 @@", "+1 @@");
        let mut partial = resolution(&p, "-fixed");
        assert_eq!(p.assess(partial.clone()), Err(Error::InvalidInput));
        partial.findings = report(&p).findings;
        let remaining = p.assess(partial).unwrap();
        assert_eq!(remaining.len(), 1);
        assert!(remaining[0].blocking());
        assert_eq!(remaining[0].evidence, "+first");
    }
}

#[test]
fn a_cosmetic_repeat_allows_only_a_verified_resolution_of_the_shared_blocker() {
    let mut p = grouped(Severity::Cosmetic, Severity::High);
    let mut r = report(&p);
    r.findings[0].severity = Severity::Cosmetic;
    assert_eq!(p.assess(r.clone()), Err(Error::InvalidInput));
    r.resolutions = resolution(&p, "-second").resolutions;
    let reviewed = p.assess(r.clone()).unwrap();
    assert_eq!(reviewed.len(), 2);
    assert!(reviewed.iter().all(|f| !f.blocking()));
    assert!(
        reviewed
            .iter()
            .any(|f| f.disposition == Disposition::Resolved && f.evidence == "-second")
    );
    assert!(
        reviewed
            .iter()
            .any(|f| f.disposition == Disposition::Informational && f.evidence == "+first")
    );
    p.prior.reverse();
    assert_eq!(p.assess(r.clone()).unwrap(), reviewed);
    r.resolutions[0].evidence = "-first".into();
    assert_eq!(p.assess(r), Err(Error::InvalidInput));
}

#[test]
fn confirming_a_dispute_does_not_authorize_an_optional_edit() {
    let p = packet();
    let mut r = report(&p);
    r.findings[0].disputed = true;
    r.findings.push(Observation {
        description: "Align spacing".into(),
        evidence: "+second".into(),
        severity: Severity::Cosmetic,
        ..r.findings[0].clone()
    });
    let mut findings = p.assess(r).unwrap();
    let key = findings[0].key.clone();
    decide_finding(&mut findings, &key, true).unwrap();
    let authorized: Vec<_> = findings.iter().filter(|f| f.actionable(false)).collect();
    assert_eq!(authorized.len(), 1);
    assert_eq!(authorized[0].evidence, "+first");
    assert!(!authorized[0].description.contains("Align spacing"));
    assert_eq!(findings.iter().filter(|f| f.actionable(true)).count(), 2);
    assert!(findings.iter().all(|f| f.key == key));
}

#[test]
fn advisory_notes_neither_hide_nor_inherit_cosmetic_opt_in() {
    let p = packet();
    let mut r = report(&p);
    r.findings[0].severity = Severity::Cosmetic;
    for severity in [Severity::Low, Severity::Suggestion] {
        r.findings.push(Observation {
            severity,
            evidence: "+second".into(),
            ..r.findings[0].clone()
        });
    }
    let findings = p.assess(r).unwrap();
    assert!(
        findings
            .iter()
            .all(|f| !f.blocking() && !f.actionable(false))
    );
    let fixes: Vec<_> = findings.iter().filter(|f| f.actionable(true)).collect();
    assert_eq!(fixes.len(), 1);
    assert_eq!(fixes[0].evidence, "+first");
}

#[test]
fn the_same_changed_line_can_fix_one_view_and_still_block_another() {
    let mut p = packet();
    p.prior = p.assess(report(&p)).unwrap();
    advance(&mut p);
    let id = p.prior[0].repository;
    let mut r = report(&p);
    r.findings[0].description = "Focus lost in the filtered view".into();
    r.findings[0].evidence = "+fixed".into();
    r.findings[0].severity = Severity::Medium;
    r.resolutions = resolution(&p, "+fixed").resolutions;
    // The original citation must be gone. A new line is not a substitute
    // for a surviving blocker, even when called a resolution.
    assert_eq!(p.assess(r.clone()), Err(Error::InvalidInput));
    p.candidate.changes.get_mut(&id).unwrap().diff = PATCH.replace("+first", "+fixed");
    let active = p.assess(r.clone()).unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].key, p.prior[0].key);
    assert_eq!(active[0].severity, Severity::High);
    assert_eq!(active[0].sha, commit("c"));
    assert_eq!(active[0].disposition, Disposition::Confirmed);
    assert!(active[0].blocking());
    assert_eq!(active[0].description, r.findings[0].description);
    r.resolutions[0].evidence = "+fixed\n+fixed".into();
    assert_eq!(p.assess(r), Err(Error::InvalidInput));

    let mut grouped = grouped(Severity::High, Severity::High);
    grouped
        .candidate
        .changes
        .get_mut(&grouped.prior[0].repository)
        .unwrap()
        .diff = PATCH
        .replace("+first\n+second", "+fixed")
        .replace("+1,2 @@", "+1 @@");
    let mut insufficient = report(&grouped);
    insufficient.findings[0].evidence = "+fixed".into();
    insufficient.resolutions = resolution(&grouped, "+fixed").resolutions;
    assert_eq!(grouped.assess(insufficient), Err(Error::InvalidInput));
}

#[test]
fn multi_file_reviews_keep_complete_utf8_patches_or_refuse_the_whole_packet() {
    use std::fmt::Write;

    let mut packet = packet();
    let owner = packet.candidate.checks[0].owner.clone();
    let change = packet.candidate.changes.values_mut().next().unwrap();
    change.owners.clear();
    change.diff.clear();
    let mut job = Job {
        context: None,
        agent: None,
        routing: None,
        id: OperationId::new(),
        project: packet.candidate.input.project,
        packet,
    };
    for i in 1..=50 {
        let path = format!("src/filter_{i}.js");
        let change = job.packet.candidate.changes.values_mut().next().unwrap();
        change.owners.insert(path.clone(), owner.clone());
        writeln!(
            change.diff,
            "diff --git a/{path} b/{path}\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,32 @@"
        )
        .unwrap();
        for row in 1..=32 {
            writeln!(
                change.diff,
                "+export const city_{i}_{row} = (item) => item.city === \"Città {row}\";"
            )
            .unwrap();
        }
        if !matches!(i, 4 | 10 | 24 | 50) {
            continue;
        }
        job.context = None;
        if i >= 10 {
            assert_eq!(job.prompt(), Err(Error::ReviewTooLarge));
        }
        if i == 24 {
            job.packet
                .candidate
                .plan
                .impacts
                .insert(planning::review::Impact::NewProduct);
            assert_eq!(job.prompt(), Err(Error::ReviewTooLarge));
            job.packet.candidate.plan.impacts.clear();
        }
        job.prepare().unwrap();
        let text = job.prompt().unwrap();
        let context = job.context.as_ref().unwrap();
        eprintln!(
            "{i} files, {} patch, {} input, {} echo",
            context.patch_bytes, context.input_bytes, context.echo_bytes
        );
        let (_, encoded) = text.split_once("\nPacket:\n").unwrap();
        let data: serde_json::Value = serde_json::from_str(encoded).unwrap();
        assert_eq!(
            data["candidate"]["changes"],
            json!(job.packet.candidate.changes)
        );
        assert_eq!(data["files"], json!(context.files));
        assert_eq!(context.files.len(), i);
        assert_eq!(context.turns, 1);
        assert_eq!(context.cost_micros, None);
        let mut files = context.files.clone();
        files.sort_by_key(|file| file.start);
        let mut cursor = 0;
        for file in files {
            assert_eq!(file.start, cursor);
            let section =
                &job.packet.candidate.changes[&file.repository].diff[file.start..file.end];
            assert!(section.starts_with(&format!("diff --git a/{} b/{}", file.path, file.path)));
            assert_eq!(file.hunks, 1);
            cursor = file.end;
        }
        assert_eq!(cursor, context.patch_bytes);
        let restored: Job = serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
        assert_eq!(restored.prompt().unwrap(), text);
    }
}

fn indexed() -> Job {
    let packet = packet();
    let mut job = Job {
        context: None,
        agent: None,
        routing: None,
        id: OperationId::new(),
        project: packet.candidate.input.project,
        packet,
    };
    job.prepare().unwrap();
    job
}

#[test]
fn missing_reordered_repeated_or_foreign_coverage_cannot_clear_review() {
    let mut job = indexed();
    let mut r = report(&job.packet);
    r.findings.clear();
    assert_eq!(job.assess(r.clone()), Err(Error::InvalidInput));
    let coverage = |files| {
        Some(Coverage {
            files,
            integration: "Checked merge ordering against both consumers".into(),
        })
    };
    for ids in [vec![1], vec![2, 1], vec![1, 1], vec![1, 2, 3], vec![]] {
        r.coverage = coverage(ids);
        assert_eq!(job.assess(r.clone()), Err(Error::InvalidInput));
    }
    r.coverage = coverage(vec![1, 2]);
    assert!(job.assess(r.clone()).unwrap().is_empty());
    let mut foreign = r.clone();
    foreign.vector.clear();
    assert!(job.assess(foreign).is_err());
    r.coverage.as_mut().unwrap().integration.clear();
    assert!(job.assess(r).is_err());
    job.context.as_mut().unwrap().files.pop();
    assert_eq!(job.prompt(), Err(Error::Stale));
}

#[test]
fn binary_submodule_duplicated_and_unmapped_sections_fail_closed() {
    for marker in [
        "Binary files a/src/other and b/src/other differ",
        "GIT binary patch",
        "new file mode 160000",
        "+bad\0text",
    ] {
        let mut job = indexed();
        job.packet
            .candidate
            .changes
            .values_mut()
            .next()
            .unwrap()
            .diff
            .push_str(&format!("\n{marker}\n"));
        assert_eq!(job.prepare(), Err(Error::UnsupportedPatch));
    }
    for path in ["src/other", "src/missing"] {
        let mut job = indexed();
        job.packet
            .candidate
            .changes
            .values_mut()
            .next()
            .unwrap()
            .diff
            .push_str(&format!("\ndiff --git a/{path} b/{path}\n+extra\n"));
        assert_eq!(job.prepare(), Err(Error::InvalidCandidate));
    }
}

#[test]
fn measured_bytes_include_escaping_and_respect_the_selected_context() {
    use crate::{
        profiles::{Catalog, Slot},
        routing::Policy,
    };
    let mut job = indexed();
    // Escaping this text twice comes close to the entire echo allocation.
    job.packet
        .candidate
        .changes
        .values_mut()
        .next()
        .unwrap()
        .diff
        .push_str(&"\\".repeat(60 * 1024));
    job.prepare().unwrap();
    let c = job.context.as_ref().unwrap();
    eprintln!("escaping: {} input, {} echo", c.input_bytes, c.echo_bytes);
    assert!(c.input_bytes < MAX_REVIEW_INPUT && c.echo_bytes > 240 * 1024);
    assert!(c.echo_bytes <= 256 * 1024);
    let pin = &Catalog::default().pins().agents[&Slot::Reviewer];
    let mut decision = Policy::default().preview(Slot::Reviewer, pin, None);
    let chosen = decision
        .alternatives
        .iter_mut()
        .find(|a| Some(a.model) == decision.chosen)
        .unwrap();
    chosen.candidate.context_tokens = Some(c.input_bytes as u64);
    job.routing = Some(Box::new(decision));
    assert_eq!(job.prepare(), Err(Error::ReviewTooLarge));
    job.routing = None;
    job.packet
        .candidate
        .changes
        .values_mut()
        .next()
        .unwrap()
        .diff
        .push_str(&"\\".repeat(5000));
    assert_eq!(job.prepare(), Err(Error::ReviewTooLarge));
    assert!(job.context.is_none());
}

#[test]
fn mode_only_and_empty_file_operations_accept_only_their_own_metadata() {
    for metadata in [
        "old mode 100755\nnew mode 100644",
        "new file mode 100644",
        "deleted file mode 100755",
    ] {
        let mut job = indexed();
        let change = job.packet.candidate.changes.values_mut().next().unwrap();
        change.diff = format!(
            "diff --git a/{FILE} b/{FILE}\n{metadata}\ndiff --git a/src/other b/src/other\nnew file mode 100755\n@@ -0,0 +1 @@\n+other\n"
        );
        job.context = None;
        assert!(!job.prompt().unwrap().contains("For a mode change"));
        job.prepare().unwrap();
        assert!(job.prompt().unwrap().contains("For a mode change"));
        let mut r = report(&job.packet);
        r.coverage = Some(Coverage {
            files: vec![1, 2],
            integration: "The changed entry no longer works with the consumer".into(),
        });
        r.findings[0].kind = Kind::Permissions;
        r.findings[0].evidence = metadata.lines().last().unwrap().into();
        let findings = job.assess(r.clone()).unwrap();
        assert!(findings[0].blocking());
        for invalid in [
            "new file mode 100755",
            "new mode 100755",
            "new mode",
            "+other",
        ] {
            r.findings[0].evidence = invalid.into();
            assert!(job.assess(r.clone()).is_err());
        }
        let mut p = job.packet;
        p.prior = findings;
        advance(&mut p);
        p.candidate.changes.values_mut().next().unwrap().diff = format!(
            "diff --git a/{FILE} b/{FILE}\nnew file mode 100755\ndiff --git a/src/other b/src/other\n@@ -0,0 +1 @@\n+other\n"
        );
        let fixed = p.assess(resolution(&p, "new file mode 100755")).unwrap();
        assert_eq!(fixed[0].disposition, Disposition::Resolved);
    }
}

#[test]
fn metadata_cannot_clear_an_unrelated_hunk_blocker() {
    let mut p = packet();
    p.prior = p.assess(report(&p)).unwrap();
    advance(&mut p);
    p.candidate.changes.values_mut().next().unwrap().diff =
        PATCH.replace("--- a/", "old mode 100755\nnew mode 100644\n--- a/");
    assert_eq!(
        p.assess(resolution(&p, "new mode 100644")),
        Err(Error::InvalidInput)
    );
}

#[test]
fn a_mode_repair_covers_only_the_outstanding_metadata_in_a_shared_unit() {
    let mut p = packet();
    let script = format!(
        "diff --git a/{FILE} b/{FILE}
new file mode 100644
--- /dev/null
+++ b/{FILE}
@@ -0,0 +1 @@
+first
diff --git a/src/other b/src/other
@@ -0,0 +1 @@
+other"
    );
    p.candidate.changes.values_mut().next().unwrap().diff = script.clone();
    let mut r = report(&p);
    r.findings.push(Observation {
        description: "The script cannot be executed".into(),
        impact: "Running it returns permission denied".into(),
        evidence: "new file mode 100644".into(),
        ..r.findings[0].clone()
    });
    p.prior = p.assess(r).unwrap();
    assert_eq!(p.prior[0].blocking_evidence.len(), 2);
    advance(&mut p);
    p.candidate.changes.values_mut().next().unwrap().diff = script.replace("100644", "100755");
    let mut partial = resolution(&p, "new file mode 100755");
    assert_eq!(p.assess(partial.clone()), Err(Error::InvalidInput));
    partial.findings = report(&p).findings;
    let active = p.assess(partial).unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].key, p.prior[0].key);
    assert_eq!(active[0].evidence, "+first");
    assert!(active[0].blocking());

    // Two new mode lines still cannot account for one text defect.
    p.candidate.changes.values_mut().next().unwrap().diff =
        PATCH.replace("--- a/", "old mode 100644\nnew mode 100755\n--- a/");
    assert_eq!(
        p.assess(resolution(&p, "old mode 100644\nnew mode 100755")),
        Err(Error::InvalidInput)
    );
    p.candidate.changes.values_mut().next().unwrap().diff = script
        .replace("100644", "100755")
        .replace("+first", "+corrected");
    for proof in [
        "new file mode 100755\n+corrected",
        "+corrected\nnew file mode 100755",
    ] {
        let fixed = p.assess(resolution(&p, proof)).unwrap();
        assert_eq!(fixed[0].disposition, Disposition::Resolved);
    }
}

#[test]
fn a_lockfile_and_sql_migration_both_need_exact_review_coverage() {
    let mut packet = packet();
    let owner = packet.candidate.checks[0].owner.clone();
    let change = packet.candidate.changes.values_mut().next().unwrap();
    change.owners.clear();
    change.diff.clear();
    for (path, line) in [
        ("src/web/package-lock.json", r#"{"lockfileVersion":3}"#),
        (
            "src/db/migrations/001 add città.sql",
            "ALTER TABLE sale ADD COLUMN city TEXT;",
        ),
    ] {
        change.owners.insert(path.to_owned(), owner.clone());
        change.diff.push_str(&format!(
            "diff --git a/{path} b/{path}\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1 @@\n+{line}\n"
        ));
    }
    let mut job = Job {
        context: None,
        agent: None,
        routing: None,
        id: OperationId::new(),
        project: packet.candidate.input.project,
        packet,
    };
    job.prepare().unwrap();
    let prompt = job.prompt().unwrap();
    let (_, encoded) = prompt.split_once("\nPacket:\n").unwrap();
    let data: serde_json::Value = serde_json::from_str(encoded).unwrap();
    assert_eq!(
        data["candidate"]["changes"],
        json!(job.packet.candidate.changes)
    );
    assert_eq!(job.context.as_ref().unwrap().files.len(), 2);
    let mut assessment = report(&job.packet);
    assessment.findings.clear();
    assessment.coverage = Some(Coverage {
        files: vec![1, 2],
        integration: "Checked database and client changes".into(),
    });
    assert!(job.assess(assessment.clone()).is_ok());
    assessment.coverage.as_mut().unwrap().files.pop();
    assert!(job.assess(assessment).is_err());
}

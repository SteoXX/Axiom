use super::{LocalCli, inspect, tests::launch_fixture, title};
use axiom_engine::{
    catalog::{Project, Registration, Repository, Target},
    defects::{
        Error as DefectError, Impact, Observation, Outcome, Probe, Receipt, Report, Source,
        WorkerDisposition,
    },
    execution,
    feature::{AgentStatus, Error},
    ids::{DefectId, OperationId, RepositoryId},
    implementation::{Implementation, Stage},
    inspection::Severity,
    planning::Generation,
    settings::Settings,
};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::Path};

fn selected(
    source: &Path,
    project: axiom_engine::clarification::ProjectId,
    count: usize,
) -> (Project, Vec<Observation>) {
    let repository = Repository {
        id: RepositoryId::new(),
        registration: Registration {
            profile: None,
            target: Target::Local(source.into()),
            base: "main".into(),
            checks: (1..=count)
                .map(|case| format!("check case-{case}"))
                .chain(std::iter::once("check wider-suite".into()))
                .collect(),
        },
    };
    let observations = (1..=count)
        .map(|case| {
            let report = Report {
                scenario: format!("case.{case}"),
                title: format!("Incorrect case {case}"),
                description: format!("Case {case} differs"),
                severity: Severity::Medium,
                steps: format!("Run case {case}"),
                expected: format!("expected-{case}"),
                observed: format!("observed-{case}"),
                impact: "Wrong result".into(),
                environment: "Synthetic fixture".into(),
                evidence: format!("evidence-{case}"),
            };
            let receipt = Receipt {
                exit: Some(0),
                output: format!("{}\n", report.observed),
                duration_ms: 10,
                changed: false,
            };
            Observation {
                pending: None,
                operation: OperationId::new(),
                probe: Probe {
                    project,
                    repository: repository.clone(),
                    command: repository.registration.checks[case - 1].clone(),
                    source: Source::Reported {
                        report: Box::new(report.clone()),
                        failure_line: String::new(),
                    },
                },
                base: "1".repeat(40).try_into().unwrap(),
                receipts: vec![receipt.clone(), receipt],
                outcome: Outcome::Confirmed,
                report: Some(report),
                defect: Some(DefectId::new()),
                repair: None,
            }
        })
        .collect();
    (
        Project {
            id: project,
            name: "Synthetic repair project".into(),
            local_t3: Some(project),
            archived: false,
            repositories: vec![repository],
        },
        observations,
    )
}

fn plan(project: &Project, observations: &[Observation]) -> Result<Generation, DefectError> {
    Generation::repair_plan(
        project,
        observations,
        "src".into(),
        Settings::default().effective().unwrap(),
        false,
        Impact::Routine,
    )
}

#[tokio::test]
async fn grouped_criteria_reach_the_worker_over_stdin() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("synthetic-t3");
    fs::write(
        &script,
        "#!/bin/sh\nset -eu\n[ \"$1\" = thread ] && [ \"$2\" = start ]\ncat > prompt\ncat receipt\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    let cli = LocalCli(script);
    let (run, report) = launch_fixture();
    let project_id = run.project.unwrap();
    let original = &report["thread"];
    fs::write(
        dir.path().join("receipt"),
        json!({
            "projectId": original["projectId"], "threadId": original["threadId"],
            "runId": original["latestRunId"]
        })
        .to_string(),
    )
    .unwrap();

    for count in [1, 3, 8] {
        let (project, mut observations) = selected(dir.path(), project_id, count);
        // Keep stable evidence association even if promotion order differs
        // from the registration order.
        observations.reverse();
        let generation = plan(&project, &observations).unwrap();
        let saved = generation.plan().unwrap();
        let worker = &saved.tasks[0];
        let suite = &saved.tasks[1];
        assert_eq!(worker.checks.len(), 1);
        assert_eq!(suite.checks.len(), count + 1);
        assert_eq!(
            suite
                .checks
                .iter()
                .map(|check| &check.command)
                .collect::<Vec<_>>(),
            project.repositories[0]
                .registration
                .checks
                .iter()
                .collect::<Vec<_>>()
        );
        let mut correction = worker.clone();
        correction.id = "correct".to_owned().try_into().unwrap();
        correction.objective = "Correct the interrupted integration".into();

        for task in [worker, &correction] {
            let work = execution::request(&generation, task).unwrap();
            assert_eq!(work.command, observations[0].probe.command);
            let selected_ids: Vec<_> = observations.iter().map(|row| row.defect.unwrap()).collect();
            assert_eq!(work.repair_defects, selected_ids);
            let mut run = run.clone();
            let text = work.prompt();
            run.implementation = Some(Implementation {
                request: work,
                stage: Stage::Worker,
                candidate: None,
                evidence: None,
            });
            let receipt = cli.launch_feature(&run, &text, 5).await.unwrap();
            let sent = fs::read_to_string(dir.path().join("prompt")).unwrap();
            let (brief, criteria) = sent.split_once("\n\nAcceptance criteria\n").unwrap();
            assert_eq!(criteria.matches("Defect ").count(), count);
            for (row, block) in observations.iter().zip(criteria.split("\n\n")) {
                let defect = row.defect.unwrap();
                let observation = row.operation;
                let report = row.report.as_ref().unwrap();
                assert!(brief.contains(&format!("Defect {defect} · Observation {observation}")));
                assert!(brief.contains(&report.evidence));
                assert!(brief.contains("Write only within: src"));
                assert!(block.starts_with(&format!("Defect {defect} · {}", report.scenario)));
                assert!(block.contains(&format!("Expected: {:?}", report.expected)));
                assert!(block.contains(&format!(
                    "Observed on original revision: {:?}",
                    report.observed
                )));
                assert!(block.contains(&format!("Regression: {:?}", row.probe.command)));
            }
            let mut projection = report.clone();
            projection["thread"]["title"] = json!(title(&run));
            projection["thread"]["branch"] = json!(run.branch);
            projection["thread"]["worktreePath"] = Value::Null;
            projection["messages"][0]["text"] = json!(sent);
            let statuses = [
                ("addressed", WorkerDisposition::Addressed),
                ("unresolved", WorkerDisposition::Unresolved),
                ("unverified", WorkerDisposition::Unverified),
            ];
            let answers: Vec<_> = selected_ids.iter().zip(statuses.iter().cycle()).collect();
            projection["messages"][1]["text"] = json!(
                answers
                    .iter()
                    .map(|(id, (text, _))| format!("AXIOM_DISPOSITION {id} {text}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            let completed = inspect(&projection, &run, receipt.thread).unwrap();
            assert_eq!(completed.status, AgentStatus::Completed);
            assert_eq!(
                completed.dispositions,
                answers
                    .into_iter()
                    .map(|(&id, &(_, status))| (id, status))
                    .collect()
            );
            for status in ["failed", "interrupted"] {
                let mut stopped = projection.clone();
                stopped["thread"]["status"] = json!(status);
                stopped["messages"].as_array_mut().unwrap().truncate(1);
                let binding = inspect(&stopped, &run, receipt.thread).unwrap();
                assert_eq!(
                    binding.dispositions,
                    selected_ids
                        .iter()
                        .map(|&id| (id, WorkerDisposition::Unverified))
                        .collect()
                );
            }
            if let [first, second, third, fourth, ..] = selected_ids.as_slice() {
                let mut excerpts = projection["messages"].as_array().unwrap().clone();
                let mut final_answer = excerpts[1].clone();
                final_answer["text"] = json!(format!(
                    "AXIOM_DISPOSITION {first} unresolved\nAXIOM_DISPOSITION {second} addressed\nAXIOM_DISPOSITION {second} unresolved\nAXIOM_DISPOSITION {third} malformed\nAXIOM_DISPOSITION {fourth} addressed extra\nAXIOM_DISPOSITION {} addressed",
                    DefectId::new()
                ));
                excerpts.push(final_answer);
                projection["messages"] = json!(excerpts);
                let completed = inspect(&projection, &run, receipt.thread).unwrap();
                assert_eq!(completed.status, AgentStatus::Completed);
                assert_eq!(
                    completed.dispositions,
                    selected_ids
                        .iter()
                        .map(|&id| (
                            id,
                            if id == *first {
                                WorkerDisposition::Unresolved
                            } else {
                                WorkerDisposition::Unverified
                            },
                        ))
                        .collect()
                );
                let mut legacy = serde_json::to_value(completed).unwrap();
                legacy.as_object_mut().unwrap().remove("dispositions");
                let decoded: axiom_engine::feature::Binding =
                    serde_json::from_value(legacy).unwrap();
                assert!(decoded.dispositions.is_empty());
            }
            projection["messages"][0]["text"] = json!(format!(
                "{brief}\n\nAcceptance criteria\nfirst criterion only"
            ));
            assert!(inspect(&projection, &run, receipt.thread).is_err());
        }
    }
}

#[test]
fn rejects_partial_duplicate_and_oversized_criteria_before_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let project_id = launch_fixture().0.project.unwrap();
    let (project, mut observations) = selected(dir.path(), project_id, 3);
    let mut generation = plan(&project, &observations).unwrap();
    let plan_snapshot = generation
        .workspace
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap();
    let worker = plan_snapshot.tasks[0].clone();
    plan_snapshot.repair_criteria.as_mut().unwrap().pop();
    assert_eq!(
        execution::request(&generation, &worker),
        Err(Error::InvalidInput)
    );

    for remove in [false, true] {
        let mut saved = serde_json::to_value(plan(&project, &observations).unwrap()).unwrap();
        let plan = saved["workspace"]["plan"].as_object_mut().unwrap();
        if remove {
            plan.remove("repair_criteria");
        } else {
            plan.insert("repair_criteria".into(), Value::Null);
        }
        let generation: Generation = serde_json::from_value(saved).unwrap();
        assert_eq!(
            execution::request(&generation, &worker),
            Err(Error::InvalidInput)
        );
    }

    let mut duplicate = observations.clone();
    duplicate[1].defect = duplicate[0].defect;
    assert_eq!(plan(&project, &duplicate), Err(DefectError::Denied));
    duplicate[1] = duplicate[0].clone();
    duplicate[1].defect = Some(DefectId::new());
    duplicate[1].operation = OperationId::new();
    assert_eq!(plan(&project, &duplicate), Err(DefectError::Denied));

    // The individual report and reproduction are valid. The whole repair
    // request still exceeds the worker envelope once rendered.
    let row = &mut observations[0];
    let report = row.report.as_mut().unwrap();
    report.evidence = "v".repeat(4_096);
    let Source::Reported {
        report: original, ..
    } = &mut row.probe.source
    else {
        unreachable!()
    };
    **original = report.clone();
    assert!(report.valid());
    assert_eq!(plan(&project, &observations), Err(DefectError::Invalid));
}

fn old_plan(project: &Project, observations: &[Observation]) -> Generation {
    let mut generation = serde_json::to_value(plan(project, observations).unwrap()).unwrap();
    let saved = generation["workspace"]["plan"].as_object_mut().unwrap();
    saved.remove("repair_criteria");
    saved.remove("repair_criteria_version");
    saved["tasks"][0]["objective"] = json!("Original reproduction instructions");
    serde_json::from_value(generation).unwrap()
}

#[test]
fn older_fixed_plans_keep_all_numbered_criteria_for_future_workers() {
    let dir = tempfile::tempdir().unwrap();
    let project_id = launch_fixture().0.project.unwrap();
    let (project, observations) = selected(dir.path(), project_id, 3);
    let mut generation = old_plan(&project, &observations);
    let mut correction = generation.plan().unwrap().tasks[0].clone();
    correction.id = "correct".to_owned().try_into().unwrap();
    correction.objective = "Correct the current failure".into();
    let request = execution::request(&generation, &correction).unwrap();
    assert!(request.brief.contains("Original reproduction instructions"));
    assert_eq!(
        request.criteria.lines().collect::<Vec<_>>(),
        [
            "1 · case.1 · expected-1",
            "2 · case.2 · expected-2",
            "3 · case.3 · expected-3",
        ]
    );
    let shorter_brief = request
        .brief
        .split_once("\nReport each criterion")
        .unwrap()
        .0;
    let original = &mut generation
        .workspace
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .tasks[0];
    let room = axiom_engine::clarification::MAX_INPUT - shorter_brief.len();
    original.objective.push_str(&"x".repeat(room));
    let full = execution::request(&generation, &correction).unwrap();
    assert_eq!(full.brief.len(), axiom_engine::clarification::MAX_INPUT);
    assert_eq!(full.criteria, request.criteria);
    generation
        .workspace
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .tasks[0]
        .objective
        .push('x');
    assert_eq!(
        execution::request(&generation, &correction),
        Err(Error::InvalidInput)
    );
}

#[test]
fn empty_evidence_still_points_to_confirmed_original_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let project_id = launch_fixture().0.project.unwrap();
    let (project, mut observations) = selected(dir.path(), project_id, 1);
    let observation = &mut observations[0];
    observation.report.as_mut().unwrap().evidence.clear();
    let Source::Reported { report, .. } = &mut observation.probe.source else {
        unreachable!()
    };
    report.evidence.clear();
    let generation = plan(&project, &observations).unwrap();
    let worker = &generation.plan().unwrap().tasks[0];
    let brief = execution::request(&generation, worker).unwrap().brief;

    assert!(brief.contains(&format!(
        "Original reproductions on {}",
        observations[0].base
    )));
    assert!(brief.contains(&format!("Observation {}", observations[0].operation)));
    assert!(brief.contains("Confirmed twice on the original revision, exit 0 both times."));
}

#[test]
fn older_single_criterion_uses_the_original_size_allowance() {
    let dir = tempfile::tempdir().unwrap();
    let project_id = launch_fixture().0.project.unwrap();
    let (project, observations) = selected(dir.path(), project_id, 1);
    let mut generation = old_plan(&project, &observations);
    let request = execution::request(&generation, &generation.plan().unwrap().tasks[0]).unwrap();
    let brief = request
        .brief
        .split_once("\nReport each criterion")
        .unwrap()
        .0;
    generation.input.criteria[0] = "x".repeat(4_096);
    let worker = &mut generation
        .workspace
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .tasks[0];
    worker
        .objective
        .push_str(&"y".repeat(7_500 - 4_096 - brief.len()));
    let request = execution::request(&generation, &generation.plan().unwrap().tasks[0]).unwrap();
    assert_eq!(request.criteria, generation.input.criteria[0]);
    assert_eq!(request.brief.len() + request.criteria.len(), 7_500);
    assert!(request.repair_defects.is_empty());
}

#[tokio::test]
async fn bad_correction_requests_do_not_reach_the_worker() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("synthetic-t3");
    fs::write(&script, "#!/bin/sh\ncat > started\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    let cli = LocalCli(script);
    let (run, _) = launch_fixture();
    let (project, observations) = selected(dir.path(), run.project.unwrap(), 3);
    let generation = plan(&project, &observations).unwrap();
    let mut malformed = generation.clone();
    malformed
        .workspace
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .repair_criteria
        .as_mut()
        .unwrap()
        .pop();
    let mut correction = generation.plan().unwrap().tasks[0].clone();
    correction.id = "correct".to_owned().try_into().unwrap();
    let mut oversized = correction.clone();
    oversized.objective = "z".repeat(4_096);

    for (generation, task) in [(&malformed, &correction), (&generation, &oversized)] {
        let request = execution::request(generation, task);
        if let Ok(request) = &request {
            let _ = cli.launch_feature(&run, &request.prompt(), 5).await;
        }
        assert_eq!(request, Err(Error::InvalidInput));
    }
    assert!(!dir.path().join("started").exists());
}

#[test]
fn distinct_registered_diagnostics_keep_their_own_exact_command_keys() {
    let dir = tempfile::tempdir().unwrap();
    let (mut project, mut observations) =
        selected(dir.path(), launch_fixture().0.project.unwrap(), 2);
    let repo = &mut project.repositories[0];
    repo.registration.checks[1] = "check 'case-1'".into();
    for (i, row) in observations.iter_mut().enumerate() {
        row.probe.repository = repo.clone();
        row.probe.command.clone_from(&repo.registration.checks[i]);
        let Source::Reported { failure_line, .. } = &mut row.probe.source else {
            unreachable!()
        };
        *failure_line = format!("failure {i}");
        for receipt in &mut row.receipts {
            receipt.exit = Some(1);
            receipt.output = "failure 0\nfailure 1\n".into();
        }
    }
    let g = plan(&project, &observations).unwrap();
    let request = execution::request(&g, &g.plan().unwrap().tasks[0]).unwrap();
    for row in observations {
        assert!(
            request
                .criteria
                .contains(&format!("Regression: {:?}", row.probe.command))
        );
    }
}

mod usage;

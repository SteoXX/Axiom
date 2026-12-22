//! Comparison inputs also run on the M12F.2 source tree.
use super::*;
use axiom_engine::checks::{Availability, CheckId, Definition, Kind, Profile};
use std::collections::{BTreeMap, BTreeSet};

async fn send(
    cli: &LocalCli,
    mut run: axiom_engine::feature::Run,
    g: &Generation,
    task: usize,
) -> String {
    let request = execution::request(g, &g.plan().unwrap().tasks[task]).unwrap();
    run.implementation = Some(Implementation {
        request,
        stage: Stage::Worker,
        candidate: None,
        evidence: None,
    });
    send_saved(cli, &run).await
}

async fn send_saved(cli: &LocalCli, run: &axiom_engine::feature::Run) -> String {
    let (_, data) = launch_fixture();
    fs::write(
        run.path.join("receipt"),
        json!({
            "projectId": run.project,
            "threadId": data["thread"]["threadId"],
            "runId": data["thread"]["latestRunId"]
        })
        .to_string(),
    )
    .unwrap();
    let text = run.implementation.as_ref().unwrap().request.prompt();
    cli.launch_feature(run, &text, 5).await.unwrap();
    let sent = fs::read_to_string(run.path.join("prompt")).unwrap();
    assert_eq!(sent, super::super::prompt(run, &text));
    sent
}

fn report(label: &str, prompt: &str, criteria: usize) {
    let mut seen = BTreeSet::new();
    let duplicate_lines: usize = prompt
        .split_inclusive('\n')
        .filter(|line| !line.trim().is_empty() && !seen.insert(*line))
        .map(str::len)
        .sum();
    println!(
        "CONTEXT {label} bytes={} duplicate_line_bytes={duplicate_lines} criteria={criteria}",
        prompt.len(),
    );
}

#[tokio::test]
async fn compare_context_on_adapter_stdin() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("synthetic-t3");
    fs::write(
        &script,
        "#!/bin/sh\nset -eu\n[ \"$1\" = thread ] && [ \"$2\" = start ]\ncat > prompt\ncat receipt\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    let cli = LocalCli(script);
    let (mut run, _) = launch_fixture();
    run.path = dir.path().to_owned();

    if let Some(path) = std::env::var_os("AXIOM_M12F3_CONTEXT_FIXTURE") {
        let saved: Vec<axiom_engine::feature::Run> =
            serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(saved.len(), 3);
        for (index, mut saved) in saved.into_iter().enumerate() {
            // The owned simulator's working directory is disposable. Keep
            // the actual saved request, run identity, branch and base.
            saved.path.clone_from(&run.path);
            let sent = send_saved(&cli, &saved).await;
            let ids = &saved
                .implementation
                .as_ref()
                .unwrap()
                .request
                .repair_defects;
            assert_eq!(ids.len(), 3);
            assert!(ids.iter().all(|id| sent.contains(&id.to_string())));
            report(&format!("recovery-{index}"), &sent, ids.len());
        }
    }

    let (project, observations) = selected(dir.path(), run.project.unwrap(), 3);
    let grouped = plan(&project, &observations).unwrap();
    let grouped_prompt = send(&cli, run.clone(), &grouped, 0).await;
    for o in &observations {
        let report = o.report.as_ref().unwrap();
        assert!(grouped_prompt.contains(&report.expected));
        assert!(grouped_prompt.contains(&format!("Defect {}", o.defect.unwrap())));
        assert!(grouped_prompt.contains(&o.probe.command));
    }
    report("grouped-three", &grouped_prompt, 3);

    let mut raw = serde_json::to_value(&grouped).unwrap();
    raw["workspace"]["plan"]
        .as_object_mut()
        .unwrap()
        .remove("repair_criteria_version");
    let mut simple: Generation = serde_json::from_value(raw).unwrap();
    let task = &mut simple.workspace.as_mut().unwrap().plan.as_mut().unwrap();
    task.repair = None;
    task.repair_criteria = None;
    task.assertions.clear();
    task.tasks.truncate(1);
    let worker = &mut task.tasks[0];
    let objective = "Display a clear validation error beside the amount field, preserve focus and retain typed values when submitting an invalid amount.";
    simple.input.brief = objective.into();
    worker.title = "Show validation errors".into();
    worker.objective = objective.into();
    worker.outputs = vec!["Validation message and test".into()];
    simple.input.criteria =
        vec!["Keep the invalid amount visible and focus the first invalid field.".into()];
    let simple_prompt = send(&cli, run.clone(), &simple, 0).await;
    assert!(simple_prompt.contains(&simple.input.criteria[0]));
    let expected_occurrences = if std::env::var_os("AXIOM_M12F3_BASELINE").is_some() {
        2
    } else {
        1
    };
    assert_eq!(
        simple_prompt.matches(objective).count(),
        expected_occurrences
    );
    report("simple", &simple_prompt, 1);

    let mut multi = simple;
    let workspace = multi.workspace.as_mut().unwrap();
    let task = &mut workspace.plan.as_mut().unwrap().tasks;
    task[0].scopes[0].write = vec!["src/client".into()];
    let mut second = task[0].clone();
    second.id = "service".to_owned().try_into().unwrap();
    second.title = "Validate service input".into();
    second.objective = "Preserve the public response contract for valid requests.".into();
    second.scopes[0].write = vec!["src/service".into()];
    second.checks[0].criterion = 2.try_into().unwrap();
    task.push(second);
    multi
        .input
        .criteria
        .push("Return a validation error through the service API.".into());
    let first = send(&cli, run.clone(), &multi, 0).await;
    let second = send(&cli, run.clone(), &multi, 1).await;
    assert!(first.contains(&multi.input.criteria[0]));
    assert!(second.contains(&multi.input.criteria[1]));
    assert!(!first.contains(&multi.input.criteria[1]));
    assert!(!second.contains(&multi.input.criteria[0]));
    report("multi-client", &first, 1);
    report("multi-service", &second, 1);

    // One scoped worker in a repository with hundreds of component roots.
    // The setup contributes no actions to the measured compose/launch path.
    let mut components = BTreeMap::new();
    for index in 0..256 {
        let name = format!("src/unrelated-{index:03}");
        let directory = dir.path().join(&name);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("README.md"), "# Unrelated component\n").unwrap();
        components.insert(name, vec![]);
    }
    components.insert("src/client".into(), vec!["src/shared".into()]);
    let workspace = multi.workspace.as_mut().unwrap();
    let command = workspace.plan.as_ref().unwrap().tasks[0].checks[0]
        .command
        .clone();
    workspace.registrations[0].registration.profile = Some(Profile {
        revision: 1,
        components,
        checks: vec![Definition {
            id: CheckId("client".into()),
            name: "Client check".into(),
            origin: "Fixture".into(),
            command,
            cwd: "src/client".into(),
            paths: vec!["src/client".into()],
            prerequisites: vec![],
            platforms: vec![],
            kind: Kind::Unit,
            dependencies: vec![],
            timeout_secs: 30,
            approved: true,
            required: true,
            availability: Availability::Available,
        }],
        ..Profile::default()
    });
    let large = send(&cli, run, &multi, 0).await;
    assert!(large.contains(&multi.input.criteria[0]));
    assert!(!large.contains("unrelated-"));
    if std::env::var_os("AXIOM_M12F3_BASELINE").is_none() {
        assert!(large.contains("src/shared") && large.contains("writer check in \"src/client\""));
    }
    report("large-client", &large, 1);
}

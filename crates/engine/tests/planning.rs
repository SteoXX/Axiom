use axiom_engine::{
    clarification::ProjectId,
    ids::{RepositoryId, RequestId, RunId},
    linked::Target,
    planning::*,
};

fn id(name: &str) -> TaskId {
    TaskId::try_from(name.to_owned()).unwrap()
}

fn fixture() -> (Input, Vec<Task>) {
    let project = ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap();
    let repo = Repository {
        id: RepositoryId::new(),
        project,
        target: Target::Local,
        conventions: "Tests live beside each module".into(),
        read: vec![".".into()],
        write: vec!["src".into()],
        capabilities: vec![Capability::Read, Capability::Write, Capability::Check],
        commands: vec!["cargo test".into()],
    };
    let task = |name: &str, deps: &[&str], criterion| {
        let area = format!("src/{name}");
        Task {
            id: id(name),
            title: name.into(),
            objective: format!("Implement the filter in {name}"),
            dependencies: deps.iter().map(|d| id(d)).collect(),
            project,
            target: Target::Local,
            scopes: vec![Scope {
                repository: repo.id,
                read: vec![area.clone()],
                write: vec![area],
            }],
            role: Role::Developer,
            capabilities: repo.capabilities.clone(),
            outputs: vec![format!("tested {name}")],
            checks: vec![Check {
                criterion: std::num::NonZeroU16::new(criterion).unwrap(),
                repository: repo.id,
                command: repo.commands[0].clone(),
            }],
        }
    };
    let tasks = vec![
        task("contract", &[], 1),
        task("api", &["contract"], 1),
        task("client", &["contract"], 2),
        task("journey", &["client", "api"], 2),
    ];
    let input = Input {
        project,
        request: RequestId::new(),
        run: RunId::new(),
        brief: "Add a filter".into(),
        criteria: vec!["API filters correctly".into(), "Client uses filter".into()],
        repositories: vec![repo],
        single_task: false,
    };
    (input, tasks)
}

fn check(edit: impl FnOnce(&mut Input, &mut Vec<Task>)) -> Result<(), Invalid> {
    let (mut input, mut tasks) = fixture();
    edit(&mut input, &mut tasks);
    Proposal::Plan {
        rationale: "Independent work on one contract".into(),
        tasks,
    }
    .validate(&input)
}

#[test]
fn single_task_and_fork_join_with_stable_owners() {
    check(|input, tasks| {
        input.single_task = true;
        let second = tasks[2].checks[0].clone();
        tasks.truncate(1);
        tasks[0].checks.push(second);
    })
    .unwrap();
    check(|_, tasks| {
        tasks[3].scopes = tasks[0].scopes.clone(); // transitively ordered
        tasks.reverse(); // IDs, not list indices
    })
    .unwrap();
    check(|input, tasks| {
        let mut client = input.repositories[0].clone();
        client.id = RepositoryId::new();
        tasks[2].scopes[0].repository = client.id;
        tasks[2].checks[0].repository = client.id;
        let scope = tasks[2].scopes[0].clone();
        tasks[3].scopes.push(scope);
        input.repositories.push(client);
    })
    .unwrap();
    assert_eq!(check(|i, _| i.single_task = true), Err(Invalid::TaskCount));
}

#[test]
fn reject_invalid_edges_duplicate_nodes_and_disconnected_results() {
    assert_eq!(
        check(|_, t| t[0].dependencies.push(id("journey"))),
        Err(Invalid::Cycle)
    );
    assert_eq!(
        check(|_, t| t[2].dependencies.push(id("absent"))),
        Err(Invalid::Dependency(id("absent")))
    );
    assert_eq!(
        check(|_, t| t[2].dependencies.push(id("contract"))),
        Err(Invalid::Dependency(id("client")))
    );
    assert_eq!(
        check(|_, t| t[1].id = id("client")),
        Err(Invalid::DuplicateTask(id("client")))
    );
    assert_eq!(
        check(|_, t| t[3].dependencies.clear()),
        Err(Invalid::MissingJoin)
    );
    assert!(TaskId::try_from("  ".to_owned()).is_err());
}

#[test]
fn reject_broader_scopes_and_unavailable_capabilities() {
    let other = ProjectId::parse("01111111-2222-4333-a444-555555555556").unwrap();
    assert_eq!(
        check(|i, _| i.repositories[0].project = other),
        Err(Invalid::ForeignProject)
    );
    assert_eq!(
        check(|_, t| t[1].project = other),
        Err(Invalid::ForeignProject)
    );
    assert_eq!(
        check(|_, t| t[1].target = Target::Linked(None)),
        Err(Invalid::UnsupportedTarget)
    );
    assert_eq!(
        check(|i, _| i.repositories[0].target = Target::Linked(None)),
        Err(Invalid::UnsupportedTarget)
    );
    let unknown = RepositoryId::new();
    assert_eq!(
        check(|_, t| t[1].scopes[0].repository = unknown),
        Err(Invalid::Repository(unknown))
    );
    for path in [
        "src2",
        "src/../other",
        "src//a",
        "src/.git",
        "src\\file",
        "C:/src",
        "/src",
        "src/.",
        "src/*",
        "src/a.",
    ] {
        assert!(
            matches!(
                check(|_, t| {
                    t[1].scopes[0].read = vec![".".into()];
                    t[1].scopes[0].write = vec![path.into()];
                }),
                Err(Invalid::Scope(_))
            ),
            "{path}"
        );
    }
    assert!(matches!(
        check(|i, _| {
            i.repositories[0].capabilities.pop();
        }),
        Err(Invalid::Capability(_))
    ));
    assert_eq!(
        check(|_, t| t[1].role = Role::Verifier),
        Err(Invalid::Contradiction(id("api")))
    );
    assert_eq!(
        check(|_, t| {
            t[1].capabilities.pop();
        }),
        Err(Invalid::Contradiction(id("api")))
    );
    assert!(matches!(
        check(|_, t| t[2].scopes[0].read.push("src/API/sub".into())),
        Err(Invalid::ConflictingScopes(..))
    ));
    assert!(matches!(
        check(|_, t| t[2].scopes = t[1].scopes.clone()),
        Err(Invalid::ConflictingScopes(..))
    ));
}

#[test]
fn require_real_outputs_and_scoped_checks_covering_all_criteria() {
    assert_eq!(
        check(|i, _| i.criteria.push("more".into())),
        Err(Invalid::UncoveredCriterion(3))
    );
    assert_eq!(check(|_, t| t[0].outputs.clear()), Err(Invalid::EmptyField));
    assert_eq!(
        check(|_, t| t[0].objective.clear()),
        Err(Invalid::EmptyField)
    );
    assert_eq!(
        check(|_, t| t[0].checks.clear()),
        Err(Invalid::Check(id("contract")))
    );
    assert_eq!(
        check(|_, t| t[0].checks[0].command = "different".into()),
        Err(Invalid::Check(id("contract")))
    );
    assert_eq!(
        check(|_, t| t[0].checks[0].repository = RepositoryId::new()),
        Err(Invalid::Check(id("contract")))
    );
    assert_eq!(
        check(|_, t| t[0].checks[0].criterion = 3.try_into().unwrap()),
        Err(Invalid::Check(id("contract")))
    );
}

#[test]
fn read_only_context_does_not_grant_check_or_write_access() {
    let context = RepositoryId::new();
    let add_context = |input: &mut Input, tasks: &mut Vec<Task>| {
        let mut reference = input.repositories[0].clone();
        reference.id = context;
        reference.write.clear();
        reference.commands.clear();
        reference.capabilities = vec![Capability::Read];
        tasks[0].scopes.push(Scope {
            repository: context,
            read: reference.read.clone(),
            write: vec![],
        });
        input.repositories.push(reference);
    };
    check(add_context).unwrap();
    assert_eq!(
        check(|input, tasks| {
            add_context(input, tasks);
            tasks[0].checks[0].repository = context;
            input.repositories[1]
                .commands
                .push(tasks[0].checks[0].command.clone());
        }),
        Err(Invalid::Capability(context))
    );
    assert_eq!(
        check(|input, tasks| {
            add_context(input, tasks);
            tasks[0].scopes[1].write.push("src".into());
        }),
        Err(Invalid::Scope(context))
    );
}

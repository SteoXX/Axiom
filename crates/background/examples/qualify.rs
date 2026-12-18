//! Private Linux M7C client. All effects go through a running engine.
//! Redirect stdout to a private file, as snapshots contain local run data.
use axiom_background::{
    Client, ScheduleCommand,
    workflows::{Command, Implementation, NewPlan, Revision, review},
};
use axiom_engine::{
    catalog::{Change, Registration, Target},
    clarification::ProjectId,
    feature,
    ids::{RequestId, RunId},
    implementation,
    planning::{
        Journal, Model, Scope,
        review::{Edit, Request},
    },
    scheduler::{Provider, Requirements},
};
use axiom_infrastructure::SqliteJournal;
use std::{env, fs, path::PathBuf};

const CONVENTIONS: &str = concat!(
    "Exactly three tasks A B C. A and B have no dependencies and run in parallel. ",
    "C depends on both A and B. A and B are Developer with Read Write Check, C is ",
    "Verifier with Read Check only. Use one scope and one registered check per ",
    "task with the exact command and repository ID. A criterion 1 backend: read ",
    "and write only catalog.py, backend check. B criterion 2 frontend: read and ",
    "write only view.py, frontend check. C criterion 3: read path . and no write ",
    "paths, joined check. Axiom commits and checks. No extra tasks, no questions."
);

fn show(value: impl serde::Serialize) {
    println!("{}", serde_json::to_string(&value).unwrap());
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let dir = PathBuf::from(env::var_os("AXIOM_DATA_DIR").unwrap());
    let root = dir.parent().unwrap();
    assert_eq!(
        env::var_os("AXIOM_M7_LEDGER").map(PathBuf::from),
        Some(root.join("m7.turns")),
        "Use an isolated M7C profile"
    );
    let client = Client::attach(&dir).await.unwrap();
    let db = SqliteJournal::open_read_only(&dir).await.unwrap();
    let action = env::args().nth(1).unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/m7c")
        .canonicalize()
        .unwrap();
    let check = |mode: &str| format!("python3 -B '{}' {mode}", source.join("verify.py").display());
    let brief = |name: &str| fs::read_to_string(source.join(format!("{name}.txt"))).unwrap();
    let run_path = root.join("inventory.run");
    let run = || RunId::parse(fs::read_to_string(&run_path).unwrap().trim()).unwrap();
    let catalog = db.catalog().await.unwrap();
    assert!(catalog.projects.len() <= 1);
    if let Some(project) = catalog.projects.first() {
        assert_eq!(project.name, "Inventory");
    }
    let cmd =
        match action.as_str() {
            "status" => return show(client.status().await.unwrap()),
            "discover" => Command::Eligibility,
            "create" => {
                let id = ProjectId::parse(&env::args().nth(2).unwrap()).unwrap();
                Command::Catalog(
                    catalog.revision,
                    Change::Create("Inventory".into(), Some(id)),
                )
            }
            "attach" => {
                let registration = Registration {
                    target: Target::Local(root.join("axiom/inventory")),
                    base: "main".into(),
                    checks: ["backend", "frontend", "joined"].map(check).to_vec(),
                };
                Command::Catalog(
                    catalog.revision,
                    Change::Attach(catalog.projects[0].id, registration),
                )
            }
            "plan" => {
                use std::io::Write;
                let project = catalog.projects[0].clone();
                let settings = db.settings(project.id).await.unwrap().effective().unwrap();
                let text = brief("inventory");
                let mut criteria: Vec<_> = text.lines().skip(1).map(String::from).collect();
                criteria.push(concat!(
                "Joined verification on both contributions must preserve the main.py interface",
                " and pass the registered joined check."
            ).into());
                let request = Request {
                    request: RequestId::new(),
                    run: RunId::new(),
                    brief: text,
                    criteria,
                    conventions: CONVENTIONS.into(),
                    repositories: vec![Scope {
                        repository: project.repositories[0].id,
                        read: vec![".".into()],
                        write: vec!["catalog.py".into(), "view.py".into()],
                    }],
                    impacts: Default::default(),
                };
                let mut file = fs::File::create_new(run_path).unwrap();
                writeln!(file, "{}", request.run).unwrap();
                file.sync_all().unwrap();
                Command::Plan(Box::new(NewPlan {
                    project,
                    request,
                    settings,
                    model: Model::SolHigh,
                }))
            }
            "generation" | "approve" | "enqueue" | "inspect" => {
                let g = db.generation(run()).await.unwrap().unwrap();
                match action.as_str() {
                    "generation" => return show(g),
                    "enqueue" => {
                        let resources = g
                            .plan()
                            .unwrap()
                            .tasks
                            .iter()
                            .map(|t| (t.id.clone(), Requirements::default()))
                            .collect();
                        let command = ScheduleCommand::Enqueue(Box::new(g), resources);
                        return show(client.schedule(command).await);
                    }
                    "inspect" => Command::Revise(Box::new(g), Revision::Inspect),
                    _ => Command::Revise(Box::new(g), Revision::Edit(Box::new(Edit::Approve))),
                }
            }
            "expenses" => {
                let request = implementation::Request {
                brief: brief("expenses"),
                criteria: concat!(
                    "Match the specified CSV bytes for all supplied categories and preserve the ",
                    "original journal."
                ).into(),
                command: check("expenses"),
            };
                Command::Implement(
                    0,
                    Implementation::Start(root.join("axiom/expenses"), request),
                )
            }
            "expense" | "verify" | "reconcile-expense" => {
                let f = feature::Journal::current(&db).await.unwrap().unwrap();
                let intent = match action.as_str() {
                    "expense" => return show(f),
                    "verify" => Implementation::Verify,
                    _ => Implementation::Inspect,
                };
                Command::Implement(f.revision, intent)
            }
            "schedule" | "review" | "reviewed" | "repair" | "reconcile" | "inspect-review" => {
                let run = run();
                let s = db
                    .schedule(run, &Provider::default())
                    .await
                    .unwrap()
                    .unwrap();
                if action == "schedule" {
                    return show(s);
                }
                if action == "reconcile" {
                    return show(client.schedule(ScheduleCommand::Inspect(s)).await);
                }
                let r = db.review(run).await.unwrap();
                if action == "reviewed" {
                    return show(r);
                }
                let request = review::Request {
                    run,
                    sequence: s.sequence,
                    revision: r.map(|r| r.revision),
                    limits: db.review_limits(run).await.unwrap(),
                };
                let intent = match action.as_str() {
                    "repair" => review::Action::Repair,
                    "inspect-review" => review::Action::Inspect,
                    _ => review::Action::Only,
                };
                Command::Review(request, intent)
            }
            "preview" => Command::Preview(run()),
            _ => panic!("Unknown action"),
        };
    show(client.workflow(cmd).await);
}

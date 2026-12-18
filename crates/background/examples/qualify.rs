//! Read existing M7C snapshots. The original live trial is closed.
use axiom_engine::{feature, ids::RunId, planning::Journal};
use axiom_infrastructure::SqliteJournal;
use std::{env, fs, path::PathBuf};

fn show(value: impl serde::Serialize) {
    println!("{}", serde_json::to_string(&value).unwrap());
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let dir = PathBuf::from(env::var_os("AXIOM_DATA_DIR").unwrap());
    let db = SqliteJournal::open_read_only(&dir).await.unwrap();
    match env::args().nth(1).as_deref() {
        Some("generation") => {
            let path = dir.parent().unwrap().join("inventory.run");
            let run = RunId::parse(fs::read_to_string(path).unwrap().trim()).unwrap();
            show(db.generation(run).await.unwrap());
        }
        Some("expense") => show(feature::Journal::current(&db).await.unwrap()),
        _ => panic!("M7C is closed. Select generation or expense for read-only inspection."),
    }
}

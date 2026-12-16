use axiom_engine::{Engine, WorkspaceSnapshot};

#[test]
fn a_new_workspace_has_no_projects() {
    let engine = Engine::default();
    assert_eq!(engine.workspace(), WorkspaceSnapshot { project_count: 0 });
}

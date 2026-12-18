use axiom_engine::{
    planning::Model,
    profiles::{Billing, Catalog, Change, Error, Grant, Role, Slot, Target, Tool},
};

#[test]
fn copies_are_versioned_and_reset_to_the_role_even_when_duplicated_again() {
    let catalog = Catalog::default();
    assert_eq!(catalog.profiles.len(), 12);
    let developer = catalog.builtin(Role::Developer).clone();
    assert_eq!(
        catalog.clone().changed(Change::Reset(developer.id)),
        Err(Error::Builtin)
    );
    let mut definition = developer.definition.clone();
    definition.name = "Web".into();
    definition.skills.push("frontend".into());
    definition.mcp.push("issue-reader".into());
    definition.preferred = Some(Model::TerraHigh);
    definition.fallback = Some(Model::SolMedium);
    definition.timeout_secs = 3;
    definition.files.push("src/web".into());
    definition.tools.remove(&Tool::Network);
    assert_eq!(
        catalog
            .clone()
            .changed(Change::Save(developer.id, definition.clone())),
        Err(Error::Builtin)
    );
    let catalog = catalog.changed(Change::Duplicate(developer.id)).unwrap();
    let id = catalog.profiles.last().unwrap().id;
    let catalog = catalog
        .changed(Change::Save(id, definition.clone()))
        .unwrap()
        .changed(Change::Select(Slot::Worker, id))
        .unwrap();
    let pinned = catalog.pins();
    assert_eq!(pinned.agents[&Slot::Worker].profile.revision, 2);
    assert_eq!(pinned.agents[&Slot::Worker].profile.definition, definition);
    let catalog = catalog.changed(Change::Duplicate(id)).unwrap();
    let copy = catalog.profiles.last().unwrap();
    assert_eq!(copy.definition, definition);
    let second = copy.id;
    let reset = catalog.changed(Change::Reset(second)).unwrap();
    assert_eq!(reset.builtin(Role::Developer), &developer);
    assert_eq!(
        reset.profiles.last().unwrap().definition,
        developer.definition
    );
    assert_eq!(reset.selected(Slot::Worker).definition, definition);
    assert_ne!(id, second);
}

#[test]
fn validate_bindings_limits_and_refuse_unenforceable_permissions() {
    let base = Role::Developer.definition();
    for invalid in ["", "/tmp", "src/../doc", ".git", "a\\b", "src/**"] {
        let mut d = base.clone();
        d.files = vec![invalid.into()];
        assert_eq!(d.validate(), Err(Error::Invalid));
    }
    for invalid in ["", ".", "..", "mcp token", "a/b", "--cmd=other"] {
        let mut d = base.clone();
        d.mcp = vec![invalid.into()];
        assert_eq!(d.validate(), Err(Error::Invalid));
    }
    for invalid in [0, 31, u32::MAX] {
        let mut d = base.clone();
        d.timeout_secs = invalid;
        assert_eq!(d.validate(), Err(Error::Invalid));
    }
    let mut d = base.clone();
    d.skills = vec!["a".into(), "a".into()];
    assert_eq!(d.validate(), Err(Error::Invalid));
    let edits: [fn(&mut axiom_engine::profiles::Definition); 7] = [
        |d: &mut axiom_engine::profiles::Definition| d.target = Target::Linked,
        |d| d.billing = Billing::Paid,
        |d| d.tools.clear(),
        |d| d.skills.push("review".into()),
        |d| d.mcp.push("tickets".into()),
        |d| d.files.push("src".into()),
        |d| d.budget = 0,
    ];
    for edit in edits {
        let mut d = base.clone();
        edit(&mut d);
        assert!(d.validate().is_ok());
        for slot in Slot::ALL {
            assert!(!d.supported(slot));
        }
    }
}

#[test]
fn nested_delegation_intersects_every_ancestor_and_debits_siblings() {
    let mut project = Role::Developer.definition();
    project.files = vec!["src".into()];
    project.tools.remove(&Tool::Network);
    project.skills = vec!["web".into()];
    project.mcp = vec!["issues".into()];
    project.budget = 4;
    project.depth = 2;
    project.timeout_secs = 7;

    let mut parent = Catalog::default().pins().agents[&Slot::Worker].clone();
    parent.profile.definition.files = vec!["src/web".into(), "other".into()];
    parent.profile.definition.tools.remove(&Tool::Shell);
    parent.profile.definition.skills = vec!["web".into(), "db".into()];
    parent.profile.definition.mcp = vec!["issues".into(), "build".into()];
    let mut root = Grant::root(&project, &parent).unwrap();
    assert_eq!(root.remaining(), 3);
    let mut child = parent.clone();
    child.profile.definition.tools = Tool::ALL.into();
    child.profile.definition.files = vec!["src/web/forms".into()];
    child.profile.definition.timeout_secs = 3;
    child.profile.definition.mcp.clear();
    let mut grant = root.delegate(&child, 2).unwrap();
    assert_eq!(grant.depth(), 1);
    assert_eq!(grant.remaining(), 1);
    assert_eq!(root.remaining(), 1);
    assert_eq!(root.delegate(&child, 2).unwrap_err(), Error::Budget);
    child.profile.definition.files.clear();
    child.profile.definition.mcp.push("issues".into());
    child.profile.definition.timeout_secs = 30;
    let mut next = grant.delegate(&child, 1).unwrap();
    assert_eq!(next.depth(), 0);
    assert_eq!(next.timeout_secs(), 3);
    assert_eq!(next.tools(), &[Tool::Read, Tool::Write].into());
    assert_eq!(next.files(), &["src/web/forms".into()].into());
    assert_eq!(next.skills(), &["web".into()].into());
    assert!(next.mcp().is_empty());
    assert_eq!(next.delegate(&child, 1).unwrap_err(), Error::Depth);
    assert_eq!(grant.delegate(&child, 1).unwrap_err(), Error::Budget);
    child.profile.definition.billing = Billing::Paid;
    assert_eq!(root.delegate(&child, 1).unwrap_err(), Error::Unsupported);
    child.profile.definition.billing = Billing::Subscription;
    child.profile.definition.target = Target::Linked;
    assert_eq!(root.delegate(&child, 1).unwrap_err(), Error::Unsupported);
    child.profile.definition.target = Target::Local;
    child.profile.definition.files = vec!["src/website".into()];
    let sibling = root.delegate(&child, 1).unwrap();
    assert!(sibling.files().is_empty());
    assert_eq!(root.remaining(), 0);
}

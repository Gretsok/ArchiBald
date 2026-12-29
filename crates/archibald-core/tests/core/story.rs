//! Le récit d'une différence : ordre, regroupement, et rien qui vise le vide en chemin.

use crate::generator::{Ids, resolve, step};
use archibald_core::*;
use proptest::prelude::*;

fn system(parent: SystemId, name: &str, x: f32, y: f32) -> System {
    System::new(Some(parent), name, Position { x, y })
}

fn link(from: SystemId, to: SystemId) -> Dependency {
    Dependency {
        id: DependencyId::new(),
        from,
        to,
        description: String::new(),
        linked: Vec::new(),
    }
}

fn after(before: &Project, commands: Vec<Command>) -> Project {
    let mut workspace = Workspace::new(before.clone());
    workspace.execute(Command::Batch(commands)).unwrap();
    workspace.project().clone()
}

fn outline(steps: &[StoryStep]) -> Vec<(StoryStepKind, EntityId)> {
    steps.iter().map(|s| (s.kind, s.subject)).collect()
}

/// Joue le récit ; à chaque étape, le projet reste sans danger.
fn play(before: &Project, steps: &[StoryStep]) -> Project {
    let mut project = before.clone();
    for step in steps {
        assert!(!step.changes.is_empty());
        for change in &step.changes.0 {
            let id = change.entity_id().unwrap();
            assert_eq!(project.entity(id), change.before, "{id:?} deux fois ?");
            project.apply(&ChangeSet(vec![change.clone()]));
        }
        let entities = project.entities();
        let reached = entities.iter().filter(|e| matches!(e, Entity::System(_)));
        assert_eq!(reached.count(), project.systems().count(), "boucle");
        for entity in &entities {
            assert_present(&project, entity);
        }
    }
    project
}

fn assert_present(project: &Project, entity: &Entity) {
    let classes = match entity {
        Entity::Class(class) => class.implements.iter().flat_map(TypeRef::classes).collect(),
        _ => (entity.type_spec().map(TypeSpec::classes)).unwrap_or_default(),
    };
    let mut needs: Vec<EntityId> = classes.into_iter().map(EntityId::Class).collect();
    match entity {
        Entity::System(e) => {
            needs.extend(e.parent.into_iter().chain(e.target).map(EntityId::System));
        }
        Entity::MetadataField(e) => needs.push(EntityId::System(e.owner)),
        Entity::MetadataValue(e) => {
            needs.extend([EntityId::System(e.system), EntityId::MetadataField(e.field)]);
        }
        Entity::Dependency(e) => needs.extend([e.from, e.to].map(EntityId::System)),
        Entity::Class(e) => needs.push(EntityId::System(e.system)),
        Entity::Attribute(e) => needs.push(EntityId::Class(e.class)),
        Entity::Method(e) => needs.push(EntityId::Class(e.class)),
        Entity::Parameter(e) => needs.push(EntityId::Method(e.method)),
        Entity::ReturnValue(e) => needs.push(EntityId::Method(e.method)),
        Entity::IoValue(e) => needs.push(EntityId::System(e.owner)),
    }
    for id in needs {
        assert!(
            project.entity(id).is_some(),
            "{entity:?} vise {id:?}, absent"
        );
    }
}

#[test]
fn nothing_to_tell() {
    let project = Project::new("P");
    assert!(steps_between(&project, &project).is_empty());
    assert!(steps_between(&project, &Project::new("Un autre")).is_empty());
}

#[test]
fn nodes_come_in_reading_order_and_links_as_soon_as_possible() {
    let before = Project::new("P");
    let root = before.root();
    let low = system(root, "En bas", 0.0, 400.0);
    let right = system(root, "À droite", 300.0, 10.0);
    let left = system(root, "À gauche", 0.0, 20.0);
    let inner = system(left.id, "Dedans", 0.0, 0.0);
    let link = link(left.id, right.id);
    let entities: Vec<Entity> = vec![
        low.clone().into(),
        right.clone().into(),
        left.clone().into(),
        inner.clone().into(),
        link.clone().into(),
    ];
    let new = after(&before, entities.into_iter().map(Command::Create).collect());
    let steps = steps_between(&before, &new);
    let added = |id| (StoryStepKind::Added, id);
    assert_eq!(
        outline(&steps),
        [
            added(EntityId::System(left.id)),
            added(EntityId::System(right.id)),
            added(EntityId::Dependency(link.id)),
            added(EntityId::System(low.id)),
            added(EntityId::System(inner.id)),
        ]
    );
    assert!(steps[..4].iter().all(|s| s.graph == root));
    assert_eq!(steps[4].graph, left.id);
    assert_eq!(play(&before, &steps), new);
}

#[test]
fn a_node_arrives_with_its_content_and_a_type_waits_for_its_class() {
    let before = Project::new("P");
    let root = before.root();
    let shop = system(root, "Boutique", 0.0, 0.0);
    let order = Class::new(shop.id, "Commande", Position { x: 0.0, y: 0.0 });
    let price = Class::new(shop.id, "Prix", Position { x: 300.0, y: 0.0 });
    let attribute = |class, ty| Attribute {
        id: AttributeId::new(),
        class,
        name: "a".into(),
        description: String::new(),
        comment: String::new(),
        spec: TypeSpec {
            ty,
            ..TypeSpec::default()
        },
        order: 0,
    };
    let known = attribute(order.id, TypeRef::External("String".into()));
    let early = attribute(order.id, TypeRef::Class(price.id));
    let entities: Vec<Entity> = vec![
        shop.clone().into(),
        order.clone().into(),
        price.clone().into(),
        known.into(),
        early.clone().into(),
    ];
    let new = after(&before, entities.into_iter().map(Command::Create).collect());
    let steps = steps_between(&before, &new);
    assert_eq!(
        outline(&steps),
        [
            (StoryStepKind::Added, EntityId::System(shop.id)),
            (StoryStepKind::Added, EntityId::Class(order.id)),
            (StoryStepKind::Added, EntityId::Class(price.id)),
        ]
    );
    assert_eq!(
        steps[1].changes.0.len(),
        2,
        "la classe et son attribut simple"
    );
    let mut last = steps[2].changes.0.iter().filter_map(Change::entity_id);
    assert!(last.next_back() == Some(EntityId::Attribute(early.id)));
    assert_eq!(play(&before, &steps), new);
}

#[test]
fn tidying_is_one_step_and_removals_come_last() {
    let empty = Project::new("P");
    let root = empty.root();
    let nodes: Vec<System> = (0..4)
        .map(|i| system(root, &format!("S{i}"), i as f32 * 300.0, 0.0))
        .collect();
    let tie = link(nodes[2].id, nodes[3].id);
    let mut create: Vec<Command> = (nodes.iter().cloned().map(Entity::from))
        .map(Command::Create)
        .collect();
    create.push(Command::Create(tie.clone().into()));
    let before = after(&empty, create);
    let mut commands: Vec<Command> = (nodes[..2].iter().cloned())
        .map(|mut s| {
            s.position.y = 500.0;
            Command::Update(s.into())
        })
        .collect();
    commands.push(Command::Delete(vec![EntityId::System(nodes[3].id)]));
    let fresh = system(root, "Neuf", 0.0, 0.0);
    commands.push(Command::Create(fresh.clone().into()));
    let new = after(&before, commands);
    let steps = steps_between(&before, &new);
    assert_eq!(
        outline(&steps),
        [
            (StoryStepKind::Removed, EntityId::Dependency(tie.id)),
            (StoryStepKind::Moved, EntityId::System(nodes[0].id)),
            (StoryStepKind::Added, EntityId::System(fresh.id)),
            (StoryStepKind::Removed, EntityId::System(nodes[3].id)),
        ]
    );
    assert_eq!(steps[1].changes.0.len(), 2);
    assert_eq!(play(&before, &steps), new);
}

#[test]
fn a_large_project_is_told_quickly() {
    let before = Project::new("P");
    let root = before.root();
    let mut new = before.clone();
    let systems: Vec<System> = (0..20_000)
        .map(|i| {
            system(
                root,
                "S",
                (i % 100) as f32 * 300.0,
                (i / 100) as f32 * 200.0,
            )
        })
        .collect();
    let mut changes: Vec<Change> = systems.iter().cloned().map(Change::created).collect();
    changes.extend((systems.windows(2)).map(|w| Change::created(link(w[0].id, w[1].id))));
    new.apply(&ChangeSet(changes));
    let start = std::time::Instant::now();
    let steps = steps_between(&before, &new);
    assert_eq!(steps.len(), 39_999);
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, failure_persistence: None, ..Default::default() })]

    #[test]
    fn every_story_is_safe_and_ends_well(
        common in prop::collection::vec(step(), 0..50),
        later in prop::collection::vec(step(), 1..60),
    ) {
        let mut ids = Ids(100);
        let mut workspace = Workspace::new(Project::new("Projet"));
        let mut run = |workspace: &mut Workspace, steps: &[_]| {
            for step in steps {
                if let Some(command) = resolve(step, workspace.project(), &mut ids) {
                    let _ = workspace.execute(command);
                }
            }
        };
        run(&mut workspace, &common);
        let before = workspace.project().clone();
        run(&mut workspace, &later);
        let new = workspace.project().clone();
        prop_assert_eq!(&play(&before, &steps_between(&before, &new)), &new);
        prop_assert_eq!(&play(&new, &steps_between(&new, &before)), &before);
    }
}

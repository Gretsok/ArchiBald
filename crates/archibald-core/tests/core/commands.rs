use crate::fixture::*;
use archibald_core::*;

// --- Création ---

#[test]
fn create_requires_existing_owner() {
    let mut f = Fixture::new();
    let (system, class, method) = (SystemId::new(), ClassId::new(), MethodId::new());
    let root = f.root;

    let orphan = System::new(Some(system), "S", Position::default());
    f.fails(
        Command::Create(orphan.into()),
        CommandError::NotFound(EntityId::System(system)),
    );
    let orphan = Class::new(system, "C", Position::default());
    f.fails(
        Command::Create(orphan.into()),
        CommandError::NotFound(EntityId::System(system)),
    );
    f.fails(
        Command::Create(attribute(class, "a", TypeRef::Unspecified).into()),
        CommandError::NotFound(EntityId::Class(class)),
    );
    let orphan = ReturnValue {
        method,
        description: String::new(),
        comment: String::new(),
        spec: TypeSpec::default(),
    };
    f.fails(
        Command::Create(orphan.into()),
        CommandError::NotFound(EntityId::Method(method)),
    );
    f.fails(
        Command::Create(dependency(root, system).into()),
        CommandError::NotFound(EntityId::System(system)),
    );
}

#[test]
fn create_rejects_used_id() {
    let mut f = Fixture::new();
    let id = f.system(f.root, "A");
    let same = f.project().system(id).expect("système").clone();
    f.fails(
        Command::Create(same.into()),
        CommandError::AlreadyExists(EntityId::System(id)),
    );
}

#[test]
fn type_must_target_existing_class() {
    let mut f = Fixture::new();
    let class = f.class(f.root, "C");
    let ghost = ClassId::new();
    let expected = CommandError::NotFound(EntityId::Class(ghost));
    let mut a = attribute(class, "a", TypeRef::Class(ghost));
    f.fails(Command::Create(a.clone().into()), expected.clone());

    a.spec.ty = TypeRef::Unspecified;
    f.create(a.clone());
    a.spec.ty = TypeRef::Class(ghost);
    f.fails(Command::Update(a.into()), expected);
}

// --- Modification ---

#[test]
fn update_requires_existing_entity() {
    let mut f = Fixture::new();
    let ghost = Class::new(f.root, "C", Position::default());
    let id = ghost.id;
    f.fails(
        Command::Update(ghost.into()),
        CommandError::NotFound(EntityId::Class(id)),
    );
}

#[test]
fn identical_update_is_not_a_step() {
    let mut f = Fixture::new();
    let root = f.project().system(f.root).expect("racine").clone();
    assert!(f.update(root.clone()).is_empty());
    assert!(!f.ws.can_undo());

    // Un aller-retour dans un lot ne change rien non plus.
    let mut renamed = root.clone();
    renamed.name = "Autre".into();
    let round_trip = Command::Batch(vec![
        Command::Update(renamed.into()),
        Command::Update(root.into()),
    ]);
    assert!(f.run(round_trip).is_empty());
    assert!(!f.ws.can_undo());
}

#[test]
fn update_cannot_change_fixed_owner() {
    let mut f = Fixture::new();
    let sys = f.system(f.root, "S");
    let (c1, c2) = (f.class(sys, "C1"), f.class(sys, "C2"));
    let (m1, m2) = (f.method(c1, "m1"), f.method(c1, "m2"));
    let a = f.attribute(c1, "a", TypeRef::Unspecified);
    let p = f.parameter(m1, "p", TypeRef::Unspecified);
    let field = f.field(f.root, MetadataKind::FreeText);

    let mut attribute = f.project().attribute(a).expect("attribut").clone();
    attribute.class = c2;
    let mut method = f.project().method(m1).expect("méthode").clone();
    method.class = c2;
    let mut parameter = f.project().parameter(p).expect("paramètre").clone();
    parameter.method = m2;
    let mut field = f.project().metadata_field(field).expect("champ").clone();
    field.owner = sys;
    let moved: [Entity; 4] = [
        attribute.into(),
        method.into(),
        parameter.into(),
        field.into(),
    ];
    for entity in moved {
        f.fails(Command::Update(entity), CommandError::OwnerIsFixed);
    }
}

#[test]
fn root_is_editable_but_fixed() {
    let mut f = Fixture::new();
    let child = f.system(f.root, "A");
    let mut root = f.project().system(f.root).expect("racine").clone();
    root.name = "Nouveau".into();
    f.update(root.clone());
    assert_eq!(f.project().name(), "Nouveau");

    root.parent = Some(child);
    let second = System::new(None, "Deuxième", Position::default());
    let mut promoted = f.project().system(child).expect("système").clone();
    promoted.parent = None;
    let id = f.root;
    for command in [
        Command::Update(root.into()),
        Command::Create(second.into()),
        Command::Update(promoted.into()),
        Command::Delete(vec![EntityId::System(child), EntityId::System(id)]),
        Command::MoveNodes(vec![(NodeId::System(id), Position::new(1.0, 1.0))]),
    ] {
        f.fails(command, CommandError::RootIsFixed);
    }
}

#[test]
fn system_cannot_move_into_itself() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let b = f.system(a, "B");
    for parent in [a, b] {
        let mut moved = f.project().system(a).expect("système").clone();
        moved.parent = Some(parent);
        f.fails(Command::Update(moved.into()), CommandError::CyclicHierarchy);
    }
}

// --- Dépendances ---

#[test]
fn dependency_rules() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let b = f.system(f.root, "B");
    let inner = f.system(a, "A1");
    let leaf = f.system(inner, "A2");
    let ab = f.dependency(a, b);
    f.dependency(b, a); // le sens compte
    let ib = f.dependency(inner, b);

    let cases = [
        (a, a, CommandError::SelfDependency),
        (a, leaf, CommandError::DependencyAcrossHierarchy),
        (leaf, a, CommandError::DependencyAcrossHierarchy),
        (a, b, CommandError::DuplicateDependency),
    ];
    for (from, to, error) in cases {
        f.fails(Command::Create(dependency(from, to).into()), error.clone());
        // Mêmes règles en modifiant une dépendance existante.
        let mut moved = f.project().dependency(ib).expect("dépendance").clone();
        (moved.from, moved.to) = (from, to);
        f.fails(Command::Update(moved.into()), error);
    }

    // Elle n'est pas son propre doublon, et peut changer d'extrémités.
    let mut d = f.project().dependency(ab).expect("dépendance").clone();
    d.description = "Autre raison".into();
    f.update(d.clone());
    d.from = leaf;
    f.update(d);
    assert!(f.links().contains(&(leaf, b)));
    assert!(!f.links().contains(&(a, b)));
}

#[test]
fn foreign_type_creates_missing_dependency_in_same_step() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let b = f.system(f.root, "B");
    let (ca, cb) = (f.class(a, "CA"), f.class(b, "CB"));

    let changes = f.create(attribute(ca, "x", TypeRef::Class(cb)));
    assert_eq!(changes.0.len(), 2);
    assert_eq!(f.links(), [(a, b)]);
    let created = f.project().dependencies().next().expect("dépendance");
    assert_eq!(created.description, "");

    // Déjà satisfaite : rien de plus.
    assert_eq!(f.create(attribute(ca, "y", TypeRef::Class(cb))).0.len(), 1);
    f.ws.undo();
    f.ws.undo();
    assert!(f.links().is_empty());

    // Paramètres et retours aussi.
    let m = f.method(ca, "m");
    f.parameter(m, "p", TypeRef::Class(cb));
    assert_eq!(f.links(), [(a, b)]);
    f.ws.undo();
    f.returns(m, TypeRef::Class(cb));
    assert_eq!(f.links(), [(a, b)]);
}

#[test]
fn dependency_between_ancestors_or_containment_is_enough() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let a1 = f.system(a, "A1");
    let b = f.system(f.root, "B");
    let b1 = f.system(b, "B1");
    let (ca, ca1, cb1) = (f.class(a, "CA"), f.class(a1, "CA1"), f.class(b1, "CB1"));
    f.attribute(ca, "x", TypeRef::Class(ca1));
    f.attribute(ca1, "x", TypeRef::Class(ca));
    assert!(f.links().is_empty());
    f.dependency(a, b);
    f.attribute(ca1, "y", TypeRef::Class(cb1));
    assert_eq!(f.links(), [(a, b)]);
}

#[test]
fn deleted_dependency_comes_back_only_when_type_changes() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let b = f.system(f.root, "B");
    let (ca, cb) = (f.class(a, "CA"), f.class(b, "CB"));
    let id = f.attribute(ca, "x", TypeRef::Class(cb));
    let dep = f.project().dependencies().next().expect("dépendance").id;
    f.delete(EntityId::Dependency(dep));
    assert!(f.links().is_empty());

    let mut x = f.project().attribute(id).expect("attribut").clone();
    x.name = "renommé".into();
    f.update(x.clone());
    assert!(f.links().is_empty());

    x.spec.ty = TypeRef::Unspecified;
    f.update(x.clone());
    x.spec.ty = TypeRef::Class(cb);
    f.update(x);
    assert_eq!(f.links(), [(a, b)]);
}

// --- Déplacements ---

#[test]
fn moving_class_creates_only_its_own_missing_dependencies() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let b = f.system(f.root, "B");
    let c = f.system(f.root, "C");
    let (user, used) = (f.class(a, "User"), f.class(a, "Used"));
    f.attribute(user, "x", TypeRef::Class(used));
    // Référence voisine dont l'utilisateur a retiré la dépendance.
    let (n1, n2) = (f.class(a, "N1"), f.class(c, "N2"));
    f.attribute(n1, "x", TypeRef::Class(n2));
    let dep = f.project().dependencies().next().expect("dépendance").id;
    f.delete(EntityId::Dependency(dep));

    f.move_class(used, b); // la référence entrante
    assert_eq!(f.links(), [(a, b)]);
    f.ws.undo();
    assert!(f.links().is_empty());
    f.move_class(user, b); // la référence sortante
    assert_eq!(f.links(), [(b, a)]);
}

#[test]
fn moving_system_cleans_and_completes() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let b = f.system(f.root, "B");
    let s = f.system(a, "S");
    let s1 = f.system(s, "S1");
    let (ca, cs1) = (f.class(a, "CA"), f.class(s1, "CS1"));
    f.attribute(cs1, "x", TypeRef::Class(ca)); // couvert par la hiérarchie
    f.dependency(s1, b); // deviendra descendant → ancêtre
    f.dependency(b, s1); // et l'inverse
    let (f_root, f_a, f_s) = (
        f.field(f.root, MetadataKind::FreeText),
        f.field(a, MetadataKind::FreeText),
        f.field(s, MetadataKind::FreeText),
    );
    for field in [f_root, f_a, f_s] {
        f.set(s1, field, "valeur");
    }
    let before = f.project().clone();

    f.move_system(s, b);
    assert_eq!(f.links(), [(s1, a)]);
    assert!(f.project().metadata_value(s1, f_root).is_some());
    assert!(f.project().metadata_value(s1, f_a).is_none());
    assert!(f.project().metadata_value(s1, f_s).is_some());

    f.ws.undo();
    assert_eq!(f.project(), &before);
}

// --- Métadonnées ---

#[test]
fn metadata_applies_to_descendants_only() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let a1 = f.system(a, "A1");
    let b = f.system(f.root, "B");
    let field = f.field(a, MetadataKind::FreeText);
    for system in [a, b, f.root] {
        f.fails(
            set_text(system, field, "x"),
            CommandError::MetadataNotApplicable,
        );
        let value = MetadataValue {
            system,
            field,
            content: MetadataContent::Text("x".into()),
        };
        f.fails(
            Command::Create(value.into()),
            CommandError::MetadataNotApplicable,
        );
    }
    f.set(a1, field, "x");
    let ghost = MetadataFieldId::new();
    f.fails(
        set_text(a1, ghost, "x"),
        CommandError::NotFound(EntityId::MetadataField(ghost)),
    );
}

#[test]
fn metadata_must_match_field_kind() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let (yes, other) = (option("Oui"), option("Non"));
    let text = f.field(f.root, MetadataKind::FreeText);
    let choice = f.field(f.root, MetadataKind::Enumeration(vec![yes.clone()]));
    let set = |field, id| Command::SetMetadata {
        system: a,
        field,
        content: Some(MetadataContent::Option(id)),
    };
    f.run(set(choice, yes.id));
    let mut wrong = f.project().metadata_value(a, choice).expect("v").clone();
    wrong.content = MetadataContent::Text("Oui".into());
    for command in [
        set(choice, other.id),
        set(text, yes.id),
        set_text(a, choice, "Oui"),
        Command::Update(wrong.into()),
    ] {
        f.fails(command, CommandError::MetadataTypeMismatch);
    }
}

#[test]
fn set_metadata_creates_replaces_and_erases() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let field = f.field(f.root, MetadataKind::FreeText);
    assert!(f.set(a, field, " \n").is_empty());
    f.set(a, field, "un");
    f.set(a, field, "deux");
    assert!(f.set(a, field, "deux").is_empty());
    let value = f.project().metadata_value(a, field).expect("valeur");
    assert_eq!(value.content, MetadataContent::Text("deux".into()));
    f.set(a, field, "  ");
    assert!(f.project().metadata_value(a, field).is_none());
    f.ws.undo();
    let erase = Command::SetMetadata {
        system: a,
        field,
        content: None,
    };
    f.run(erase.clone());
    assert!(f.project().metadata_value(a, field).is_none());
    assert!(f.run(erase).is_empty());
}

#[test]
fn field_update_drops_incompatible_values_only() {
    let mut f = Fixture::new();
    let (a, b) = (f.system(f.root, "A"), f.system(f.root, "B"));
    let (x, y) = (option("X"), option("Y"));
    let kind = MetadataKind::Enumeration(vec![x.clone(), y.clone()]);
    let id = f.field(f.root, kind);
    for (system, choice) in [(a, &x), (b, &y)] {
        f.run(Command::SetMetadata {
            system,
            field: id,
            content: Some(MetadataContent::Option(choice.id)),
        });
    }
    let mut field = f.project().metadata_field(id).expect("champ").clone();
    field.kind = MetadataKind::Enumeration(vec![y]);
    let changes = f.update(field.clone());
    assert!(f.project().metadata_value(a, id).is_none());
    assert!(f.project().metadata_value(b, id).is_some());
    // La valeur part avant l'option qu'elle désigne.
    let first = changes.0[0].entity_id();
    assert_eq!(first, Some(EntityId::MetadataValue(a, id)));

    field.kind = MetadataKind::FreeText;
    f.update(field);
    assert_eq!(f.project().metadata_values().count(), 0);
}

#[test]
fn own_metadata_applies_to_its_system_only() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let a1 = f.system(a, "A1");
    let b = f.system(f.root, "B");
    let own = f.own_field(a, MetadataKind::FreeText);
    for system in [a1, b, f.root] {
        f.fails(
            set_text(system, own, "x"),
            CommandError::MetadataNotApplicable,
        );
    }
    f.set(a, own, "x");
    assert!(f.project().metadata_value(a, own).is_some());

    // La racine aussi peut avoir les siennes.
    let on_root = f.own_field(f.root, MetadataKind::FreeText);
    f.set(f.root, on_root, "projet");
    assert!(f.project().is_valid());
}

#[test]
fn own_and_inherited_fields_are_listed_apart() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let a1 = f.system(a, "A1");
    let passed = f.field(a, MetadataKind::FreeText);
    let own = f.own_field(a, MetadataKind::FreeText);
    let ids = |v: Vec<&MetadataField>| v.into_iter().map(|f| f.id).collect::<Vec<_>>();
    let p = f.project();
    assert_eq!(ids(p.fields_transmitted_by(a)), [passed]);
    assert_eq!(ids(p.own_fields(a)), [own]);
    assert_eq!(ids(p.fields_inherited_by(a1)), [passed]);
    assert_eq!(ids(p.fields_applicable_to(a)), [own]);
    assert_eq!(ids(p.fields_applicable_to(a1)), [passed]);
}

#[test]
fn changing_scope_drops_values_that_no_longer_apply() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let a1 = f.system(a, "A1");
    let id = f.field(a, MetadataKind::FreeText);
    f.set(a1, id, "enfant");
    let before = f.project().clone();

    let mut field = f.project().metadata_field(id).expect("champ").clone();
    field.scope = MetadataScope::Own;
    f.update(field.clone());
    assert!(f.project().metadata_value(a1, id).is_none());
    f.set(a, id, "lui");

    field.scope = MetadataScope::Descendants;
    f.update(field);
    assert!(f.project().metadata_value(a, id).is_none());
    assert!(f.project().is_valid());

    f.ws.undo();
    f.ws.undo();
    f.ws.undo();
    assert_eq!(f.project(), &before);
}

#[test]
fn moving_keeps_own_metadata() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let b = f.system(f.root, "B");
    let own = f.own_field(a, MetadataKind::FreeText);
    f.set(a, own, "x");
    f.move_system(a, b);
    assert!(f.project().metadata_value(a, own).is_some());
}

// --- Suppression ---

#[test]
fn delete_cascades_and_frees_surviving_types() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let a1 = f.system(a, "A1");
    let b = f.system(f.root, "B");
    let (gone, kept) = (f.class(a1, "Gone"), f.class(b, "Kept"));
    let m = f.method(gone, "m");
    f.parameter(m, "p", TypeRef::Class(kept));
    f.returns(m, TypeRef::Class(gone));
    let x = f.attribute(kept, "x", TypeRef::Class(gone));
    let on_root = f.field(f.root, MetadataKind::FreeText);
    let on_a = f.field(a, MetadataKind::FreeText);
    f.set(a1, on_root, "v");
    f.set(a1, on_a, "v");
    f.set(b, on_root, "v");
    assert_eq!(f.links().len(), 2);
    let before = f.project().clone();

    // Ids redondants : enfant, parent, doublon, contenu.
    f.run(Command::Delete(vec![
        EntityId::Class(gone),
        EntityId::System(a1),
        EntityId::System(a),
        EntityId::System(a),
        EntityId::Method(m),
    ]));
    let ids: Vec<_> = f.project().entities().iter().map(Entity::id).collect();
    assert_eq!(
        ids,
        [
            EntityId::System(f.root),
            EntityId::System(b),
            EntityId::MetadataField(on_root),
            EntityId::MetadataValue(b, on_root),
            EntityId::Class(kept),
            EntityId::Attribute(x),
        ]
    );
    let survivor = f.project().attribute(x).expect("attribut");
    assert_eq!(survivor.spec.ty, TypeRef::External("Gone".into()));

    f.ws.undo();
    assert_eq!(f.project(), &before);
}

#[test]
fn delete_field_and_method_take_their_content() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let field = f.field(f.root, MetadataKind::FreeText);
    f.set(a, field, "v");
    f.delete(EntityId::MetadataField(field));
    assert_eq!(f.project().metadata_values().count(), 0);

    let c = f.class(a, "C");
    let m = f.method(c, "m");
    let p = f.parameter(m, "p", TypeRef::Unspecified);
    f.returns(m, TypeRef::Unspecified);
    f.delete(EntityId::Method(m));
    assert!(f.project().parameter(p).is_none());
    assert!(f.project().return_value(m).is_none());
    f.fails(
        Command::Delete(vec![EntityId::Class(c), EntityId::Method(m)]),
        CommandError::NotFound(EntityId::Method(m)),
    );
}

// --- Nœuds, lots, historique ---

#[test]
fn move_nodes_is_one_step() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let c = f.class(f.root, "C");
    let to = Position::new(3.0, 4.0);
    let nodes = vec![(NodeId::System(a), to), (NodeId::Class(c), to)];
    assert_eq!(f.run(Command::MoveNodes(nodes.clone())).0.len(), 2);
    assert!(f.run(Command::MoveNodes(nodes)).is_empty());
    assert_eq!(f.project().class(c).expect("classe").position, to);
    f.ws.undo();
    let (a, c) = (f.project().system(a), f.project().class(c));
    assert_eq!(a.expect("système").position, Position::default());
    assert_eq!(c.expect("classe").position, Position::default());

    let ghost = NodeId::Class(ClassId::new());
    f.fails(
        Command::MoveNodes(vec![(ghost, to)]),
        CommandError::NotFound(ghost.into()),
    );
}

#[test]
fn batch_is_atomic_and_sees_previous_commands() {
    let mut f = Fixture::new();
    let system = System::new(Some(f.root), "A", Position::default());
    let class = Class::new(system.id, "C", Position::default());
    let create = vec![
        Command::Create(system.into()),
        Command::Create(class.clone().into()),
    ];
    let mut failing = create.clone();
    failing.push(Command::Create(class.clone().into()));
    f.fails(
        Command::Batch(failing),
        CommandError::AlreadyExists(EntityId::Class(class.id)),
    );
    f.run(Command::Batch(create));
    f.ws.undo();
    assert_eq!(f.project().entities().len(), 1);
    assert!(!f.ws.can_undo());
}

#[test]
fn a_command_without_effect_keeps_redo() {
    let mut ws = Workspace::new(Project::new("P"));
    let system = System::new(Some(ws.project().root()), "A", Position::default());
    ws.execute(Command::Create(system.into())).unwrap();
    ws.undo();
    let root = ws.project().system(ws.project().root()).unwrap().clone();
    assert!(ws.execute(Command::Update(root.into())).unwrap().is_empty());
    assert!(ws.can_redo());
}

#[test]
fn execute_clears_redo_but_failure_keeps_it() {
    let mut f = Fixture::new();
    f.system(f.root, "A");
    f.ws.undo();
    let root = f.root;
    f.fails(
        Command::Delete(vec![EntityId::System(root)]),
        CommandError::RootIsFixed,
    );
    assert!(f.ws.can_redo());
    f.system(root, "B");
    assert!(!f.ws.can_redo());
}

#[test]
fn history_is_bounded() {
    let mut f = Fixture::new();
    for _ in 0..510 {
        f.system(f.root, "A");
    }
    let steps = std::iter::from_fn(|| f.ws.undo()).count();
    assert_eq!(steps, 500);
    assert_eq!(f.project().entities().len(), 11);
}

/// La base n'a qu'une ligne par option : partagée, elle quitterait le premier champ en silence.
#[test]
fn an_option_belongs_to_one_field() {
    let mut f = Fixture::new();
    let shared = option("a");
    let first = f.field(
        f.root,
        MetadataKind::Enumeration(vec![shared.clone(), option("b")]),
    );
    let mut copy = f.project().metadata_field(first).expect("champ").clone();
    copy.id = MetadataFieldId::new();
    f.fails(
        Command::Create(copy.clone().into()),
        CommandError::AlreadyExists(EntityId::MetadataField(first)),
    );
    copy.kind = MetadataKind::Enumeration(vec![option("c")]);
    f.create(copy.clone());
    copy.kind = MetadataKind::Enumeration(vec![shared.clone()]);
    f.fails(
        Command::Update(copy.clone().into()),
        CommandError::AlreadyExists(EntityId::MetadataField(first)),
    );
    let twice = option("d");
    copy.kind = MetadataKind::Enumeration(vec![twice.clone(), twice]);
    let id = EntityId::MetadataField(copy.id);
    f.fails(
        Command::Update(copy.into()),
        CommandError::AlreadyExists(id),
    );
}

/// JSON ne sait pas écrire l'infini : l'historique deviendrait illisible pour toujours.
#[test]
fn positions_are_always_finite() {
    let mut f = Fixture::new();
    let mut system = System::new(Some(f.root), "S", Position::new(f32::NAN, 2.0));
    let id = system.id;
    f.create(system.clone());
    let position = |f: &Fixture| f.project().system(id).expect("système").position;
    assert_eq!(position(&f), Position::new(0.0, 2.0));
    let to = Position::new(5.0, f32::INFINITY);
    f.run(Command::MoveNodes(vec![(NodeId::System(id), to)]));
    assert_eq!(position(&f), Position::new(5.0, 0.0));
    system.position = Position::new(-3.0e30, 1.0e7);
    f.update(system);
    assert_eq!(position(&f), Position::new(-1.0e6, 1.0e6));
    for (json, expected) in [
        (r#"{"x":null,"y":1e300}"#, Position::new(0.0, 0.0)),
        (r#"{"x":1e30,"y":-2.5}"#, Position::new(1.0e6, -2.5)),
    ] {
        assert_eq!(serde_json::from_str::<Position>(json).unwrap(), expected);
    }
}

/// Chaîne de systèmes jusqu'au niveau `depth`, racine comprise.
fn chain(f: &mut Fixture, depth: usize) -> Vec<SystemId> {
    let mut ids = vec![f.root];
    while ids.len() < depth {
        ids.push(f.system(ids[ids.len() - 1], "S"));
    }
    ids
}

#[test]
fn hierarchy_depth_is_bounded() {
    let mut f = Fixture::new();
    let ids = chain(&mut f, MAX_DEPTH);
    let last = ids[MAX_DEPTH - 1];
    let one_more = System::new(Some(last), "Trop", Position::default());
    f.fails(Command::Create(one_more.into()), CommandError::TooDeep);
    // Deux niveaux ne tiennent que là où il en reste deux.
    let top = f.system(f.root, "A");
    f.system(top, "B");
    let mut moved = f.project().system(top).expect("système").clone();
    moved.parent = Some(ids[MAX_DEPTH - 2]);
    f.fails(Command::Update(moved.into()), CommandError::TooDeep);
    f.move_system(top, ids[MAX_DEPTH - 3]);
    assert!(f.project().is_valid());
}

#[test]
fn merge_bounds_the_depth() {
    let mut f = Fixture::new();
    let ids = chain(&mut f, MAX_DEPTH - 1);
    let (last, a) = (ids[MAX_DEPTH - 2], f.system(f.root, "A"));
    let mut target = Workspace::new(f.project().clone());
    let child = System::new(Some(a), "B", Position::default());
    target.execute(Command::Create(child.into())).unwrap();
    let changes = f.move_system(a, last);
    let conflicts = merge(target.project(), &changes, &Resolutions::new()).unwrap_err();
    let kinds: Vec<_> = conflicts.into_iter().map(|c| (c.entity, c.kind)).collect();
    let id = EntityId::System(a);
    let expected = ConflictKind::Invalid(CommandError::TooDeep);
    assert_eq!(kinds, [(id, expected)]);
    let keep = Resolutions::from([(id, Resolution::KeepTarget)]);
    assert!(merge(target.project(), &changes, &keep).unwrap().is_empty());
}

/// Un fichier piégé peut contenir n'importe quoi.
#[test]
fn unsound_entities_are_not_a_project() {
    let mut f = Fixture::new();
    let (a, b) = (f.system(f.root, "A"), f.system(f.root, "B"));
    let class = f.class(a, "C");
    let method = f.method(class, "m");
    let on_a = f.field(a, MetadataKind::FreeText);
    let choice = option("x");
    let on_root = f.field(f.root, MetadataKind::Enumeration(vec![choice.clone()]));
    let sound = f.project().entities();
    assert!(Project::from_entities(sound.clone()).is_some());

    let value = |system, field, content| MetadataValue {
        system,
        field,
        content,
    };
    let text = || MetadataContent::Text("t".into());
    let ghost = TypeRef::Class(ClassId::new());
    let mut twin = f.project().metadata_field(on_root).expect("champ").clone();
    twin.id = MetadataFieldId::new();
    let lost_parameter = Parameter {
        id: ParameterId::new(),
        method: MethodId::new(),
        name: String::new(),
        description: String::new(),
        comment: String::new(),
        spec: TypeSpec::default(),
        order: 0,
    };
    let traps: Vec<Entity> = vec![
        System::new(Some(SystemId::new()), "S", Position::default()).into(),
        System::new(None, "Deuxième racine", Position::default()).into(),
        Class::new(SystemId::new(), "S", Position::default()).into(),
        dependency(a, SystemId::new()).into(),
        attribute(ClassId::new(), "x", TypeRef::Unspecified).into(),
        attribute(class, "x", ghost.clone()).into(),
        lost_parameter.into(),
        ReturnValue {
            method,
            description: String::new(),
            comment: String::new(),
            spec: spec(ghost),
        }
        .into(),
        twin.into(),
        value(a, MetadataFieldId::new(), text()).into(),
        value(b, on_a, text()).into(),
        value(a, on_a, text()).into(),
        value(b, on_root, text()).into(),
        value(b, on_root, MetadataContent::Option(MetadataOptionId::new())).into(),
    ];
    for trap in traps {
        let mut entities = sound.clone();
        entities.push(trap.clone());
        assert_eq!(Project::from_entities(entities), None, "{trap:?}");
    }
    let deep = |levels: usize| {
        let mut entities = Project::new("P").entities();
        for _ in 1..levels {
            let Some(EntityId::System(parent)) = entities.last().map(Entity::id) else {
                unreachable!()
            };
            entities.push(System::new(Some(parent), "S", Position::default()).into());
        }
        Project::from_entities(entities)
    };
    assert!(deep(MAX_DEPTH).is_some());
    assert!(deep(MAX_DEPTH + 1).is_none());
    assert!(deep(100_000).is_none());
}

#[test]
fn a_hierarchy_loop_is_not_a_project() {
    let project = Project::new("P");
    let mut a = System::new(Some(project.root()), "A", Position::default());
    let b = System::new(Some(a.id), "B", Position::default());
    a.parent = Some(b.id);
    let mut entities = project.entities();
    entities.extend([a.into(), b.into()]);
    assert_eq!(Project::from_entities(entities), None);
}

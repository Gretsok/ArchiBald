//! Genres de nœuds (actions, points d'entrée, applications, systèmes externes, références),
//! valeurs d'entrée et de sortie, collections et liens de contexte.

use crate::fixture::*;
use SystemKind::*;
use archibald_core::*;

const ALL: [SystemKind; 11] = [
    Standard,
    Application,
    External,
    Action,
    Task,
    HttpEndpoint,
    HttpCall,
    File,
    Message,
    Notification,
    Reference,
];

fn list(ty: TypeRef) -> TypeRef {
    TypeRef::List(Box::new(ty))
}

fn map(key: TypeRef, value: TypeRef) -> TypeRef {
    TypeRef::Map(Box::new(key), Box::new(value))
}

fn with_kind(f: &Fixture, id: SystemId, kind: SystemKind) -> Command {
    let mut system = f.project().system(id).expect("système").clone();
    system.kind = kind;
    Command::Update(system.into())
}

fn moved(f: &Fixture, id: SystemId, parent: SystemId) -> Command {
    let mut system = f.project().system(id).expect("système").clone();
    system.parent = Some(parent);
    Command::Update(system.into())
}

fn new_system(parent: SystemId, kind: SystemKind) -> System {
    let mut system = System::new(Some(parent), "S", Position::default());
    system.kind = kind;
    system
}

// --- Le modèle ---

#[test]
fn kinds_say_what_they_may_hold() {
    for kind in [Standard, Application] {
        assert!(
            ALL.iter().all(|child| kind.accepts_child(*child)),
            "{kind:?}"
        );
        assert!(kind.accepts_classes());
    }
    assert!(External.accepts_child(Action));
    assert!(
        ALL.iter()
            .filter(|k| **k != Action)
            .all(|k| !External.accepts_child(*k))
    );
    assert!(!External.accepts_classes());
    for leaf in [
        Action,
        Task,
        HttpEndpoint,
        HttpCall,
        File,
        Message,
        Notification,
        Reference,
    ] {
        assert!(leaf.is_leaf());
        assert!(
            ALL.iter().all(|child| !leaf.accepts_child(*child)),
            "{leaf:?}"
        );
        assert!(!leaf.accepts_classes());
    }
    let with_io: Vec<_> = ALL.into_iter().filter(|k| k.has_io()).collect();
    let exits = [HttpCall, File, Message, Notification];
    assert_eq!(with_io[..3], [Action, Task, HttpEndpoint]);
    assert_eq!(with_io[3..], exits);
    let found: Vec<_> = ALL.into_iter().filter(|k| k.is_exit_point()).collect();
    assert_eq!(found, exits);
    // Seul un appel HTTP reçoit une réponse.
    for kind in ALL {
        assert_eq!(kind.accepts_io(IoDirection::Input), kind.has_io());
        let answers = kind.has_io() && ![File, Message, Notification].contains(&kind);
        assert_eq!(kind.accepts_io(IoDirection::Output), answers, "{kind:?}");
    }
    let entries: Vec<_> = ALL.into_iter().filter(|k| k.is_entry_point()).collect();
    assert_eq!(entries, [Task, HttpEndpoint]);
    assert!(
        ![Standard, Application, External]
            .iter()
            .any(|k| k.is_leaf())
    );
}

#[test]
fn a_new_system_is_a_plain_one() {
    let system = System::new(None, "P", Position::default());
    assert_eq!(system.kind, Standard);
    assert_eq!(system.target, None);
    assert!(system.comment.is_empty() && system.links.is_empty());
    assert!(system.input.is_empty() && system.output.is_empty());
    assert!(system.schedule.is_empty() && system.recurrence.is_empty());
    assert_eq!(system.http_method, HttpMethod::Unspecified);
    assert!(system.route.is_empty());
    let class = Class::new(system.id, "C", Position::default());
    assert_eq!(class.kind, ClassKind::Class);
    assert!(class.comment.is_empty() && class.links.is_empty());
}

#[test]
fn entities_written_before_these_fields_are_read_back() {
    let id = SystemId::new();
    let old = format!(
        r#"{{"System":{{"id":"{}","parent":null,"name":"P","description":"",
        "strict_dependencies":false,"position":{{"x":0,"y":0}}}}}}"#,
        id.0
    );
    let entity: Entity = serde_json::from_str(&old).expect("ancien système");
    assert_eq!(
        entity,
        System {
            id,
            ..System::new(None, "P", Position::default())
        }
        .into()
    );

    let class = ClassId::new();
    let old = format!(
        r#"{{"Attribute":{{"id":"{}","class":"{}","name":"a","description":"",
        "spec":{{"ty":"Unspecified","passing":"Copy"}},"order":2}}}}"#,
        AttributeId::new().0,
        class.0
    );
    let Entity::Attribute(attribute) = serde_json::from_str(&old).expect("ancien attribut") else {
        panic!("un attribut");
    };
    assert!(attribute.comment.is_empty());
}

#[test]
fn collection_types_name_every_class_they_hold() {
    let (a, b) = (ClassId::new(), ClassId::new());
    let ty = map(
        TypeRef::Class(a),
        list(map(TypeRef::Class(b), TypeRef::Class(a))),
    );
    let spec = TypeSpec {
        ty: ty.clone(),
        passing: Passing::Unspecified,
    };
    assert_eq!(spec.classes(), [a, b]);
    assert_eq!(ty.depth(), 4);
    assert_eq!(TypeRef::Unspecified.depth(), 1);
    assert!(TypeSpec::default().classes().is_empty());
    let freed = ty.with_class_as_external(a, "A");
    let external = || TypeRef::External("A".into());
    assert_eq!(
        freed,
        map(external(), list(map(TypeRef::Class(b), external())))
    );
}

// --- Ce que chaque genre peut contenir ---

#[test]
fn children_must_suit_their_parent() {
    let mut f = Fixture::new();
    let root = f.root;
    for kind in ALL.into_iter().filter(|k| *k != Reference) {
        f.kind(root, "R", kind);
    }
    let app = f.kind(root, "App", Application);
    f.kind(app, "Tâche", Task);
    f.class(app, "C");

    let external = f.kind(root, "Externe", External);
    f.kind(external, "Appel", Action);
    for kind in [Standard, Application, External, Task, HttpEndpoint] {
        f.fails(
            Command::Create(new_system(external, kind).into()),
            CommandError::KindNotAllowedHere,
        );
    }
    let class = Class::new(external, "C", Position::default());
    f.fails(
        Command::Create(class.into()),
        CommandError::KindNotAllowedHere,
    );

    for leaf in [Action, Task, HttpEndpoint] {
        let parent = f.kind(root, "Feuille", leaf);
        f.fails(
            Command::Create(new_system(parent, Action).into()),
            CommandError::KindNotAllowedHere,
        );
        let class = Class::new(parent, "C", Position::default());
        f.fails(
            Command::Create(class.into()),
            CommandError::KindNotAllowedHere,
        );
    }
}

#[test]
fn a_system_that_holds_something_cannot_become_a_leaf() {
    let mut f = Fixture::new();
    let parent = f.system(f.root, "Parent");
    f.system(parent, "Enfant");
    let holder = f.system(f.root, "Classes");
    f.class(holder, "C");
    for leaf in [Action, Task, HttpEndpoint] {
        f.fails(
            with_kind(&f, parent, leaf),
            CommandError::KindNotAllowedHere,
        );
        f.fails(
            with_kind(&f, holder, leaf),
            CommandError::KindNotAllowedHere,
        );
    }
    f.fails(
        with_kind(&f, parent, External),
        CommandError::KindNotAllowedHere,
    );
    f.fails(
        with_kind(&f, holder, External),
        CommandError::KindNotAllowedHere,
    );

    let calls = f.system(f.root, "Appels");
    f.kind(calls, "Appel", Action);
    f.set_kind(calls, External);
    f.set_kind(calls, Application);
}

#[test]
fn a_system_must_suit_its_new_parent() {
    let mut f = Fixture::new();
    let external = f.kind(f.root, "Externe", External);
    let action = f.kind(f.root, "Action", Action);
    let plain = f.system(f.root, "Simple");
    let class = f.class(f.root, "C");
    f.fails(moved(&f, plain, external), CommandError::KindNotAllowedHere);
    f.fails(moved(&f, plain, action), CommandError::KindNotAllowedHere);
    let mut k = f.project().class(class).expect("classe").clone();
    k.system = external;
    f.fails(Command::Update(k.into()), CommandError::KindNotAllowedHere);
    f.move_system(action, external);

    // Dans un système externe, une action ne change pas de genre.
    f.fails(
        with_kind(&f, action, Task),
        CommandError::KindNotAllowedHere,
    );
}

#[test]
fn the_root_stays_a_plain_system() {
    let mut f = Fixture::new();
    for kind in [Application, External, Action] {
        f.fails(with_kind(&f, f.root, kind), CommandError::RootIsFixed);
    }
}

// --- Changer de genre ---

#[test]
fn changing_kind_erases_what_no_longer_applies_in_one_step() {
    let mut f = Fixture::new();
    let action = f.kind(f.root, "Action", Action);
    let mut system = f.project().system(action).expect("action").clone();
    system.input = "un identifiant".into();
    system.output = "la commande".into();
    f.update(system);
    f.io(
        action,
        IoDirection::Input,
        "id",
        TypeRef::External("u64".into()),
    );
    let before = f.project().clone();

    f.set_kind(action, Standard);
    let system = f.project().system(action).expect("système");
    assert!(system.input.is_empty() && system.output.is_empty());
    assert_eq!(f.project().all_io_values().count(), 0);
    f.ws.undo();
    assert_eq!(f.project(), &before);

    let task = f.kind(f.root, "Tâche", Task);
    let mut system = f.project().system(task).expect("tâche").clone();
    system.schedule = "chaque nuit".into();
    system.recurrence = "toutes les heures".into();
    f.update(system);
    f.io(task, IoDirection::Output, "rapport", TypeRef::Unspecified);
    f.set_kind(task, HttpEndpoint);
    let system = f.project().system(task).expect("point d'entrée");
    assert!(system.schedule.is_empty() && system.recurrence.is_empty());
    let outputs = f.project().io_values(task, IoDirection::Output);
    assert_eq!(outputs.len(), 1, "toujours une sortie");

    let mut system = f.project().system(task).expect("point d'entrée").clone();
    system.http_method = HttpMethod::Post;
    system.route = "/commandes".into();
    f.update(system);
    f.set_kind(task, Action);
    let system = f.project().system(task).expect("action");
    assert_eq!(system.http_method, HttpMethod::Unspecified);
    assert!(system.route.is_empty());
}

#[test]
fn fields_of_another_kind_are_left_empty() {
    let mut f = Fixture::new();
    let mut system = new_system(f.root, Standard);
    system.schedule = "chaque nuit".into();
    system.route = "/x".into();
    system.http_method = HttpMethod::Get;
    system.input = "rien".into();
    let id = system.id;
    f.create(system);
    let system = f.project().system(id).expect("système");
    assert!(system.schedule.is_empty() && system.route.is_empty() && system.input.is_empty());
    assert_eq!(system.http_method, HttpMethod::Unspecified);
}

#[test]
fn becoming_a_reference_drops_links_and_metadata() {
    let mut f = Fixture::new();
    let target = f.system(f.root, "Cible");
    let other = f.system(f.root, "Autre");
    let place = f.system(f.root, "Ailleurs");
    let x = f.system(place, "X");
    f.dependency(x, other);
    f.dependency(other, x);
    let inherited = f.field(f.root, MetadataKind::FreeText);
    f.set(x, inherited, "valeur");
    let own = f.own_field(x, MetadataKind::FreeText);
    f.set(x, own, "propre");
    let before = f.project().clone();

    let mut system = f.project().system(x).expect("X").clone();
    system.kind = Reference;
    f.fails(
        Command::Update(system.clone().into()),
        CommandError::InvalidReference,
    );
    system.target = Some(target);
    f.update(system);
    assert_eq!(f.project().dependencies().count(), 0);
    assert_eq!(f.project().metadata_values().count(), 0);
    assert!(f.project().metadata_field(own).is_none());
    assert!(f.project().metadata_field(inherited).is_some());
    assert_eq!(f.project().references_to(target), [x]);
    f.ws.undo();
    assert_eq!(f.project(), &before);

    // Redevenir un système ordinaire oublie la cible.
    f.ws.redo();
    f.set_kind(x, Standard);
    assert_eq!(f.project().system(x).expect("X").target, None);
    assert!(f.project().references_to(target).is_empty());
}

// --- Références ---

#[test]
fn a_reference_points_to_a_real_system() {
    let mut f = Fixture::new();
    let target = f.system(f.root, "Cible");
    let place = f.system(f.root, "Ailleurs");

    let mut lost = new_system(place, Reference);
    f.fails(
        Command::Create(lost.clone().into()),
        CommandError::InvalidReference,
    );
    let ghost = SystemId::new();
    lost.target = Some(ghost);
    f.fails(
        Command::Create(lost.into()),
        CommandError::NotFound(EntityId::System(ghost)),
    );
    let mut plain = new_system(place, Standard);
    plain.target = Some(target);
    f.fails(
        Command::Create(plain.into()),
        CommandError::InvalidReference,
    );
    f.fails(
        Command::Create(reference(place, f.root).into()),
        CommandError::InvalidReference,
    );
    let first = f.reference(place, target);
    f.fails(
        Command::Create(reference(place, first).into()),
        CommandError::InvalidReference,
    );
    // Un système référencé ne devient pas lui-même une référence.
    let mut system = f.project().system(target).expect("cible").clone();
    system.kind = Reference;
    system.target = Some(place);
    f.fails(
        Command::Update(system.into()),
        CommandError::InvalidReference,
    );
}

#[test]
fn a_reference_never_sits_above_its_target() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let b = f.system(a, "B");
    let target = f.system(b, "Cible");
    let elsewhere = f.system(f.root, "Ailleurs");
    let inside = f.system(target, "Dedans");

    for above in [b, a, f.root] {
        f.fails(
            Command::Create(reference(above, target).into()),
            CommandError::ReferenceAboveTarget,
        );
    }
    let mut refs = vec![
        f.reference(elsewhere, target),
        f.reference(target, target),
        f.reference(inside, target),
    ];
    refs.sort();
    assert_eq!(f.project().references_to(target), refs);
}

#[test]
fn moves_that_would_put_a_reference_above_its_target_are_refused() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let b = f.system(a, "B");
    let target = f.system(b, "Cible");
    let c = f.system(f.root, "C");
    let r = f.reference(c, target);

    f.fails(moved(&f, r, b), CommandError::ReferenceAboveTarget);
    f.fails(moved(&f, r, a), CommandError::ReferenceAboveTarget);
    f.fails(moved(&f, target, c), CommandError::ReferenceAboveTarget);
    // Déplacer un ancêtre de la cible compte aussi.
    f.fails(moved(&f, b, c), CommandError::ReferenceAboveTarget);
    f.move_system(r, target);
    f.move_system(b, c);
}

#[test]
fn deleting_a_target_deletes_its_references() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let target = f.system(a, "Cible");
    let place = f.system(f.root, "Ailleurs");
    let r = f.reference(place, target);
    let before = f.project().clone();

    f.delete(EntityId::System(a));
    assert!(f.project().system(r).is_none());
    assert!(f.project().is_valid());
    f.ws.undo();
    assert_eq!(f.project(), &before);
    assert_eq!(f.project().references_to(target), [r]);

    f.delete(EntityId::System(r));
    assert!(f.project().references_to(target).is_empty());
    assert!(f.project().system(target).is_some());
}

#[test]
fn a_reference_resolves_to_its_target() {
    let mut f = Fixture::new();
    let target = f.system(f.root, "Cible");
    let other = f.system(f.root, "Autre");
    let place = f.system(f.root, "Ailleurs");
    let r = f.reference(place, target);
    assert_eq!(f.project().reference_target_or_self(r), target);
    assert_eq!(f.project().reference_target_or_self(target), target);
    let ghost = SystemId::new();
    assert_eq!(f.project().reference_target_or_self(ghost), ghost);

    let mut system = f.project().system(r).expect("référence").clone();
    system.target = Some(other);
    f.update(system);
    assert!(f.project().references_to(target).is_empty());
    assert_eq!(f.project().references_to(other), [r]);
}

#[test]
fn a_reference_is_never_the_end_of_a_dependency() {
    let mut f = Fixture::new();
    let target = f.system(f.root, "Cible");
    let place = f.system(f.root, "Ailleurs");
    let other = f.system(f.root, "Autre");
    let r = f.reference(place, target);
    f.fails(
        Command::Create(dependency(r, other).into()),
        CommandError::ReferenceNotAnEndpoint,
    );
    f.fails(
        Command::Create(dependency(other, r).into()),
        CommandError::ReferenceNotAnEndpoint,
    );
    let id = f.dependency(other, target);
    let mut d = f.project().dependency(id).expect("dépendance").clone();
    d.to = r;
    f.fails(
        Command::Update(d.into()),
        CommandError::ReferenceNotAnEndpoint,
    );
}

#[test]
fn a_reference_holds_nothing() {
    let mut f = Fixture::new();
    let target = f.system(f.root, "Cible");
    let place = f.system(f.root, "Ailleurs");
    let r = f.reference(place, target);
    let inherited = f.field(f.root, MetadataKind::FreeText);

    f.fails(
        set_text(r, inherited, "valeur"),
        CommandError::MetadataNotApplicable,
    );
    assert!(f.project().fields_applicable_to(r).is_empty());
    let own = MetadataField {
        id: MetadataFieldId::new(),
        owner: r,
        name: "Champ".into(),
        description: String::new(),
        kind: MetadataKind::FreeText,
        scope: MetadataScope::Own,
        required: true,
        order: 0,
    };
    f.fails(
        Command::Create(own.into()),
        CommandError::KindNotAllowedHere,
    );
    let class = Class::new(r, "C", Position::default());
    f.fails(
        Command::Create(class.into()),
        CommandError::KindNotAllowedHere,
    );
    let value = io_value(r, IoDirection::Input, "x", TypeRef::Unspecified);
    f.fails(
        Command::Create(value.into()),
        CommandError::KindNotAllowedHere,
    );
}

// --- Entrées et sorties ---

#[test]
fn inputs_and_outputs_belong_to_actions_and_entry_points() {
    let mut f = Fixture::new();
    let plain = f.system(f.root, "Simple");
    let value = io_value(plain, IoDirection::Input, "x", TypeRef::Unspecified);
    f.fails(
        Command::Create(value.into()),
        CommandError::KindNotAllowedHere,
    );
    let ghost = SystemId::new();
    let value = io_value(ghost, IoDirection::Input, "x", TypeRef::Unspecified);
    f.fails(
        Command::Create(value.into()),
        CommandError::NotFound(EntityId::System(ghost)),
    );

    let action = f.kind(f.root, "Action", Action);
    let mut second = io_value(action, IoDirection::Input, "b", TypeRef::Unspecified);
    second.order = 2;
    let mut first = io_value(action, IoDirection::Input, "a", TypeRef::Unspecified);
    first.order = 1;
    let (first_id, second_id) = (first.id, second.id);
    f.create(second);
    f.create(first);
    let out = f.io(action, IoDirection::Output, "r", TypeRef::Unspecified);
    let ids = |d| {
        let values = f.project().io_values(action, d);
        values.into_iter().map(|v| v.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(IoDirection::Input), [first_id, second_id]);
    assert_eq!(ids(IoDirection::Output), [out]);
    assert!(f.project().io_value(out).is_some());

    // Le propriétaire ne change pas.
    let mut value = f.project().io_value(out).expect("sortie").clone();
    value.owner = f.kind(f.root, "Autre", Action);
    f.fails(Command::Update(value.into()), CommandError::OwnerIsFixed);

    f.delete(EntityId::System(action));
    assert_eq!(f.project().all_io_values().count(), 0);
}

#[test]
fn an_input_typed_by_a_foreign_class_adds_the_dependency() {
    let mut f = Fixture::new();
    let service = f.system(f.root, "Service");
    let action = f.kind(service, "Action", Action);
    let model = f.system(f.root, "Modèle");
    let order = f.class(model, "Commande");
    f.io(
        action,
        IoDirection::Input,
        "commande",
        list(TypeRef::Class(order)),
    );
    assert_eq!(f.links(), [(action, model)]);
    f.ws.undo();
    assert!(f.links().is_empty());
    assert_eq!(f.project().all_io_values().count(), 0);

    // Supprimer la classe laisse son nom.
    f.ws.redo();
    f.delete(EntityId::Class(order));
    let value = f.project().all_io_values().next().expect("entrée");
    assert_eq!(value.spec.ty, list(TypeRef::External("Commande".into())));
}

// --- Collections ---

#[test]
fn collections_of_classes_add_their_dependencies() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let b = f.system(f.root, "B");
    let c = f.system(f.root, "C");
    let user = f.class(a, "Utilisateur");
    let item = f.class(b, "Article");
    let tag = f.class(c, "Étiquette");
    let ty = map(TypeRef::Class(tag), list(TypeRef::Class(item)));
    let attr = f.attribute(user, "articles", ty);
    let mut links = f.links();
    links.sort();
    let mut expected = vec![(a, b), (a, c)];
    expected.sort();
    assert_eq!(links, expected);

    f.delete(EntityId::Class(item));
    let ty = &f.project().attribute(attr).expect("attribut").spec.ty;
    let expected = map(
        TypeRef::Class(tag),
        list(TypeRef::External("Article".into())),
    );
    assert_eq!(ty, &expected);
}

#[test]
fn types_cannot_nest_too_deep() {
    let mut f = Fixture::new();
    let class = f.class(f.root, "C");
    let nest = |depth: usize| (1..depth).fold(TypeRef::Unspecified, |t, _| list(t));
    assert_eq!(nest(MAX_TYPE_DEPTH).depth(), MAX_TYPE_DEPTH);
    f.attribute(class, "ok", nest(MAX_TYPE_DEPTH));
    f.fails(
        Command::Create(attribute(class, "trop", nest(MAX_TYPE_DEPTH + 1)).into()),
        CommandError::TypeTooDeep,
    );
}

#[test]
fn a_project_read_back_must_be_sound() {
    let mut f = Fixture::new();
    let class = f.class(f.root, "C");
    let target = f.system(f.root, "Cible");
    let place = f.system(f.root, "Ailleurs");
    let r = f.reference(place, target);
    let action = f.kind(f.root, "Action", Action);
    f.io(action, IoDirection::Input, "x", TypeRef::Unspecified);
    let entities = f.project().entities();
    assert_eq!(
        Project::from_entities(entities.clone()).as_ref(),
        Some(f.project())
    );

    // Une référence vient après sa cible : l'ordre reste insérable en base.
    let position = |id| entities.iter().position(|e| e.id() == EntityId::System(id));
    assert!(position(target) < position(r));

    let too_deep = (0..MAX_TYPE_DEPTH).fold(TypeRef::Unspecified, |t, _| list(t));
    let mut broken = entities.clone();
    broken.push(attribute(class, "a", too_deep).into());
    assert!(Project::from_entities(broken).is_none());

    let mut broken = entities.clone();
    broken.retain(|e| e.id() != EntityId::System(target));
    assert!(Project::from_entities(broken).is_none());

    let mut broken = entities;
    broken.retain(|e| e.id() != EntityId::System(action));
    assert!(Project::from_entities(broken).is_none());
}

// --- Requêtes ---

#[test]
fn entry_points_are_listed_in_hierarchical_order() {
    let mut f = Fixture::new();
    let root = f.root;
    let b = f.kind(root, "B", Application);
    let a = f.kind(root, "A", Application);
    let b2 = f.kind(b, "z", HttpEndpoint);
    let b1 = f.kind(b, "a", Task);
    f.kind(b, "action", Action);
    let a1 = f.kind(a, "y", Task);
    let top = f.kind(root, "C", HttpEndpoint);
    let inner = f.system(a, "Interne");
    let deep = f.kind(inner, "b", HttpEndpoint);
    // Par nom, sans tenir compte de la casse : « Interne » avant « y ».
    assert_eq!(f.project().entry_points(), [deep, a1, b1, b2, top]);
}

#[test]
fn exit_points_are_listed_apart_from_entry_points() {
    let mut f = Fixture::new();
    let app = f.kind(f.root, "App", Application);
    let mail = f.kind(app, "z", Notification);
    let file = f.kind(app, "a", File);
    let task = f.kind(app, "m", Task);
    let call = f.kind(f.root, "B", HttpCall);
    assert_eq!(f.project().exit_points(), [file, mail, call]);
    assert_eq!(f.project().entry_points(), [task]);
    // « Écrire » se range avec les E, pas après « z ».
    let write = f.kind(app, "Écrire", File);
    assert_eq!(f.project().exit_points(), [file, write, mail, call]);
}

// --- Points de sortie ---

#[test]
fn a_file_a_message_or_a_notification_gets_no_answer() {
    let mut f = Fixture::new();
    for kind in [File, Message, Notification] {
        let id = f.kind(f.root, "Sortie", kind);
        f.io(id, IoDirection::Input, "contenu", TypeRef::Unspecified);
        let answer = io_value(id, IoDirection::Output, "r", TypeRef::Unspecified);
        f.fails(
            Command::Create(answer.into()),
            CommandError::KindNotAllowedHere,
        );
    }
    let call = f.kind(f.root, "Appel", HttpCall);
    f.io(call, IoDirection::Output, "réponse", TypeRef::Unspecified);
}

#[test]
fn turning_a_call_into_a_file_keeps_only_what_is_sent() {
    let mut f = Fixture::new();
    let id = f.kind(f.root, "Appel", HttpCall);
    let mut system = f.project().system(id).expect("appel").clone();
    system.http_method = HttpMethod::Post;
    system.route = "https://exemple.fr".into();
    system.input = "la facture".into();
    system.output = "un accusé".into();
    system.destination = "ignorée".into();
    f.update(system);
    let system = f.project().system(id).expect("appel");
    assert!(system.destination.is_empty(), "un appel a une adresse");
    let sent = f.io(id, IoDirection::Input, "facture", TypeRef::Unspecified);
    f.io(id, IoDirection::Output, "accusé", TypeRef::Unspecified);
    let before = f.project().clone();

    f.set_kind(id, File);
    let system = f.project().system(id).expect("fichier");
    assert_eq!(system.input, "la facture");
    assert!(system.output.is_empty() && system.route.is_empty());
    assert_eq!(system.http_method, HttpMethod::Unspecified);
    let left: Vec<_> = f.project().all_io_values().map(|v| v.id).collect();
    assert_eq!(left, [sent]);
    f.ws.undo();
    assert_eq!(f.project(), &before);

    // D'un point d'entrée HTTP à un appel : la méthode et l'adresse restent.
    let endpoint = f.kind(f.root, "Route", HttpEndpoint);
    let mut system = f.project().system(endpoint).expect("route").clone();
    system.route = "/x".into();
    f.update(system);
    f.set_kind(endpoint, HttpCall);
    assert_eq!(f.project().system(endpoint).expect("appel").route, "/x");
}

#[test]
fn diagnostics_ask_where_an_exit_point_goes() {
    let mut f = Fixture::new();
    let app = f.kind(f.root, "App", Application);
    for kind in [HttpCall, File, Message, Notification] {
        let id = f.kind(app, &format!("{kind:?}"), kind);
        let found = kinds_on(f.project(), id);
        assert!(found.contains(&DiagnosticKind::MissingDestination));
        assert!(found.contains(&DiagnosticKind::MissingIo));
        let mut system = f.project().system(id).expect("sortie").clone();
        match kind {
            HttpCall => system.route = "https://exemple.fr".into(),
            _ => system.destination = "quelque part".into(),
        }
        system.input = "la commande".into();
        f.update(system);
        let found = kinds_on(f.project(), id);
        assert!(found.is_empty(), "{found:?}");
    }
    let lost = f.kind(f.root, "Perdu", File);
    let found = kinds_on(f.project(), lost);
    assert!(found.contains(&DiagnosticKind::ExitPointOutsideApplication));
}

// --- Diagnostics ---

fn kinds_on(p: &Project, id: SystemId) -> Vec<DiagnosticKind> {
    let found = diagnose(p).into_iter();
    found
        .filter(|d| d.target == EntityId::System(id))
        .map(|d| d.kind)
        .collect()
}

#[test]
fn diagnostics_point_at_vague_actions_and_entry_points() {
    let mut f = Fixture::new();
    let app = f.kind(f.root, "App", Application);
    let action = f.kind(app, "Action", Action);
    let task = f.kind(app, "Tâche", Task);
    let endpoint = f.kind(app, "Route", HttpEndpoint);
    assert!(kinds_on(f.project(), action).contains(&DiagnosticKind::MissingIo));
    assert!(kinds_on(f.project(), task).contains(&DiagnosticKind::MissingSchedule));
    assert!(kinds_on(f.project(), endpoint).contains(&DiagnosticKind::MissingRoute));
    assert!(!kinds_on(f.project(), task).contains(&DiagnosticKind::EntryPointOutsideApplication));

    let mut system = f.project().system(action).expect("action").clone();
    system.output = "la commande créée".into();
    f.update(system);
    f.io(task, IoDirection::Input, "lot", TypeRef::Unspecified);
    let mut system = f.project().system(task).expect("tâche").clone();
    system.recurrence = "toutes les 5 min".into();
    f.update(system);
    let mut system = f.project().system(endpoint).expect("route").clone();
    system.route = "/commandes".into();
    system.output = "la commande".into();
    f.update(system);
    for id in [action, task, endpoint] {
        let kinds = kinds_on(f.project(), id);
        assert!(kinds.is_empty(), "{kinds:?}");
    }

    let lost = f.kind(f.root, "Perdue", Task);
    assert!(kinds_on(f.project(), lost).contains(&DiagnosticKind::EntryPointOutsideApplication));
}

#[test]
fn an_enumeration_needs_variants() {
    let mut f = Fixture::new();
    let id = f.class(f.root, "Couleur");
    let mut class = f.project().class(id).expect("classe").clone();
    class.kind = ClassKind::Enumeration;
    class.description = "Couleurs".into();
    f.update(class);
    let empty = |p: &Project| {
        diagnose(p)
            .into_iter()
            .any(|d| d.target == EntityId::Class(id) && d.kind == DiagnosticKind::EmptyEnumeration)
    };
    assert!(empty(f.project()));
    f.attribute(id, "Rouge", TypeRef::Unspecified);
    assert!(!empty(f.project()));
}

#[test]
fn local_paths_must_stay_inside_the_project_folder() {
    let mut f = Fixture::new();
    let id = f.system(f.root, "A");
    let link = |kind, target: &str| ContextLink {
        id: ContextLinkId::new(),
        kind,
        target: target.into(),
        label: String::new(),
    };
    let bad = [
        link(LinkKind::LocalPath, "/etc/passwd"),
        link(LinkKind::LocalPath, "C:\\Windows"),
        link(LinkKind::LocalPath, "docs/../../secret.md"),
    ];
    let good = [
        link(LinkKind::LocalPath, "docs/spec.md"),
        link(LinkKind::Url, "https://example.com/../x"),
    ];
    let mut system = f.project().system(id).expect("A").clone();
    system.links = bad.iter().chain(&good).cloned().collect();
    f.update(system);
    let found: Vec<_> = kinds_on(f.project(), id)
        .into_iter()
        .filter_map(|k| match k {
            DiagnosticKind::LinkOutsideProject { link } => Some(link),
            _ => None,
        })
        .collect();
    assert_eq!(found, bad.clone().map(|l| l.id));

    // Aussi sur les classes.
    let class = f.class(f.root, "C");
    let mut k = f.project().class(class).expect("classe").clone();
    k.links = vec![bad[0].clone()];
    f.update(k);
    let on_class = diagnose(f.project()).into_iter().any(|d| {
        d.target == EntityId::Class(class)
            && d.kind == DiagnosticKind::LinkOutsideProject { link: bad[0].id }
    });
    assert!(on_class);
}

#[test]
fn links_are_judged_by_their_target() {
    let reach = |kind, target: &str| {
        ContextLink {
            id: ContextLinkId::new(),
            kind,
            target: target.into(),
            label: "https://exemple.fr".into(),
        }
        .reach()
    };
    for good in [
        "https://exemple.fr",
        " HTTP://exemple.fr ",
        "mailto:a@exemple.fr",
    ] {
        assert_eq!(reach(LinkKind::Url, good), LinkReach::Expected, "{good}");
    }
    for file in ["file:///C:/x.exe", "FILE://serveur/partage/x"] {
        assert_eq!(reach(LinkKind::Url, file), LinkReach::LocalFile, "{file}");
    }
    for bad in [
        "",
        "exemple.fr",
        "javascript:alert(1)",
        "ms-msdt:/id",
        "\\\\serveur\\x.exe",
        "C:\\x.exe",
        "https:x",
    ] {
        assert_eq!(reach(LinkKind::Url, bad), LinkReach::Unsupported, "{bad}");
    }
    let path = |target| reach(LinkKind::LocalPath, target);
    assert_eq!(path("docs/a.md"), LinkReach::Expected);
    assert_eq!(path("../a.md"), LinkReach::OutsideProject);
}

#[test]
fn suspicious_addresses_are_reported() {
    let mut f = Fixture::new();
    let id = f.system(f.root, "A");
    let link = |target: &str| ContextLink {
        id: ContextLinkId::new(),
        kind: LinkKind::Url,
        target: target.into(),
        label: String::new(),
    };
    let links = [
        link("https://exemple.fr"),
        link("file:///etc/passwd"),
        link("ms-msdt:/id"),
        link(""),
    ];
    let mut system = f.project().system(id).expect("A").clone();
    system.links = links.to_vec();
    f.update(system);
    let kinds = kinds_on(f.project(), id);
    let count = |wanted: DiagnosticKind| kinds.iter().filter(|k| **k == wanted).count();
    assert_eq!(
        count(DiagnosticKind::LinkToLocalFile { link: links[1].id }),
        1
    );
    assert_eq!(
        count(DiagnosticKind::LinkUnsupported { link: links[2].id }),
        1
    );
    assert_eq!(
        count(DiagnosticKind::LinkUnsupported { link: links[3].id }),
        0
    );
}

#[test]
fn references_ask_for_neither_name_nor_description() {
    let mut f = Fixture::new();
    let target = f.system(f.root, "Cible");
    let place = f.system(f.root, "Ailleurs");
    let r = f.reference(place, target);
    let r2 = f.reference(place, target);
    assert!(kinds_on(f.project(), r).is_empty());
    assert!(kinds_on(f.project(), r2).is_empty());
}

#[test]
fn an_input_without_its_dependency_is_reported() {
    let mut f = Fixture::new();
    let action = f.kind(f.root, "Action", Action);
    let model = f.system(f.root, "Modèle");
    let class = f.class(model, "Commande");
    let value = f.io(action, IoDirection::Input, "", TypeRef::Class(class));
    let link = f.project().dependencies().next().expect("dépendance").id;
    f.delete(EntityId::Dependency(link));
    let found: Vec<_> = diagnose(f.project())
        .into_iter()
        .filter(|d| d.target == EntityId::IoValue(value))
        .map(|d| d.kind)
        .collect();
    assert!(found.contains(&DiagnosticKind::MissingDependency {
        from: action,
        to: model
    }));
    assert!(found.contains(&DiagnosticKind::MissingName));
}

// --- Effet net ---

#[test]
fn net_creates_a_target_before_its_references() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let b = f.system(a, "B");
    let place = f.system(f.root, "Ailleurs");
    let target = new_system(b, Standard);
    let r = reference(place, target.id);
    let (target_id, r_id) = (target.id, r.id);
    let log = f.run(Command::Batch(vec![
        Command::Create(target.into()),
        Command::Create(r.into()),
    ]));
    let order = |changes: &ChangeSet| -> Vec<EntityId> {
        changes.0.iter().filter_map(Change::entity_id).collect()
    };
    let net = order(&log.net_effect());
    let at = |id| net.iter().position(|e| *e == EntityId::System(id));
    assert!(at(target_id) < at(r_id));
    let back = order(&log.net_effect().inverse());
    let at = |id| back.iter().position(|e| *e == EntityId::System(id));
    assert!(at(r_id) < at(target_id));
}

// --- Copies ---

/// L'application tient plusieurs copies d'un même projet : seul ce qui diffère doit compter double.
#[test]
fn a_copy_shares_what_did_not_change() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let b = f.system(f.root, "B");
    let project = f.project().clone();
    let mut copy = project.clone();
    let mut renamed = project.system(a).unwrap().clone();
    renamed.name = "A2".into();
    copy.apply(&ChangeSet(vec![Change::updated(
        project.system(a).unwrap().clone(),
        renamed,
    )]));
    let is_shared = |id| std::ptr::eq(project.system(id).unwrap(), copy.system(id).unwrap());
    assert!(is_shared(b) && !is_shared(a));
    assert_eq!(project.system(a).unwrap().name, "A");
    assert_eq!(copy.system(a).unwrap().name, "A2");
}

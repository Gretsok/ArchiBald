//! Description des changements et des conflits.

use archibald_core::*;
use archibald_export::{ChangeAction, describe_changes, describe_conflict, summarize_changes};
use archibald_i18n::Lang;

struct Base {
    root: System,
    shop: System,
}

fn base() -> Base {
    let root = System::new(None, "Boutique", Position::default());
    let mut shop = System::new(Some(root.id), "Catalogue", Position::default());
    shop.description = "Produits".into();
    Base { root, shop }
}

fn project(b: &Base, extra: Vec<Entity>) -> Project {
    let mut all: Vec<Entity> = vec![b.root.clone().into(), b.shop.clone().into()];
    all.extend(extra);
    Project::from_entities(all).expect("root")
}

fn attribute(class: &Class, name: &str, order: i32) -> Attribute {
    Attribute {
        id: AttributeId::new(),
        class: class.id,
        name: name.into(),
        description: String::new(),
        spec: TypeSpec::default(),
        order,
        comment: String::new(),
    }
}

/// Une classe « Panier » avec 3 attributs et une méthode (un paramètre, un retour).
fn cart(b: &Base) -> (Vec<Entity>, Class) {
    let class = Class::new(b.shop.id, "Panier", Position::default());
    let method = Method {
        id: MethodId::new(),
        class: class.id,
        name: "total".into(),
        description: String::new(),
        order: 0,
        comment: String::new(),
    };
    let entities: Vec<Entity> = vec![
        class.clone().into(),
        attribute(&class, "lignes", 0).into(),
        attribute(&class, "client", 1).into(),
        attribute(&class, "date", 2).into(),
        method.clone().into(),
        Parameter {
            id: ParameterId::new(),
            method: method.id,
            name: "taux".into(),
            description: String::new(),
            spec: TypeSpec {
                ty: TypeRef::External("f32".into()),
                passing: Passing::Copy,
            },
            order: 0,
            comment: String::new(),
        }
        .into(),
        ReturnValue {
            method: method.id,
            description: String::new(),
            spec: TypeSpec {
                ty: TypeRef::External("Total".into()),
                passing: Passing::Unspecified,
            },
            comment: String::new(),
        }
        .into(),
    ];
    (entities, class)
}

fn created(entities: &[Entity]) -> ChangeSet {
    ChangeSet(entities.iter().cloned().map(Change::created).collect())
}

#[test]
fn added_class_folds_its_members_into_one_line() {
    let b = base();
    let (entities, _) = cart(&b);
    let before = project(&b, vec![]);
    let after = project(&b, entities.clone());
    let lines = describe_changes(&before, &after, &created(&entities), Lang::Fr);
    assert_eq!(lines.len(), 1, "{lines:#?}");
    let line = &lines[0];
    assert_eq!(line.action, ChangeAction::Added);
    assert_eq!(line.title, "Classe Boutique / Catalogue / Panier");
    let find = |label: &str| line.details.iter().find(|d| d.label == label).expect(label);
    assert_eq!(
        find("Attributs").after.as_deref(),
        Some("lignes, client, date")
    );
    assert_eq!(find("Méthodes").after.as_deref(), Some("total"));
    assert_eq!(find("Attributs").before, None);
}

#[test]
fn removed_class_lists_members_as_before_values() {
    let b = base();
    let (entities, _) = cart(&b);
    let before = project(&b, entities.clone());
    let after = project(&b, vec![]);
    let removal = created(&entities).inverse();
    let lines = describe_changes(&before, &after, &removal, Lang::En);
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert_eq!(lines[0].action, ChangeAction::Removed);
    assert_eq!(lines[0].title, "Class Boutique / Catalogue / Panier");
    assert_eq!(
        lines[0].details[0].before.as_deref(),
        // L'inverse défait les créations à l'envers.
        Some("date, client, lignes")
    );
    assert_eq!(lines[0].details[0].after, None);
}

#[test]
fn summary_names_one_and_counts_many() {
    let b = base();
    let (entities, _) = cart(&b);
    let before = project(&b, vec![]);
    let after = project(&b, entities.clone());
    let changes = created(&entities);
    assert_eq!(
        summarize_changes(&before, &after, &changes, Lang::Fr),
        "Ajout de la classe Panier, de 3 attributs, de la méthode total, du paramètre taux et du retour de total"
    );
    assert_eq!(
        summarize_changes(&before, &after, &changes, Lang::En),
        "Added class Panier, 3 attributes, method total, parameter taux and return of total"
    );
    assert_eq!(
        summarize_changes(&before, &before, &ChangeSet::default(), Lang::En),
        "No change"
    );
}

#[test]
fn summary_of_a_class_with_attributes() {
    let b = base();
    let class = Class::new(b.shop.id, "Panier", Position::default());
    let attrs: Vec<Entity> = (0..3)
        .map(|i| attribute(&class, &format!("a{i}"), i).into())
        .collect();
    let mut entities: Vec<Entity> = vec![class.into()];
    entities.extend(attrs);
    let (before, after) = (project(&b, vec![]), project(&b, entities.clone()));
    assert_eq!(
        summarize_changes(&before, &after, &created(&entities), Lang::Fr),
        "Ajout de la classe Panier et de 3 attributs"
    );
}

#[test]
fn moves_fit_on_one_line() {
    let b = base();
    let classes: Vec<Class> = (0..3)
        .map(|i| Class::new(b.shop.id, format!("C{i}"), Position::default()))
        .collect();
    let before = project(&b, classes.iter().cloned().map(Entity::from).collect());
    let moved: Vec<Class> = classes
        .iter()
        .map(|c| Class {
            position: Position::new(10.0, 20.0),
            ..c.clone()
        })
        .collect();
    let after = project(&b, moved.iter().cloned().map(Entity::from).collect());
    let all = ChangeSet(
        classes
            .iter()
            .zip(&moved)
            .map(|(a, b)| Change::updated(a.clone(), b.clone()))
            .collect(),
    );
    let lines = describe_changes(&before, &after, &all, Lang::Fr);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].title, "Déplacement de 3 nœuds");
    assert_eq!(
        summarize_changes(&before, &after, &all, Lang::Fr),
        "Déplacement de 3 classes"
    );
    // Un seul déplacement garde son détail.
    let one = ChangeSet(all.0[..1].to_vec());
    let lines = describe_changes(&before, &after, &one, Lang::En);
    assert_eq!(lines[0].title, "Class Boutique / Catalogue / C0");
    assert_eq!(lines[0].details.len(), 1);
    assert_eq!(lines[0].details[0].label, "Position");
    assert_eq!(lines[0].details[0].after.as_deref(), Some("(10, 20)"));
}

#[test]
fn modified_entity_lists_changed_fields_only() {
    let b = base();
    let mut renamed = b.shop.clone();
    renamed.name = "Rayon".into();
    renamed.description = String::new();
    renamed.strict_dependencies = true;
    let before = project(&b, vec![]);
    let after =
        Project::from_entities([b.root.clone().into(), renamed.clone().into()]).expect("root");
    let changes = ChangeSet(vec![Change::updated(b.shop.clone(), renamed)]);
    let lines = describe_changes(&before, &after, &changes, Lang::En);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].action, ChangeAction::Modified);
    assert_eq!(lines[0].title, "System Boutique / Rayon");
    let details: Vec<_> = lines[0]
        .details
        .iter()
        .map(|d| (d.label.as_str(), d.before.as_deref(), d.after.as_deref()))
        .collect();
    assert_eq!(
        details,
        vec![
            ("Name", Some("Catalogue"), Some("Rayon")),
            ("Description", Some("Produits"), None),
            ("Strict dependencies", Some("no"), Some("yes")),
        ]
    );
}

#[test]
fn conflict_text_names_both_sides() {
    let b = base();
    let mut main = b.shop.clone();
    main.name = "Rayon".into();
    let mut incoming = b.shop.clone();
    incoming.name = "Vitrine".into();
    let project =
        Project::from_entities([b.root.clone().into(), main.clone().into()]).expect("root");
    let conflict = Conflict {
        entity: EntityId::System(b.shop.id),
        kind: ConflictKind::BothChanged(vec![Field::Name]),
        base: Some(b.shop.clone().into()),
        target: Some(main.into()),
        incoming: Some(incoming.into()),
    };
    let text = describe_conflict(&project, &conflict, Lang::En);
    assert_eq!(text.title, "System Boutique / Rayon");
    assert_eq!(text.reason, "Both versions changed: Name");
    assert_eq!(text.main, "Name: Rayon");
    assert_eq!(text.incoming, "Name: Vitrine");

    let deleted = Conflict {
        kind: ConflictKind::DeletedInTarget,
        target: None,
        ..conflict.clone()
    };
    let text = describe_conflict(&project, &deleted, Lang::Fr);
    assert_eq!(text.main, "supprimé");
    assert_eq!(text.incoming, "Nom : Vitrine");
    assert!(
        text.reason
            .starts_with("Supprimé dans la version principale")
    );

    let invalid = Conflict {
        kind: ConflictKind::Invalid(CommandError::SelfDependency),
        ..conflict
    };
    assert!(
        describe_conflict(&project, &invalid, Lang::En)
            .reason
            .contains("cannot depend on itself")
    );
}

#[test]
fn conflict_text_explains_a_hierarchy_too_deep() {
    let b = base();
    let conflict = Conflict {
        entity: EntityId::System(b.shop.id),
        kind: ConflictKind::Invalid(CommandError::TooDeep),
        base: None,
        target: None,
        incoming: Some(b.shop.clone().into()),
    };
    for lang in Lang::ALL {
        let reason = describe_conflict(&project(&b, vec![]), &conflict, lang).reason;
        assert!(reason.contains(&MAX_DEPTH.to_string()), "{reason}");
    }
}

// --- Genres, entrées et sorties, notes, liens ---

/// Un endpoint HTTP sous Catalogue, avec une entrée et une sortie.
fn endpoint(b: &Base) -> (Vec<Entity>, System) {
    let mut s = System::new(Some(b.shop.id), "Lister", Position::default());
    s.kind = SystemKind::HttpEndpoint;
    s.http_method = HttpMethod::Get;
    s.route = "/produits".into();
    let value = |name: &str, direction| IoValue {
        id: IoValueId::new(),
        owner: s.id,
        direction,
        name: name.into(),
        description: String::new(),
        comment: String::new(),
        spec: TypeSpec::default(),
        order: 0,
    };
    let entities = vec![
        s.clone().into(),
        value("filtre", IoDirection::Input).into(),
        value("page", IoDirection::Input).into(),
        value("produits", IoDirection::Output).into(),
    ];
    (entities, s)
}

#[test]
fn a_node_is_titled_by_its_kind_and_folds_its_inputs_and_outputs() {
    let b = base();
    let (entities, _) = endpoint(&b);
    let before = project(&b, vec![]);
    let after = project(&b, entities.clone());
    let lines = describe_changes(&before, &after, &created(&entities), Lang::Fr);
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert_eq!(
        lines[0].title,
        "Endpoint HTTP Boutique / Catalogue / Lister"
    );
    let find = |label: &str| {
        let found = lines[0].details.iter().find(|d| d.label == label);
        found.expect(label).after.clone()
    };
    assert_eq!(find("Entrées").as_deref(), Some("filtre, page"));
    assert_eq!(find("Sorties").as_deref(), Some("produits"));
    assert_eq!(
        summarize_changes(&before, &after, &created(&entities), Lang::Fr),
        "Ajout de l'endpoint HTTP Lister, de 2 entrées et de la sortie produits"
    );
    // Seule, une entrée garde sa ligne, titrée par son sens.
    let alone = created(&entities[1..2]);
    let lines = describe_changes(&after, &after, &alone, Lang::En);
    assert_eq!(
        lines[0].title,
        "Input Boutique / Catalogue / Lister / filtre"
    );
}

#[test]
fn every_new_field_has_its_own_label() {
    let b = base();
    let mut after = b.shop.clone();
    after.kind = SystemKind::Task;
    after.comment = "Lancée par l'ordonnanceur.".into();
    after.schedule = "Chaque nuit".into();
    after.recurrence = "Toutes les heures".into();
    after.input = "Rien".into();
    after.output = "Un rapport".into();
    after.links = vec![ContextLink {
        id: ContextLinkId::new(),
        kind: LinkKind::Url,
        target: "https://exemple.org".into(),
        label: "Doc".into(),
    }];
    let p = project(&b, vec![]);
    let changes = ChangeSet(vec![Change::updated(b.shop.clone(), after.clone())]);
    let lines = describe_changes(&p, &p, &changes, Lang::En);
    let details: Vec<_> = lines[0]
        .details
        .iter()
        .map(|d| (d.label.as_str(), d.before.as_deref(), d.after.as_deref()))
        .collect();
    assert_eq!(
        details,
        vec![
            ("Kind", Some("System"), Some("Task")),
            ("Comment", None, Some("Lancée par l'ordonnanceur.")),
            ("Context links", None, Some("Doc (https://exemple.org)")),
            ("Input", None, Some("Rien")),
            ("Output", None, Some("Un rapport")),
            ("Schedule", None, Some("Chaque nuit")),
            ("Repeats", None, Some("Toutes les heures")),
        ]
    );
    let mut http = b.shop.clone();
    http.kind = SystemKind::HttpEndpoint;
    http.http_method = HttpMethod::Delete;
    http.route = "/x".into();
    let changes = ChangeSet(vec![Change::updated(b.shop.clone(), http)]);
    let lines = describe_changes(&p, &p, &changes, Lang::Fr);
    let labels: Vec<_> = lines[0]
        .details
        .iter()
        .map(|d| (d.label.as_str(), d.after.as_deref()))
        .collect();
    assert_eq!(
        labels,
        vec![
            ("Genre", Some("Endpoint HTTP")),
            ("Méthode HTTP", Some("DELETE")),
            ("Route", Some("/x")),
        ]
    );
}

#[test]
fn the_kind_of_a_class_is_not_called_a_field_type() {
    let b = base();
    let class = Class::new(b.shop.id, "Statut", Position::default());
    let mut enumeration = class.clone();
    enumeration.kind = ClassKind::Enumeration;
    let p = project(&b, vec![class.clone().into()]);
    let changes = ChangeSet(vec![Change::updated(class.clone(), enumeration.clone())]);
    let lines = describe_changes(&p, &p, &changes, Lang::Fr);
    assert_eq!(lines[0].title, "Énumération Boutique / Catalogue / Statut");
    assert_eq!(lines[0].details[0].label, "Genre");
    assert_eq!(lines[0].details[0].before.as_deref(), Some("Classe"));
    assert_eq!(lines[0].details[0].after.as_deref(), Some("Énumération"));
    let conflict = Conflict {
        entity: EntityId::Class(class.id),
        kind: ConflictKind::BothChanged(vec![Field::Kind]),
        base: Some(class.clone().into()),
        target: Some(enumeration.into()),
        incoming: Some(
            Class {
                kind: ClassKind::Struct,
                ..class
            }
            .into(),
        ),
    };
    let text = describe_conflict(&p, &conflict, Lang::En);
    assert_eq!(text.reason, "Both versions changed: Kind");
    assert_eq!(text.main, "Kind: Enumeration");
    assert_eq!(text.incoming, "Kind: Structure");
    // Le type d'un champ de métadonnées garde son nom.
    let field = MetadataField {
        id: MetadataFieldId::new(),
        owner: b.root.id,
        name: "Langage".into(),
        description: String::new(),
        kind: MetadataKind::FreeText,
        scope: MetadataScope::Descendants,
        required: false,
        order: 0,
    };
    let mut choice = field.clone();
    choice.kind = MetadataKind::Enumeration(vec![]);
    let changes = ChangeSet(vec![Change::updated(field, choice)]);
    let lines = describe_changes(&p, &p, &changes, Lang::En);
    assert_eq!(lines[0].details[0].label, "Field type");
}

#[test]
fn a_reference_is_named_after_its_target() {
    let b = base();
    let mut reference = System::new(Some(b.root.id), "", Position::default());
    reference.kind = SystemKind::Reference;
    reference.target = Some(b.shop.id);
    let before = project(&b, vec![]);
    let after = project(&b, vec![reference.clone().into()]);
    let changes = created(&[reference.into()]);
    let lines = describe_changes(&before, &after, &changes, Lang::Fr);
    assert_eq!(
        lines[0].title,
        "Référence Boutique / → Boutique / Catalogue"
    );
    assert_eq!(
        summarize_changes(&before, &after, &changes, Lang::Fr),
        "Ajout de la référence → Boutique / Catalogue"
    );
}

// --- Points de sortie ---

fn details(lines: &[archibald_export::ChangeLine]) -> Vec<(&str, Option<&str>, Option<&str>)> {
    let all = lines.iter().flat_map(|l| &l.details);
    all.map(|d| (d.label.as_str(), d.before.as_deref(), d.after.as_deref()))
        .collect()
}

#[test]
fn exit_points_read_in_their_own_words() {
    let b = base();
    let mut call = System::new(Some(b.shop.id), "Débiter", Position::default());
    call.kind = SystemKind::HttpCall;
    call.http_method = HttpMethod::Post;
    call.route = "https://a".into();
    let mut after = call.clone();
    after.route = "https://b".into();
    after.input = "Le montant".into();
    after.output = "Le reçu".into();
    let p = project(&b, vec![call.clone().into()]);
    let changes = ChangeSet(vec![Change::updated(call.clone(), after.clone())]);
    let lines = describe_changes(&p, &p, &changes, Lang::Fr);
    assert_eq!(lines[0].title, "Appel HTTP Boutique / Catalogue / Débiter");
    assert_eq!(
        details(&lines),
        [
            ("Envoyé", None, Some("Le montant")),
            ("Réponse", None, Some("Le reçu")),
            ("Adresse", Some("https://a"), Some("https://b")),
        ]
    );
    // Devenu fichier : l'adresse perdue garde le nom qu'elle avait.
    let mut file = System {
        kind: SystemKind::File,
        destination: "recus/{id}.pdf".into(),
        ..after.clone()
    };
    file.clear_fields_of_other_kinds();
    let changes = ChangeSet(vec![Change::updated(after.clone(), file.clone())]);
    let lines = describe_changes(&p, &p, &changes, Lang::En);
    assert_eq!(lines[0].title, "File Boutique / Catalogue / Débiter");
    assert_eq!(
        details(&lines),
        [
            ("Kind", Some("HTTP call"), Some("File")),
            ("Response", Some("Le reçu"), None),
            ("HTTP method", Some("POST"), None),
            ("Address", Some("https://b"), None),
            ("Destination", None, Some("recus/{id}.pdf")),
        ]
    );
    let conflict = Conflict {
        entity: EntityId::System(call.id),
        kind: ConflictKind::BothChanged(vec![Field::Destination]),
        base: Some(file.clone().into()),
        target: Some(file.clone().into()),
        incoming: Some(
            System {
                destination: String::new(),
                ..file.clone()
            }
            .into(),
        ),
    };
    let text = describe_conflict(&p, &conflict, Lang::Fr);
    assert_eq!(text.title, "Fichier Boutique / Catalogue / Débiter");
    assert_eq!(text.reason, "Les deux versions ont modifié : Destination");
    assert_eq!(text.main, "Destination : recus/{id}.pdf");
    assert_eq!(text.incoming, "Destination : (vide)");
    // Supprimé d'un côté, changé de genre de l'autre : même le champ effacé est montré.
    let conflict = Conflict {
        kind: ConflictKind::DeletedInTarget,
        base: Some(after.into()),
        target: None,
        incoming: Some(file.into()),
        ..conflict
    };
    let text = describe_conflict(&p, &conflict, Lang::En);
    assert!(text.incoming.contains("Kind: File"), "{}", text.incoming);
    assert!(text.incoming.contains("(empty)"), "{}", text.incoming);
}

#[test]
fn an_added_exit_point_folds_what_it_sends() {
    let b = base();
    let mut file = System::new(Some(b.shop.id), "Facture", Position::default());
    file.kind = SystemKind::File;
    let value = |owner, name: &str, direction| IoValue {
        id: IoValueId::new(),
        owner,
        direction,
        name: name.into(),
        description: String::new(),
        comment: String::new(),
        spec: TypeSpec::default(),
        order: 0,
    };
    let entities: Vec<Entity> = vec![
        file.clone().into(),
        value(file.id, "total", IoDirection::Input).into(),
    ];
    let before = project(&b, vec![]);
    let after = project(&b, entities.clone());
    let changes = created(&entities);
    let lines = describe_changes(&before, &after, &changes, Lang::Fr);
    assert_eq!(lines[0].title, "Fichier Boutique / Catalogue / Facture");
    assert_eq!(details(&lines), [("Contenu", None, Some("total"))]);
    assert_eq!(
        summarize_changes(&before, &after, &changes, Lang::Fr),
        "Ajout du fichier Facture et de l'entrée total"
    );
    let alone = describe_changes(&after, &after, &created(&entities[1..]), Lang::En);
    assert_eq!(
        alone[0].title,
        "Content Boutique / Catalogue / Facture / total"
    );
    let mut call = file;
    call.kind = SystemKind::HttpCall;
    let entities: Vec<Entity> = vec![
        call.clone().into(),
        value(call.id, "montant", IoDirection::Input).into(),
        value(call.id, "reçu", IoDirection::Output).into(),
    ];
    let after = project(&b, entities.clone());
    let lines = describe_changes(&before, &after, &created(&entities), Lang::En);
    assert_eq!(
        details(&lines),
        [
            ("Sent", None, Some("montant")),
            ("Response", None, Some("reçu"))
        ]
    );
}

#[test]
fn implemented_and_linked_elements_are_named_in_changes() {
    let b = base();
    let mut payable = Class::new(b.root.id, "Payable", Position::default());
    payable.kind = ClassKind::Interface;
    let cart = Class::new(b.shop.id, "Panier", Position::default());
    let mut implementing = cart.clone();
    let outside = TypeRef::External("Clone".into());
    implementing.implements = vec![TypeRef::Class(payable.id), outside.clone()];
    let mut extending = payable.clone();
    extending.implements = vec![outside];
    let mut pay = System::new(Some(b.root.id), "Payer", Position::default());
    pay.kind = SystemKind::Action;
    let dependency = Dependency::new(b.shop.id, pay.id);
    let mut linked = dependency.clone();
    linked.linked = vec![EntityId::System(pay.id)];
    let entities = vec![
        payable.clone().into(),
        cart.clone().into(),
        pay.into(),
        dependency.clone().into(),
    ];
    let p = project(&b, entities);
    let changes = ChangeSet(vec![
        Change::updated(cart, implementing),
        Change::updated(payable, extending),
        Change::updated(dependency, linked),
    ]);
    let lines = describe_changes(&p, &p, &changes, Lang::Fr);
    let all: Vec<_> = (lines.iter())
        .flat_map(|line| &line.details)
        .map(|d| (d.label.as_str(), d.after.as_deref().unwrap_or_default()))
        .collect();
    for expected in [
        ("Implémente", "Boutique / Payable, Clone"),
        ("Étend", "Clone"),
        ("Éléments liés", "Action Boutique / Payer"),
    ] {
        assert!(all.contains(&expected), "{expected:?} {all:?}");
    }
}

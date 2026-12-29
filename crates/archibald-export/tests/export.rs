//! Tests de l'export : projet riche et projet vide, en français et en anglais, plus des cas ciblés.

use archibald_core::*;
use archibald_export::{describe_diagnostic, to_json, to_markdown};
use archibald_i18n::Lang;
use uuid::Uuid;

/// Identifiants fixes : les snapshots JSON doivent être reproductibles.
fn uuid(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn system(
    n: u128,
    parent: Option<SystemId>,
    name: &str,
    x: f32,
    y: f32,
    description: &str,
) -> System {
    System {
        id: SystemId(uuid(n)),
        parent,
        name: name.into(),
        description: description.into(),
        strict_dependencies: false,
        position: Position::new(x, y),
        kind: archibald_core::SystemKind::Standard,
        comment: String::new(),
        links: Vec::new(),
        target: None,
        input: String::new(),
        output: String::new(),
        schedule: String::new(),
        recurrence: String::new(),
        http_method: archibald_core::HttpMethod::Unspecified,
        route: String::new(),
        destination: String::new(),
    }
}

fn class(n: u128, system: SystemId, name: &str, x: f32, y: f32) -> Class {
    Class {
        id: ClassId(uuid(n)),
        system,
        name: name.into(),
        description: String::new(),
        attributes_exhaustive: false,
        methods_exhaustive: false,
        position: Position::new(x, y),
        kind: archibald_core::ClassKind::Class,
        comment: String::new(),
        links: Vec::new(),
        implements: Vec::new(),
    }
}

fn attribute(n: u128, class: ClassId, name: &str, order: i32, spec: TypeSpec) -> Attribute {
    Attribute {
        id: AttributeId(uuid(n)),
        class,
        name: name.into(),
        description: String::new(),
        spec,
        order,
        comment: String::new(),
    }
}

fn spec(ty: TypeRef, passing: Passing) -> TypeSpec {
    TypeSpec { ty, passing }
}

fn external(name: &str) -> TypeRef {
    TypeRef::External(name.into())
}

struct Rich {
    project: Project,
    root: SystemId,
    catalog: SystemId,
    search: SystemId,
    payment: SystemId,
}

/// Projet riche : hiérarchie, métadonnées (dont une obligatoire manquante), dépendances, classes
/// avec types externes, du projet, copie, référence, noms vides et caractères à échapper.
fn rich() -> Rich {
    let root = system(
        1,
        None,
        "Boutique",
        0.0,
        0.0,
        "Plateforme de vente en ligne.",
    );
    let mut catalog = system(
        2,
        Some(root.id),
        "Catalogue",
        0.0,
        0.0,
        "Gère les produits.\nSupporte 2 langues.\n- pas une liste\n# pas un titre",
    );
    catalog.strict_dependencies = true;
    let search = system(
        3,
        Some(catalog.id),
        "Recherche",
        0.0,
        0.0,
        "Trouve un produit.",
    );
    let payment = system(
        4,
        Some(root.id),
        "Paiement",
        100.0,
        0.0,
        "Encaisse les commandes.",
    );
    let blank = system(5, Some(root.id), "", 0.0, 50.0, "");
    let tricky = system(
        6,
        Some(root.id),
        "A|B `x`",
        200.0,
        0.0,
        "Nom piégé : *gras* _sous_ [lien](x)",
    );

    let rust = MetadataOption {
        id: MetadataOptionId(uuid(100)),
        label: "Rust".into(),
    };
    let go = MetadataOption {
        id: MetadataOptionId(uuid(101)),
        label: "Go".into(),
    };
    let language = MetadataField {
        id: MetadataFieldId(uuid(110)),
        owner: root.id,
        name: "Langage".into(),
        description: "Langage d'implémentation".into(),
        kind: MetadataKind::Enumeration(vec![rust.clone(), go]),
        scope: MetadataScope::Descendants,
        required: true,
        order: 0,
    };
    let notes = MetadataField {
        id: MetadataFieldId(uuid(111)),
        owner: root.id,
        name: "Notes".into(),
        description: String::new(),
        kind: MetadataKind::FreeText,
        scope: MetadataScope::Descendants,
        required: false,
        order: 1,
    };
    let team = MetadataField {
        id: MetadataFieldId(uuid(112)),
        owner: catalog.id,
        name: "Équipe".into(),
        description: String::new(),
        kind: MetadataKind::FreeText,
        scope: MetadataScope::Descendants,
        required: true,
        order: 0,
    };
    // Propre à Paiement : ne se transmet pas.
    let contact = MetadataField {
        id: MetadataFieldId(uuid(113)),
        owner: payment.id,
        name: "Contact".into(),
        description: "Qui répond des questions sur ce système.".into(),
        kind: MetadataKind::FreeText,
        scope: MetadataScope::Own,
        required: false,
        order: 0,
    };
    let value = |system, field: &MetadataField, content| {
        Entity::MetadataValue(MetadataValue {
            system,
            field: field.id,
            content,
        })
    };

    let to_payment = Dependency {
        id: DependencyId(uuid(120)),
        from: catalog.id,
        to: payment.id,
        description: "Demande le prix final.".into(),
        linked: Vec::new(),
    };

    let money = class(200, payment.id, "Monnaie", 0.0, 0.0);
    let mut product = class(201, catalog.id, "Produit", 0.0, 0.0);
    product.description = "Un article vendu.".into();
    product.attributes_exhaustive = true;
    let cart = class(202, catalog.id, "Panier", 100.0, 0.0);
    let stock = class(203, search.id, "Stock", 0.0, 0.0);

    let mut price = attribute(
        300,
        product.id,
        "prix",
        1,
        spec(TypeRef::Class(money.id), Passing::Reference),
    );
    price.description = "Prix unitaire.".into();
    let id_attr = attribute(
        301,
        product.id,
        "id",
        0,
        spec(external("String"), Passing::Copy),
    );
    let loose = attribute(302, product.id, "", 2, TypeSpec::default());
    let stock_attr = attribute(
        303,
        cart.id,
        "reste",
        0,
        spec(TypeRef::Class(stock.id), Passing::Unspecified),
    );

    let compute = Method {
        id: MethodId(uuid(400)),
        class: cart.id,
        name: "calculer".into(),
        description: "Total du panier.".into(),
        order: 0,
        comment: String::new(),
    };
    let rate = Parameter {
        id: ParameterId(uuid(401)),
        method: compute.id,
        name: "taux".into(),
        description: "TVA applicable.".into(),
        spec: spec(external("f32"), Passing::Copy),
        order: 1,
        comment: String::new(),
    };
    let items = Parameter {
        id: ParameterId(uuid(402)),
        method: compute.id,
        name: "produit".into(),
        description: String::new(),
        spec: spec(TypeRef::Class(product.id), Passing::Reference),
        order: 0,
        comment: String::new(),
    };
    let result = ReturnValue {
        method: compute.id,
        description: "Montant TTC.".into(),
        spec: spec(TypeRef::Class(money.id), Passing::Unspecified),
        comment: String::new(),
    };

    let mut entities: Vec<Entity> = vec![
        root.clone().into(),
        catalog.clone().into(),
        search.clone().into(),
        payment.clone().into(),
        blank.into(),
        tricky.into(),
        language.clone().into(),
        notes.clone().into(),
        team.into(),
        contact.clone().into(),
        value(payment.id, &contact, MetadataContent::Text("Alice".into())),
        // Catalogue renseigne Langage ; Recherche n'a rien (champs obligatoires manquants).
        value(catalog.id, &language, MetadataContent::Option(rust.id)),
        value(
            catalog.id,
            &notes,
            MetadataContent::Text("Voir\nle wiki".into()),
        ),
        to_payment.into(),
        money.into(),
        product.into(),
        cart.into(),
        stock.into(),
        price.into(),
        id_attr.into(),
        loose.into(),
        stock_attr.into(),
        compute.into(),
        rate.into(),
        items.into(),
        result.into(),
    ];
    // Ordre d'insertion différent : l'export ne doit pas en dépendre.
    entities.reverse();
    let project = Project::from_entities(entities).expect("one root");
    Rich {
        project,
        root: root.id,
        catalog: catalog.id,
        search: search.id,
        payment: payment.id,
    }
}

fn empty() -> Project {
    // Identifiant fixe : le snapshot JSON contient l'id de la racine.
    Project::from_entities([system(1, None, "Vide", 0.0, 0.0, "").into()]).expect("one root")
}

#[test]
fn markdown_rich_fr() {
    let r = rich();
    insta::assert_snapshot!(to_markdown(&r.project, r.root, Lang::Fr));
}

#[test]
fn markdown_rich_en() {
    let r = rich();
    insta::assert_snapshot!(to_markdown(&r.project, r.root, Lang::En));
}

#[test]
fn markdown_scoped_fr() {
    let r = rich();
    insta::assert_snapshot!(to_markdown(&r.project, r.catalog, Lang::Fr));
}

#[test]
fn markdown_empty_fr() {
    let p = empty();
    insta::assert_snapshot!(to_markdown(&p, p.root(), Lang::Fr));
}

#[test]
fn markdown_empty_en() {
    let p = empty();
    insta::assert_snapshot!(to_markdown(&p, p.root(), Lang::En));
}

#[test]
fn json_rich() {
    let r = rich();
    insta::assert_snapshot!(to_json(&r.project, r.root));
}

#[test]
fn json_scoped() {
    let r = rich();
    insta::assert_snapshot!(to_json(&r.project, r.catalog));
}

#[test]
fn json_empty() {
    let p = empty();
    insta::assert_snapshot!(to_json(&p, p.root()));
}

#[test]
fn json_is_valid_versioned_and_language_independent() {
    let r = rich();
    let text = to_json(&r.project, r.root);
    let value: serde_json::Value = serde_json::from_str(&text).expect("valid json");
    assert_eq!(value["format_version"], 2);
    assert_eq!(
        value["system"]["children"].as_array().map(Vec::len),
        Some(4)
    );
    // Même résultat quelle que soit la langue : aucun texte traduit dans le JSON.
    assert!(!text.contains("Sans nom"));
}

#[test]
fn json_references_carry_id_and_path() {
    let r = rich();
    let value: serde_json::Value =
        serde_json::from_str(&to_json(&r.project, r.catalog)).expect("valid json");
    let dep = &value["system"]["dependencies"][0]["to"];
    assert_eq!(dep["id"], r.payment.to_string());
    assert_eq!(dep["path"], serde_json::json!(["Boutique", "Paiement"]));
    assert_eq!(
        value["scope"]["path"],
        serde_json::json!(["Boutique", "Catalogue"])
    );
}

#[test]
fn output_does_not_depend_on_insertion_order() {
    let r = rich();
    let mut entities = r.project.entities();
    entities.reverse();
    let other = Project::from_entities(entities).expect("one root");
    assert_eq!(
        to_markdown(&r.project, r.root, Lang::Fr),
        to_markdown(&other, r.root, Lang::Fr)
    );
    assert_eq!(to_json(&r.project, r.root), to_json(&other, r.root));
}

#[test]
fn systems_are_ordered_by_position_then_name() {
    let root = system(1, None, "P", 0.0, 0.0, "");
    let entities = vec![
        system(2, Some(root.id), "Zeta", 0.0, 0.0, "").into(),
        system(3, Some(root.id), "Alpha", 10.0, 0.0, "").into(),
        system(4, Some(root.id), "Dessous", 0.0, 5.0, "").into(),
        system(5, Some(root.id), "Beta", 0.0, 0.0, "").into(),
        Entity::from(root.clone()),
    ];
    let p = Project::from_entities(entities).expect("root");
    let md = to_markdown(&p, root.id, Lang::En);
    let at = |name: &str| md.find(&format!("## `P / {name}`")).expect(name);
    assert!(at("Beta") < at("Zeta"));
    assert!(at("Zeta") < at("Alpha"));
    assert!(at("Alpha") < at("Dessous"));
}

#[test]
fn missing_required_metadata_is_flagged_only_when_required() {
    let r = rich();
    let md = to_markdown(&r.project, r.search, Lang::En);
    assert!(md.contains("`Langage`: **missing (required)**"), "{md}");
    assert!(md.contains("`Équipe`: **missing (required)**"), "{md}");
    let section = md
        .split("## `Boutique / Catalogue / Recherche`")
        .nth(1)
        .expect("section");
    assert!(
        !section.contains("`Notes`"),
        "optional field must not be listed: {md}"
    );
}

#[test]
fn exhaustive_empty_list_is_stated_but_open_empty_list_is_omitted() {
    let root = system(1, None, "P", 0.0, 0.0, "");
    let mut closed = class(2, root.id, "Fermee", 0.0, 0.0);
    closed.attributes_exhaustive = true;
    let open = class(3, root.id, "Ouverte", 1.0, 0.0);
    let p =
        Project::from_entities([root.clone().into(), closed.into(), open.into()]).expect("root");
    let md = to_markdown(&p, root.id, Lang::En);
    assert!(
        md.contains("**Attributes** (exhaustive list): none"),
        "{md}"
    );
    assert!(!md.contains("**Methods**"), "{md}");
}

#[test]
fn backticks_in_names_stay_inside_code_spans() {
    let r = rich();
    let md = to_markdown(&r.project, r.root, Lang::Fr);
    assert!(md.contains("## `` Boutique / A|B `x` ``"), "{md}");
}

#[test]
fn line_breaks_in_descriptions_cannot_start_markdown_blocks() {
    let r = rich();
    let md = to_markdown(&r.project, r.root, Lang::Fr);
    assert!(md.contains("\n> \\- pas une liste"), "{md}");
    assert!(md.contains("\n> \\# pas un titre"), "{md}");
}

#[test]
fn external_types_are_qualified_by_path() {
    let r = rich();
    let md = to_markdown(&r.project, r.root, Lang::Fr);
    assert!(
        md.contains("`prix: Boutique / Paiement / Monnaie (référence)`"),
        "{md}"
    );
    // Même système : pas de chemin.
    assert!(md.contains("(produit: Produit (référence), "), "{md}");
    assert!(md.contains("`calculer(produit: Produit (référence), taux: f32 (copie)) -> Boutique / Paiement / Monnaie`"), "{md}");
}

#[test]
fn scoped_export_recalls_context_and_externals() {
    let r = rich();
    let md = to_markdown(&r.project, r.catalog, Lang::En);
    assert!(md.contains("## Context"), "{md}");
    assert!(md.contains("`Boutique`"), "{md}");
    assert!(md.contains("`Boutique / Paiement`"), "{md}");
    assert!(
        md.contains("### Class `Boutique / Paiement / Monnaie`"),
        "{md}"
    );
    // Hors périmètre : pas de section pour Paiement.
    assert!(!md.contains("## `Boutique / Paiement`"), "{md}");
    // Le périmètre racine n'a pas de contexte.
    assert!(!to_markdown(&r.project, r.root, Lang::En).contains("## Context"));
}

#[test]
fn unknown_scope_falls_back_to_root() {
    let r = rich();
    let unknown = SystemId(uuid(999_999));
    assert_eq!(
        to_markdown(&r.project, unknown, Lang::Fr),
        to_markdown(&r.project, r.root, Lang::Fr)
    );
    assert_eq!(to_json(&r.project, unknown), to_json(&r.project, r.root));
}

#[test]
fn describe_gives_severity_path_and_message() {
    let r = rich();
    let diagnostic = Diagnostic {
        severity: Severity::Error,
        target: EntityId::System(r.search),
        kind: DiagnosticKind::MissingMetadata {
            field: "Équipe".into(),
        },
    };
    assert_eq!(
        describe_diagnostic(&r.project, &diagnostic, Lang::Fr),
        "[erreur] Boutique / Catalogue / Recherche : métadonnée obligatoire « Équipe » non renseignée"
    );
    assert_eq!(
        describe_diagnostic(&r.project, &diagnostic, Lang::En),
        "[error] Boutique / Catalogue / Recherche: required metadata \"Équipe\" is not filled in"
    );
}

#[test]
fn describe_covers_every_kind_without_leaking_placeholders() {
    let r = rich();
    let kinds = [
        DiagnosticKind::MissingName,
        DiagnosticKind::DuplicateName,
        DiagnosticKind::MissingDescription,
        DiagnosticKind::MissingDependency {
            from: r.search,
            to: r.payment,
        },
        DiagnosticKind::UndescribedDependency,
        DiagnosticKind::DependencyCycle {
            systems: vec![r.catalog, r.payment],
        },
        DiagnosticKind::MissingIo,
        DiagnosticKind::MissingSchedule,
        DiagnosticKind::MissingRoute,
        DiagnosticKind::MissingDestination,
        DiagnosticKind::ExitPointOutsideApplication,
        DiagnosticKind::EmptyEnumeration,
        DiagnosticKind::EntryPointOutsideApplication,
        DiagnosticKind::LinkOutsideProject {
            link: ContextLinkId(uuid(500)),
        },
        DiagnosticKind::LinkToLocalFile {
            link: ContextLinkId(uuid(500)),
        },
        DiagnosticKind::LinkUnsupported {
            link: ContextLinkId(uuid(500)),
        },
    ];
    let targets = [
        EntityId::System(r.catalog),
        EntityId::Class(ClassId(uuid(203))),
        EntityId::Attribute(AttributeId(uuid(300))),
        EntityId::Method(MethodId(uuid(400))),
        EntityId::Parameter(ParameterId(uuid(401))),
        EntityId::ReturnValue(MethodId(uuid(400))),
        EntityId::Dependency(DependencyId(uuid(120))),
        EntityId::MetadataField(MetadataFieldId(uuid(110))),
        EntityId::MetadataValue(r.catalog, MetadataFieldId(uuid(110))),
        EntityId::System(SystemId(uuid(404))),
        EntityId::IoValue(IoValueId(uuid(404))),
    ];
    for lang in Lang::ALL {
        for kind in &kinds {
            for target in targets {
                let d = Diagnostic {
                    severity: Severity::Warning,
                    target,
                    kind: kind.clone(),
                };
                let text = describe_diagnostic(&r.project, &d, lang);
                assert!(!text.contains('{') && !text.contains("export."), "{text}");
                assert!(!text.contains('\n'), "{text}");
            }
        }
    }
    let d = Diagnostic {
        severity: Severity::Info,
        target: EntityId::Attribute(AttributeId(uuid(300))),
        kind: DiagnosticKind::MissingName,
    };
    assert_eq!(
        describe_diagnostic(&r.project, &d, Lang::En),
        "[info] Boutique / Catalogue / Produit / prix: empty name"
    );
}

#[test]
fn system_label_names_the_kind_and_follows_references() {
    let root = system(1, None, "P", 0.0, 0.0, "");
    let mut app = system(2, Some(root.id), "Serveur", 0.0, 0.0, "");
    app.kind = SystemKind::Application;
    let plain = system(3, Some(root.id), "Compta", 0.0, 0.0, "");
    let mut reference = system(4, Some(app.id), "", 0.0, 0.0, "");
    reference.kind = SystemKind::Reference;
    reference.target = Some(plain.id);
    let p = Project::from_entities([
        root.into(),
        app.clone().into(),
        plain.clone().into(),
        reference.clone().into(),
    ])
    .expect("root");
    use archibald_export::system_label;
    assert_eq!(system_label(&p, app.id, Lang::Fr), "Serveur (application)");
    assert_eq!(system_label(&p, plain.id, Lang::Fr), "Compta");
    assert_eq!(system_label(&p, reference.id, Lang::En), "→ P / Compta");
}

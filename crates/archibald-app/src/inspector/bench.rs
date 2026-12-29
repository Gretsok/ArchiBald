//! L'inspecteur seul, sur un projet en mémoire : chaque genre de nœud, au clavier et à la souris,
//! et ses captures en clair et en sombre.

#[path = "../../tests/common/gpu.rs"]
mod gpu;

use super::{InspectedSubject, InspectorView};
use crate::{
    action::Action,
    draft::{self, Drafts, FieldKey},
    motion,
    text_field::{FieldEditing, validate_unfocused_draft},
    types::ClassLabels,
};
use archibald_canvas::theme::{self, Palette};
use archibald_core::{
    Attribute, AttributeId, Class, ClassId, ClassKind, Command, CommandError, ContextLink,
    ContextLinkId, Dependency, DependencyId, Entity, EntityId, HttpMethod, IoDirection, IoValue,
    IoValueId, LinkKind, MetadataField, MetadataFieldId, MetadataKind, MetadataScope, Position,
    Project, System, SystemId, SystemKind, TypeRef, TypeSpec, Workspace,
};
use archibald_i18n::Lang;
use archibald_store::Location;
use egui::accesskit::Role;
use egui_kittest::{
    Harness, SnapshotOptions, SnapshotResult, SnapshotResults,
    kittest::{NodeT, Queryable},
};
use std::collections::HashSet;

struct Bench {
    workspace: Workspace,
    drafts: Drafts,
    focus: Option<FieldKey>,
    expanded: HashSet<EntityId>,
    subject: InspectedSubject,
    errors: Vec<CommandError>,
    revealed: Vec<EntityId>,
}

impl Bench {
    fn project(&self) -> &Project {
        self.workspace.project()
    }

    fn execute(&mut self, command: Command) {
        if let Err(error) = self.workspace.execute(command) {
            self.errors.push(error);
        }
    }

    fn frame(&mut self, ui: &mut egui::Ui) {
        let labels = ClassLabels::new(self.workspace.project(), Lang::Fr);
        let palette = Palette::of(ui.ctx());
        let mut out = Vec::new();
        let project = self.workspace.project();
        let uses = match &self.subject {
            InspectedSubject::Dependency(id) => project
                .dependency(*id)
                .map_or_else(Vec::new, |d| project.uses_behind(d)),
            _ => Vec::new(),
        };
        let mut view = InspectorView {
            project,
            shown: project,
            labels: &labels,
            lang: Lang::Fr,
            palette,
            fields: FieldEditing {
                drafts: &mut self.drafts,
                focus: &mut self.focus,
            },
            expanded: &mut self.expanded,
            uses: &uses,
            out: &mut out,
        };
        view.show(ui, &self.subject.clone());
        for action in out {
            match action {
                Action::Execute(command) => self.execute(command),
                Action::Focus(key) => self.focus = Some(key),
                Action::Reveal(id) => self.revealed.push(id),
                // Comme l'éditeur : le renvoi mène à sa cible, le même chemin que le double-clic.
                Action::GoToTarget(reference) => {
                    let target = self.project().reference_target_or_self(reference);
                    self.revealed.push(EntityId::System(target));
                }
                _ => {}
            }
        }
        validate_unfocused_draft(ui.ctx(), &mut self.drafts);
        for ready in self.drafts.take_validated() {
            let labels = ClassLabels::new(self.workspace.project(), Lang::Fr);
            if let Some(command) =
                draft::command_for_draft(self.workspace.project(), &labels, &ready)
            {
                self.execute(command);
            }
        }
    }
}

/// Projet d'exemple : une boutique avec un nœud de chaque genre.
struct Shop {
    project: Project,
    server: SystemId,
    orders: SystemId,
    pay: SystemId,
    reindex: SystemId,
    endpoint: SystemId,
    /// Appel HTTP, fichier, message, notification.
    exits: [SystemId; 4],
    bank: SystemId,
    reference: SystemId,
    order: ClassId,
    line: ClassId,
    status: ClassId,
}

fn create(workspace: &mut Workspace, entity: impl Into<Entity>) {
    workspace.execute(Command::Create(entity.into())).unwrap();
}

fn system(
    workspace: &mut Workspace,
    parent: SystemId,
    name: &str,
    kind: SystemKind,
    edit: impl FnOnce(&mut System),
) -> SystemId {
    let mut system = System::new(Some(parent), name, Position::default());
    system.kind = kind;
    edit(&mut system);
    let id = system.id;
    create(workspace, system);
    id
}

fn io(workspace: &mut Workspace, owner: SystemId, direction: IoDirection, name: &str, ty: TypeRef) {
    let order = workspace.project().io_values(owner, direction).len() as i32;
    create(
        workspace,
        IoValue {
            id: IoValueId::new(),
            owner,
            direction,
            name: name.into(),
            description: String::new(),
            comment: String::new(),
            spec: TypeSpec {
                ty,
                ..TypeSpec::default()
            },
            order,
        },
    );
}

fn class(workspace: &mut Workspace, system: SystemId, name: &str, kind: ClassKind) -> ClassId {
    let mut class = Class::new(system, name, Position::default());
    class.kind = kind;
    let id = class.id;
    create(workspace, class);
    id
}

fn attribute(workspace: &mut Workspace, class: ClassId, name: &str, ty: TypeRef, comment: &str) {
    let order = workspace.project().attributes_of(class).len() as i32;
    create(
        workspace,
        Attribute {
            id: AttributeId::new(),
            class,
            name: name.into(),
            description: String::new(),
            comment: comment.into(),
            spec: TypeSpec {
                ty,
                ..TypeSpec::default()
            },
            order,
        },
    );
}

fn shop() -> Shop {
    let mut w = Workspace::new(Project::new("Boutique"));
    let root = w.project().root();
    let server = system(
        &mut w,
        root,
        "Serveur boutique",
        SystemKind::Application,
        |s| {
            s.description = "Tout ce qui tourne côté serveur".into();
        },
    );
    let orders = system(&mut w, server, "Commandes", SystemKind::Standard, |s| {
        s.description = "Reçoit et suit les commandes".into();
        s.comment = "Le module le plus ancien : prudence avec les remises.".into();
        s.links = vec![
            ContextLink {
                id: ContextLinkId::new(),
                kind: LinkKind::Url,
                target: "https://wiki.exemple.fr/commandes".into(),
                label: "Wiki des commandes".into(),
            },
            ContextLink {
                id: ContextLinkId::new(),
                kind: LinkKind::LocalPath,
                target: "docs/commandes.md".into(),
                label: String::new(),
            },
        ];
    });
    let order = class(&mut w, orders, "Commande", ClassKind::Class);
    let line = class(&mut w, orders, "Ligne", ClassKind::Struct);
    let status = class(&mut w, orders, "Statut", ClassKind::Enumeration);
    attribute(
        &mut w,
        order,
        "lignes",
        TypeRef::List(Box::new(TypeRef::Class(line))),
        "",
    );
    attribute(
        &mut w,
        line,
        "quantité",
        TypeRef::External("u32".into()),
        "Jamais nulle",
    );
    attribute(&mut w, status, "EnAttente", TypeRef::Unspecified, "");
    attribute(
        &mut w,
        status,
        "Expédiée",
        TypeRef::External("Colis".into()),
        "",
    );
    let pay = system(
        &mut w,
        orders,
        "Payer la commande",
        SystemKind::Action,
        |s| {
            s.description = "Encaisse le montant d'une commande validée".into();
            s.input = "La commande validée et le moyen de paiement".into();
            s.output = "Le reçu, ou le motif du refus".into();
        },
    );
    io(
        &mut w,
        pay,
        IoDirection::Input,
        "commande",
        TypeRef::Class(order),
    );
    io(
        &mut w,
        pay,
        IoDirection::Output,
        "reçus",
        TypeRef::Map(
            Box::new(TypeRef::External("String".into())),
            Box::new(TypeRef::List(Box::new(TypeRef::Class(line)))),
        ),
    );
    let reindex = system(
        &mut w,
        server,
        "Réindexer le catalogue",
        SystemKind::Task,
        |s| {
            s.schedule = "chaque nuit à 3 h".into();
            s.recurrence = "toutes les 24 h".into();
        },
    );
    let endpoint = system(
        &mut w,
        server,
        "Passer une commande",
        SystemKind::HttpEndpoint,
        |s| {
            s.http_method = HttpMethod::Post;
            s.route = "/commandes".into();
        },
    );
    let call = system(
        &mut w,
        server,
        "Débiter la carte",
        SystemKind::HttpCall,
        |s| {
            s.http_method = HttpMethod::Post;
            s.route = "https://api.paiement.exemple/debits".into();
            s.output = "Payé, ou refusé".into();
        },
    );
    let sent = TypeRef::External("Montant".into());
    io(&mut w, call, IoDirection::Input, "montant", sent);
    let receipt = TypeRef::External("Recu".into());
    io(&mut w, call, IoDirection::Output, "reçu", receipt);
    let file = system(
        &mut w,
        server,
        "Écrire la facture",
        SystemKind::File,
        |s| {
            s.destination = "factures/{mois}.pdf".into();
            s.input = "La facture mise en page".into();
        },
    );
    let message = system(
        &mut w,
        server,
        "Annoncer le paiement",
        SystemKind::Message,
        |s| s.destination = "commandes.payees".into(),
    );
    let notification = system(
        &mut w,
        server,
        "Confirmer la commande",
        SystemKind::Notification,
        |s| s.destination = "e-mail au client".into(),
    );
    let bank = system(&mut w, root, "Banque", SystemKind::External, |_| {});
    let office = system(&mut w, root, "Back-office", SystemKind::Standard, |_| {});
    let reference = system(&mut w, office, "", SystemKind::Reference, |s| {
        s.target = Some(orders);
    });
    Shop {
        project: w.project().clone(),
        server,
        orders,
        pay,
        reindex,
        endpoint,
        exits: [call, file, message, notification],
        bank,
        reference,
        order,
        line,
        status,
    }
}

/// L'inspecteur en clair, sur le projet d'exemple.
fn inspect(shop: &Shop, subject: InspectedSubject) -> Harness<'static, Bench> {
    bench(shop.project.clone(), subject, false)
}

fn click(h: &mut Harness<'_, Bench>, label: &str) {
    h.get_by_label(label).click();
    h.run();
}

fn click_role(h: &mut Harness<'_, Bench>, role: Role, label: &str) {
    h.get_by_role_and_label(role, label).click();
    h.run();
}

/// Même tolérance que les écrans complets (`tests/common`) : le lissage d'un glyphe varie de
/// quelques pixels d'un système à l'autre.
fn snapshot(h: &mut Harness<'_, Bench>, name: &str) -> SnapshotResult {
    let options = SnapshotOptions::new().threshold(1.5).max_failed_pixels(16);
    h.try_snapshot_options(name, &options)
}

fn bench(project: Project, subject: InspectedSubject, dark: bool) -> Harness<'static, Bench> {
    let state = Bench {
        workspace: Workspace::new(project),
        drafts: Drafts::default(),
        focus: None,
        expanded: HashSet::new(),
        subject,
        errors: Vec::new(),
        revealed: Vec::new(),
    };
    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    let mut harness = Harness::builder()
        .with_size([380.0, 1500.0])
        .with_theme(theme)
        .with_step_dt(0.01)
        .with_max_steps(400)
        .renderer(gpu::renderer())
        .with_context_setup(|ctx| {
            theme::install_theme(ctx);
            crate::widgets::install_menu_style(ctx);
            motion::set_animations_enabled(ctx, false);
            super::set_project_location(
                ctx,
                &Location::Sqlite(std::path::PathBuf::from("projets").join("Boutique.archibald")),
            );
        })
        .build_ui_state(
            |ui, bench: &mut Bench| {
                egui::Frame::new()
                    .fill(Palette::of(ui.ctx()).panel)
                    .show(ui, |ui| bench.frame(ui));
            },
            state,
        );
    harness.run();
    harness
}

fn count_named(h: &Harness<'_, Bench>, role: Role, name: &str) -> usize {
    h.query_all_by(|n| n.role() == role && n.label().as_deref() == Some(name))
        .count()
}

#[test]
fn every_kind_has_its_own_fields() {
    let shop = shop();
    let h = inspect(&shop, InspectedSubject::System(shop.endpoint));
    assert!(h.query_by_label("Méthode HTTP").is_some());
    assert!(h.query_by_label_contains("Route").is_some());
    assert!(h.query_by_label("Quand").is_none());

    let h = inspect(&shop, InspectedSubject::System(shop.reindex));
    assert!(h.query_by_label("Quand").is_some());
    assert!(h.query_by_label("Répétition").is_some());

    let h = inspect(&shop, InspectedSubject::System(shop.pay));
    assert_eq!(
        count_named(&h, Role::MultilineTextInput, "Entrée en langage naturel"),
        1
    );
    assert_eq!(
        count_named(&h, Role::MultilineTextInput, "Sortie en langage naturel"),
        1
    );
    assert_eq!(count_named(&h, Role::TextInput, "Nom de commande"), 1);
    assert_eq!(count_named(&h, Role::TextInput, "Type de reçus"), 1);

    let h = inspect(&shop, InspectedSubject::System(shop.reference));
    assert!(h.query_by_label_contains("Aller à la cible").is_some());
    assert!(
        h.query_by_label("Responsabilité").is_none(),
        "a reference has no description"
    );
}

#[test]
fn exit_points_name_what_leaves_and_where_it_goes() {
    let shop = shop();
    let [call, file, message, notification] = shop.exits;
    let h = inspect(&shop, InspectedSubject::System(call));
    assert_eq!(count_named(&h, Role::ComboBox, "Méthode HTTP"), 1);
    assert_eq!(count_named(&h, Role::TextInput, "Adresse"), 1);
    assert_eq!(count_named(&h, Role::TextInput, "Route"), 0);
    for title in ["→ Ce qui est envoyé", "← Réponse"] {
        assert_eq!(count_named(&h, Role::Heading, title), 1, "{title}");
    }
    assert_eq!(
        count_named(&h, Role::MultilineTextInput, "Réponse en langage naturel"),
        1
    );

    for (id, label) in [
        (file, "Chemin ou nom"),
        (message, "Canal"),
        (notification, "Moyen et destinataire"),
    ] {
        let h = inspect(&shop, InspectedSubject::System(id));
        assert_eq!(count_named(&h, Role::TextInput, label), 1, "{label}");
        assert_eq!(count_named(&h, Role::Heading, "→ Contenu"), 1, "{label}");
        assert!(h.query_by_label("Méthode HTTP").is_none(), "{label}");
        let headings = h.query_all_by(|n| {
            n.role() == Role::Heading && n.label().is_some_and(|l| l.starts_with('←'))
        });
        assert_eq!(headings.count(), 0, "{label}: nothing comes back");
    }
}

#[test]
fn a_destination_is_typed_and_written() {
    let mut shop = shop();
    let mut w = Workspace::new(shop.project.clone());
    let file = system(&mut w, shop.server, "Exporter", SystemKind::File, |_| {});
    shop.project = w.project().clone();
    let mut h = inspect(&shop, InspectedSubject::System(file));
    click_role(&mut h, Role::TextInput, "Chemin ou nom");
    h.get_by_role_and_label(Role::TextInput, "Chemin ou nom")
        .type_text("exports/{jour}.csv");
    // Sans valider : ouvrir le choix du genre suffit, la saisie n'est ni perdue ni gardée à part.
    click(&mut h, "Genre");
    click_role(&mut h, Role::RadioButton, "Message");
    let system = h.state().project().system(file).unwrap().clone();
    assert_eq!(system.kind, SystemKind::Message, "nothing to lose");
    assert_eq!(system.destination, "exports/{jour}.csv");
    assert!(!h.state().drafts.has_unwritten_text());
    assert!(h.state().errors.is_empty(), "{:?}", h.state().errors);
    assert_eq!(count_named(&h, Role::TextInput, "Canal"), 1);
}

#[test]
fn leaving_an_http_call_announces_the_answer_and_the_address() {
    let shop = shop();
    let [call, ..] = shop.exits;
    let mut h = inspect(&shop, InspectedSubject::System(call));
    click(&mut h, "Genre");
    click_role(&mut h, Role::RadioButton, "Fichier");
    let kind = |h: &Harness<'_, Bench>| h.state().project().system(call).unwrap().kind;
    assert_eq!(kind(&h), SystemKind::HttpCall, "asks first");
    assert!(
        h.query_by_label_contains("la réponse, la méthode et l'adresse")
            .is_some()
    );
    click(&mut h, "Changer le genre");
    assert_eq!(kind(&h), SystemKind::File);
    let project = h.state().project();
    assert!(project.io_values(call, IoDirection::Output).is_empty());
    assert_eq!(project.io_values(call, IoDirection::Input).len(), 1);
}

#[test]
fn every_kind_is_offered_by_family_and_reached_with_the_keyboard() {
    let mut shop = shop();
    let mut w = Workspace::new(shop.project.clone());
    let draft = system(
        &mut w,
        shop.server,
        "Prévenir",
        SystemKind::Standard,
        |_| {},
    );
    shop.project = w.project().clone();
    let mut h = inspect(&shop, InspectedSubject::System(draft));
    h.get_by_label("Genre").focus();
    h.run();
    h.key_press(egui::Key::Space);
    h.run();
    let offered: Vec<_> = h
        .query_all_by(|n| n.role() == Role::RadioButton)
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert_eq!(
        offered,
        [
            "Système",
            "Application",
            "Système externe",
            "Action",
            "Renvoi",
            "Tâche",
            "Endpoint HTTP",
            "Appel HTTP",
            "Fichier",
            "Message",
            "Notification",
        ]
    );
    for family in ["Points d'entrée", "Points de sortie"] {
        assert!(h.query_by_label(family).is_some(), "{family}");
    }
    h.get_by_role_and_label(Role::RadioButton, "Endpoint HTTP")
        .focus();
    h.run();
    for _ in 0..4 {
        h.key_press(egui::Key::ArrowDown);
        h.run();
    }
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(
        h.state().project().system(draft).unwrap().kind,
        SystemKind::Notification
    );
}

#[test]
fn comments_and_links_are_on_every_node_and_member() {
    let shop = shop();
    for subject in [
        InspectedSubject::System(shop.orders),
        InspectedSubject::System(shop.bank),
        InspectedSubject::System(shop.reference),
        InspectedSubject::Class(shop.order),
        InspectedSubject::Class(shop.status),
        InspectedSubject::Open(shop.project.root()),
    ] {
        let h = inspect(&shop, subject.clone());
        let comments = h
            .query_all_by(|n| {
                n.role() == Role::MultilineTextInput
                    && n.label().is_some_and(|l| l.starts_with("Commentaire de "))
            })
            .count();
        assert_eq!(comments, 1, "{subject:?}");
        assert!(h.query_by_label("Lien web").is_some(), "{subject:?}");
    }
    // Un membre déplié a son commentaire, nommé d'après lui.
    let mut h = inspect(&shop, InspectedSubject::Class(shop.line));
    click(&mut h, "Déplier quantité");
    assert_eq!(
        count_named(&h, Role::MultilineTextInput, "Commentaire de quantité"),
        1
    );
}

#[test]
fn a_comment_is_typed_and_written_by_a_command() {
    let shop = shop();
    let mut h = inspect(&shop, InspectedSubject::Class(shop.order));
    click(&mut h, "Commentaire de Commande");
    h.get_by_label("Commentaire de Commande")
        .type_text("Toujours en euros");
    h.key_press(egui::Key::Enter);
    h.run();
    let class = h.state().project().class(shop.order).unwrap().clone();
    assert_eq!(class.comment, "Toujours en euros");
    assert!(h.state().workspace.can_undo());
}

#[test]
fn a_kind_change_that_erases_asks_first() {
    let shop = shop();
    let mut h = inspect(&shop, InspectedSubject::System(shop.reindex));
    click(&mut h, "Genre");
    click(&mut h, "Action");
    assert_eq!(
        h.state().project().system(shop.reindex).unwrap().kind,
        SystemKind::Task,
        "nothing changes before confirming"
    );
    assert!(
        h.query_by_label_contains("le moment et la répétition")
            .is_some()
    );
    click(&mut h, "Changer le genre");
    let system = h.state().project().system(shop.reindex).unwrap().clone();
    assert_eq!(system.kind, SystemKind::Action);
    assert!(system.schedule.is_empty());
}

#[test]
fn only_allowed_kinds_are_offered() {
    let shop = shop();
    let mut h = inspect(&shop, InspectedSubject::System(shop.orders));
    click(&mut h, "Genre");
    for refused in ["Tâche", "Endpoint HTTP", "Renvoi"] {
        assert_eq!(count_named(&h, Role::RadioButton, refused), 0, "{refused}");
    }
    assert_eq!(count_named(&h, Role::RadioButton, "Application"), 1);
}

#[test]
fn a_system_becomes_a_reference_once_its_target_is_chosen() {
    let mut shop = shop();
    let mut w = Workspace::new(shop.project.clone());
    let office = w.project().system(shop.reference).unwrap().parent.unwrap();
    let draft = system(&mut w, office, "Paiement", SystemKind::Standard, |_| {});
    shop.project = w.project().clone();
    let mut h = inspect(&shop, InspectedSubject::System(draft));
    click(&mut h, "Genre");
    click(&mut h, "Renvoi");
    assert_eq!(
        h.state().project().system(draft).unwrap().kind,
        SystemKind::Standard
    );
    click(&mut h, "Filtrer les systèmes");
    h.get_by_label("Filtrer les systèmes").type_text("Payer");
    h.run();
    h.get_by_label_contains("Payer la commande").click();
    h.run();
    let system = h.state().project().system(draft).unwrap().clone();
    assert_eq!(system.kind, SystemKind::Reference);
    assert_eq!(system.target, Some(shop.pay));
    assert!(h.state().errors.is_empty(), "{:?}", h.state().errors);
}

#[test]
fn go_to_target_reveals_it() {
    let shop = shop();
    let mut h = inspect(&shop, InspectedSubject::System(shop.reference));
    click(&mut h, "Aller à la cible");
    assert_eq!(h.state().revealed, [EntityId::System(shop.orders)]);
}

#[test]
fn typed_inputs_are_added_with_collections() {
    let shop = shop();
    let mut h = inspect(&shop, InspectedSubject::System(shop.pay));
    click(&mut h, "Ajouter une valeur d'entrée");
    h.get_by_label("Ajouter une valeur d'entrée")
        .type_text("lignes: List<Ligne>");
    h.key_press(egui::Key::Enter);
    h.run();
    let project = h.state().project();
    let inputs = project.io_values(shop.pay, IoDirection::Input);
    assert_eq!(inputs.len(), 2);
    assert_eq!(inputs[1].name, "lignes");
    assert_eq!(
        inputs[1].spec.ty,
        TypeRef::List(Box::new(TypeRef::Class(shop.line)))
    );
}

#[test]
fn a_class_in_a_collection_adds_the_dependency() {
    let shop = shop();
    let mut h = inspect(&shop, InspectedSubject::System(shop.bank));
    let mut w = Workspace::new(h.state().project().clone());
    let refund = system(&mut w, shop.bank, "Rembourser", SystemKind::Action, |_| {});
    h.state_mut().workspace = w;
    h.state_mut().subject = InspectedSubject::System(refund);
    h.run();
    click(&mut h, "Ajouter une valeur de sortie");
    h.get_by_label("Ajouter une valeur de sortie")
        .type_text("lignes: Map<String, List<Ligne>>");
    h.key_press(egui::Key::Enter);
    h.run();
    let project = h.state().project();
    assert!(project.can_use_types_of(refund, shop.orders));
    assert!(
        project
            .dependencies()
            .any(|d| d.from == refund && d.to == shop.orders)
    );
}

#[test]
fn context_links_are_added_and_local_paths_only_in_sqlite() {
    let shop = shop();
    let mut h = inspect(&shop, InspectedSubject::Class(shop.order));
    assert!(h.query_by_label("Chemin local").is_some());
    click(&mut h, "Lien web");
    h.get_by_label("Nouveau lien web")
        .type_text("https://exemple.fr/doc");
    h.key_press(egui::Key::Enter);
    h.run();
    let links = h.state().project().class(shop.order).unwrap().links.clone();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].target, "https://exemple.fr/doc");

    let h = inspect(&shop, InspectedSubject::Class(shop.order));
    let config = archibald_store::PostgresConfig {
        host: "h".into(),
        port: 5432,
        database: "d".into(),
        user: "u".into(),
        password: String::new(),
        tls: false,
    };
    super::set_project_location(&h.ctx, &Location::Postgres(config));
    let mut h = h;
    h.run();
    assert!(h.query_by_label("Chemin local").is_none());
}

#[test]
fn variants_of_an_enumeration_have_their_own_words() {
    let shop = shop();
    let h = inspect(&shop, InspectedSubject::Class(shop.status));
    assert!(h.query_by_label("Variantes").is_some());
    assert_eq!(
        count_named(&h, Role::TextInput, "Donnée associée de Expédiée"),
        1
    );
    assert!(h.query_by_label("Méthodes").is_none(), "no behaviour");
}

/// La boutique, avec une interface qu'implémente une commande, et la dépendance d'un second système
/// qui s'en sert.
struct Contracts {
    project: Project,
    order: ClassId,
    line: ClassId,
    payable: ClassId,
    dependency: DependencyId,
    pay: SystemId,
    bill: SystemId,
}

fn contracts() -> Contracts {
    let shop = shop();
    let mut w = Workspace::new(shop.project);
    let payments = system(
        &mut w,
        shop.server,
        "Paiements",
        SystemKind::Standard,
        |_| {},
    );
    let payable = class(&mut w, payments, "Payable", ClassKind::Interface);
    let bill = system(&mut w, payments, "Facturer", SystemKind::Action, |_| {});
    let mut dependency = Dependency::new(shop.orders, payments);
    dependency.description = "Se fait payer".into();
    let id = dependency.id;
    create(&mut w, dependency);
    let mut order = w.project().class(shop.order).unwrap().clone();
    order.implements = vec![
        TypeRef::Class(payable),
        TypeRef::External("Serializable".into()),
    ];
    w.execute(Command::Update(order.into())).unwrap();
    io(
        &mut w,
        shop.pay,
        IoDirection::Input,
        "à payer",
        TypeRef::Class(payable),
    );
    Contracts {
        project: w.project().clone(),
        order: shop.order,
        line: shop.line,
        payable,
        dependency: id,
        pay: shop.pay,
        bill,
    }
}

#[test]
fn what_a_class_implements_is_chosen_from_the_keyboard() {
    let c = contracts();
    let mut h = bench(c.project, InspectedSubject::Class(c.line), false);
    let add = "Ajouter une interface ou un trait";
    h.get_by_label(add).focus();
    h.run();
    h.get_by_label(add).type_text("pay");
    h.run();
    h.key_press(egui::Key::ArrowDown);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    let implements = |h: &Harness<'_, Bench>| {
        let class = h.state().project().class(c.line).unwrap();
        class.implements.clone()
    };
    assert_eq!(implements(&h), [TypeRef::Class(c.payable)]);
    click(&mut h, "Payable");
    assert_eq!(h.state().revealed, [EntityId::Class(c.payable)]);
    click(&mut h, "Retirer Payable");
    assert!(implements(&h).is_empty());
    assert!(h.state().errors.is_empty());
}

#[test]
fn an_interface_shows_who_implements_it() {
    let c = contracts();
    let mut h = bench(c.project, InspectedSubject::Class(c.payable), false);
    assert_eq!(count_named(&h, Role::Heading, "Étend"), 1);
    assert_eq!(count_named(&h, Role::Heading, "Méthodes"), 1);
    click(&mut h, "Commande");
    assert_eq!(h.state().revealed, [EntityId::Class(c.order)]);
}

#[test]
fn a_dependency_shows_what_it_is_about() {
    let c = contracts();
    let mut workspace = Workspace::new(c.project);
    let mut dependency = workspace
        .project()
        .dependency(c.dependency)
        .unwrap()
        .clone();
    let linked = EntityId::System(c.bill);
    dependency.linked.push(linked);
    workspace
        .execute(Command::Update(dependency.into()))
        .unwrap();
    let project = workspace.project().clone();
    let mut h = bench(project, InspectedSubject::Dependency(c.dependency), false);
    // Trouvés dans le projet : l'action qui reçoit l'interface, et la classe qui l'implémente.
    click(&mut h, "Payer la commande → Payable");
    click(&mut h, "Commande → Payable");
    click(&mut h, "Facturer");
    let revealed = &h.state().revealed;
    assert_eq!(revealed.len(), 3);
    assert_eq!(revealed[1..], [EntityId::Class(c.order), linked]);
    click(&mut h, "Ne plus relier Facturer");
    let dependency = h.state().project().dependency(c.dependency).unwrap();
    assert!(dependency.linked.is_empty());
    // Ce qui est trouvé se relie d'un clic, une fois ; une classe entière ne se relie pas.
    click(&mut h, "Relier Payer la commande");
    let dependency = h.state().project().dependency(c.dependency).unwrap();
    assert_eq!(dependency.linked, [EntityId::System(c.pay)]);
    assert!(h.query_by_label("Relier Payer la commande").is_none());
    assert!(h.query_by_label("Relier Commande").is_none());
}

#[test]
fn snapshots_of_contracts_and_dependencies() {
    let mut c = contracts();
    let mut w = Workspace::new(c.project);
    let mut dependency = w.project().dependency(c.dependency).unwrap().clone();
    dependency.linked.push(EntityId::System(c.bill));
    w.execute(Command::Update(dependency.into())).unwrap();
    c.project = w.project().clone();
    let mut shots = SnapshotResults::new();
    for (name, subject) in [
        ("implements", InspectedSubject::Class(c.order)),
        ("interface", InspectedSubject::Class(c.payable)),
        ("dependency", InspectedSubject::Dependency(c.dependency)),
    ] {
        for (dark, theme) in [(false, "light"), (true, "dark")] {
            let mut h = bench(c.project.clone(), subject.clone(), dark);
            h.run();
            shots.add(snapshot(&mut h, &format!("inspector_{name}_fr_{theme}")));
        }
    }
}

/// Une liste fermée montre le choix en cours, y compris dans une ligne dépliée, que les captures ne
/// montrent pas.
#[test]
fn closed_lists_show_the_current_choice() {
    let mut shop = shop();
    let mut h = inspect(&shop, InspectedSubject::Class(shop.line));
    click(&mut h, "Déplier quantité");
    let value = |h: &Harness<'_, Bench>, name| {
        let list = h.get_by_role_and_label(Role::ComboBox, name);
        list.accesskit_node().value()
    };
    let shown = value(&h, "Passage de quantité");
    assert_eq!(
        shown.as_deref(),
        Some(Lang::Fr.tr("inspector.passing_none"))
    );

    let mut w = Workspace::new(shop.project.clone());
    let field = MetadataField {
        id: MetadataFieldId::new(),
        owner: shop.server,
        name: "Équipe".into(),
        description: String::new(),
        kind: MetadataKind::FreeText,
        scope: MetadataScope::Descendants,
        required: false,
        order: 0,
    };
    create(&mut w, field);
    shop.project = w.project().clone();
    let mut h = inspect(&shop, InspectedSubject::System(shop.server));
    click(&mut h, "Déplier Équipe");
    let lists = h.query_all_by(|n| n.role() == Role::ComboBox);
    let shown: Vec<_> = lists.filter_map(|n| n.accesskit_node().value()).collect();
    assert!(
        shown
            .iter()
            .any(|v| v == Lang::Fr.tr("inspector.free_text")),
        "{shown:?}"
    );
}

#[test]
fn snapshots_of_every_kind() {
    let shop = shop();
    let mut shots = SnapshotResults::new();
    let subjects = [
        ("application", InspectedSubject::System(shop.server)),
        ("system", InspectedSubject::System(shop.orders)),
        ("external", InspectedSubject::System(shop.bank)),
        ("action", InspectedSubject::System(shop.pay)),
        ("task", InspectedSubject::System(shop.reindex)),
        ("endpoint", InspectedSubject::System(shop.endpoint)),
        ("http_call", InspectedSubject::System(shop.exits[0])),
        ("file", InspectedSubject::System(shop.exits[1])),
        ("message", InspectedSubject::System(shop.exits[2])),
        ("notification", InspectedSubject::System(shop.exits[3])),
        ("reference", InspectedSubject::System(shop.reference)),
        ("class", InspectedSubject::Class(shop.order)),
        ("struct", InspectedSubject::Class(shop.line)),
        ("enumeration", InspectedSubject::Class(shop.status)),
    ];
    for (name, subject) in subjects {
        for (dark, theme) in [(false, "light"), (true, "dark")] {
            let mut h = bench(shop.project.clone(), subject.clone(), dark);
            h.run();
            shots.add(snapshot(&mut h, &format!("inspector_{name}_fr_{theme}")));
        }
    }
}

/// Ce que l'inspecteur ouvre quand on clique un lien dont le libellé est « Doc ».
fn opened_by_a_click_on(target: &str) -> (Harness<'static, Bench>, Vec<String>) {
    let shop = shop();
    let mut system = shop.project.system(shop.orders).unwrap().clone();
    system.links = vec![ContextLink {
        id: ContextLinkId::new(),
        kind: LinkKind::Url,
        target: target.into(),
        label: "Doc".into(),
    }];
    let mut workspace = Workspace::new(shop.project);
    workspace.execute(Command::Update(system.into())).unwrap();
    let project = workspace.project().clone();
    let mut h = bench(project, InspectedSubject::System(shop.orders), false);
    h.get_by_label("Ouvrir le lien web Doc").click();
    h.step();
    let commands = &h.output().platform_output.commands;
    let opened = commands.iter().filter_map(|c| match c {
        egui::OutputCommand::OpenUrl(open) => Some(open.url.clone()),
        _ => None,
    });
    let opened = opened.collect();
    (h, opened)
}

#[test]
fn a_file_link_opens_with_a_warning() {
    let (h, opened) = opened_by_a_click_on("file:///C:/outil.exe");
    assert_eq!(opened, ["file:///C:/outil.exe"]);
    assert!(
        h.query_by_label_contains("Ouvre un fichier de votre machine")
            .is_some()
    );
}

#[test]
fn a_link_that_could_start_a_program_never_opens() {
    let (h, opened) = opened_by_a_click_on("ms-msdt:/id");
    assert!(opened.is_empty(), "{opened:?}");
    assert!(h.query_by_label_contains("ArchiBald n'ouvre que").is_some());
}

#[test]
fn snapshots_of_the_choice_of_a_kind() {
    let shop = shop();
    let mut shots = SnapshotResults::new();
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        let mut h = bench(
            shop.project.clone(),
            InspectedSubject::System(shop.exits[0]),
            dark,
        );
        click(&mut h, "Genre");
        h.remove_cursor();
        h.run();
        shots.add(snapshot(&mut h, &format!("inspector_kinds_fr_{theme}")));
        // Le clic n'atteint la dernière ligne que si la liste la montre sans défiler. Puis ce que
        // le changement efface, dit avec les mots du genre quitté.
        click_role(&mut h, Role::RadioButton, "Notification");
        h.remove_cursor();
        h.run();
        shots.add(snapshot(&mut h, &format!("inspector_losses_fr_{theme}")));
    }
}

#[test]
fn a_context_link_opens_and_is_edited_in_place() {
    let shop = shop();
    let mut h = inspect(&shop, InspectedSubject::System(shop.orders));
    h.get_by_label("Ouvrir le lien web Wiki des commandes")
        .click();
    h.step();
    let opened: Vec<_> = h
        .output()
        .platform_output
        .commands
        .iter()
        .filter_map(|c| match c {
            egui::OutputCommand::OpenUrl(open) => Some(open.url.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(opened, ["https://wiki.exemple.fr/commandes"]);
    h.run();
    click(&mut h, "Déplier Wiki des commandes");
    assert_eq!(
        count_named(&h, Role::TextInput, "Cible du lien Wiki des commandes"),
        1
    );
    let label = "Libellé du lien Wiki des commandes";
    click(&mut h, label);
    h.get_by_label(label).type_text(" (v2)");
    h.key_press(egui::Key::Enter);
    h.run();
    let links = &h.state().project().system(shop.orders).unwrap().links;
    assert_eq!(links[0].label, "Wiki des commandes (v2)");
}

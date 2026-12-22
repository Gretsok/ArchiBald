//! Points d'entrée, renvois et rafraîchissement : fenêtres, clavier et navigation.

mod common;

use archibald_app::{action::Action, settings::ThemeChoice};
use archibald_canvas::NewNode;
use archibald_core::{Command, Entity, HttpMethod, NodeId, Position, System, SystemId, SystemKind};
use archibald_i18n::Lang;
use common::{App, Options, ai};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{
    SnapshotResults,
    kittest::{NodeT, Queryable},
};

const CTRL_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);

fn options(lang: Lang, theme: ThemeChoice) -> Options {
    Options {
        lang,
        theme,
        ..Options::default()
    }
}

/// Exécute dans le projet ouvert, comme le ferait l'interface.
fn create(
    app: &mut App,
    parent: SystemId,
    name: &str,
    shape: impl FnOnce(&mut System),
) -> SystemId {
    let mut system = System::new(Some(parent), name, Position::new(0.0, 260.0));
    shape(&mut system);
    let id = system.id;
    let editor = app.harness.state_mut().editor_mut().unwrap();
    editor
        .session
        .execute(Command::Create(Entity::System(system)))
        .unwrap();
    app.settle();
    id
}

/// La boutique, avec une application qui offre un endpoint et une tâche, et une tâche orpheline.
fn with_entry_points(options: Options) -> (App, SystemId) {
    let mut app = App::shop(options);
    let root = app.project().root();
    let orders = ai::system(app.project(), "Commandes").id;
    let server = create(&mut app, root, "Serveur boutique", |s| {
        s.kind = SystemKind::Application;
        s.position = Position::new(640.0, 420.0);
    });
    let api = create(&mut app, server, "API", |_| {});
    let pass = create(&mut app, api, "Passer une commande", |s| {
        s.kind = SystemKind::HttpEndpoint;
        s.http_method = HttpMethod::Post;
        s.route = "/commandes".into();
    });
    create(&mut app, server, "Réindexer le catalogue", |s| {
        s.kind = SystemKind::Task;
        s.schedule = "chaque nuit à 3 h".into();
    });
    create(&mut app, orders, "Relancer les paniers", |s| {
        s.kind = SystemKind::Task;
        s.recurrence = "toutes les heures".into();
    });
    (app, pass)
}

fn tree_items(app: &App) -> Vec<String> {
    app.harness
        .query_all_by(|n| n.role() == Role::TreeItem)
        .filter_map(|n| n.accesskit_node().label())
        .collect()
}

#[test]
fn the_entry_points_window_lists_and_leads_to_them() {
    let mut shots = SnapshotResults::new();
    let (mut app, pass) = with_entry_points(options(Lang::Fr, ThemeChoice::Light));
    app.shortcut(CTRL_SHIFT, Key::E);
    let items = tree_items(&app);
    assert_eq!(
        items,
        [
            "Application Serveur boutique",
            "Système API",
            "Endpoint HTTP POST /commandes, Passer une commande",
            "Tâche Réindexer le catalogue, chaque nuit à 3 h",
            "Hors application",
            "Système Commandes",
            "Tâche Relancer les paniers, toutes les heures",
        ]
    );
    assert!(app.harness.query_by_role(Role::Tree).is_some());
    app.snapshot(&mut shots, "entry_points_fr_light");

    // Le filtre ne garde que ce qui répond, ses groupes compris ; Entrée y va.
    app.field("Filtrer les points d'entrée").type_text("post");
    app.settle();
    assert_eq!(tree_items(&app).len(), 3);
    app.snapshot(&mut shots, "entry_points_fr_filtered");
    app.key(Key::Enter);
    let editor = app.harness.state().editor().unwrap();
    assert!(!editor.has_dialog());
    let api = ai::system(app.project(), "API").id;
    assert_eq!(editor.graph, api);
    assert!(
        editor
            .canvas
            .selection
            .nodes
            .contains(&NodeId::System(pass))
    );
}

#[test]
fn the_entry_points_tree_folds_with_the_arrows() {
    let (mut app, _) = with_entry_points(options(Lang::Fr, ThemeChoice::Light));
    app.click("Points d'entrée (Ctrl+Maj+E)");
    // Première ligne active : le premier point d'entrée. Remonter jusqu'à l'application, la
    // replier, puis descendre jusqu'au point d'entrée hors application.
    app.key(Key::ArrowLeft);
    app.key(Key::ArrowLeft);
    app.key(Key::ArrowLeft);
    app.key(Key::ArrowLeft);
    let items = tree_items(&app);
    assert_eq!(items.len(), 4, "{items:?}");
    app.key(Key::ArrowDown);
    app.key(Key::ArrowDown);
    app.key(Key::ArrowDown);
    app.key(Key::Enter);
    let editor = app.harness.state().editor().unwrap();
    let orders = ai::system(app.project(), "Commandes").id;
    assert_eq!(editor.graph, orders);
}

#[test]
fn the_entry_points_window_in_dark() {
    let mut shots = SnapshotResults::new();
    let (mut app, _) = with_entry_points(options(Lang::En, ThemeChoice::Dark));
    app.shortcut(CTRL_SHIFT, Key::E);
    app.snapshot(&mut shots, "entry_points_en_dark");
    app.key(Key::Escape);
    assert!(!app.harness.state().editor().unwrap().has_dialog());
}

/// Un renvoi vers « Paiement » posé dans « Commandes ».
fn with_reference(options: Options) -> (App, SystemId, SystemId) {
    let mut app = App::shop(options);
    let payment = ai::system(app.project(), "Paiement").id;
    let orders = ai::system(app.project(), "Commandes").id;
    let reference = create(&mut app, orders, "Paiement", |s| {
        s.kind = SystemKind::Reference;
        s.target = Some(payment);
    });
    (app, payment, reference)
}

fn act(app: &mut App, action: Action) {
    let lang = app.harness.state().settings().lang();
    let editor = app.harness.state_mut().editor_mut().unwrap();
    assert!(editor.handle(action, lang).is_none());
    app.settle();
}

#[test]
fn a_reference_leads_to_its_target_and_back() {
    let mut shots = SnapshotResults::new();
    for (lang, theme, name) in [
        (Lang::Fr, ThemeChoice::Light, "references_fr_light"),
        (Lang::En, ThemeChoice::Dark, "references_en_dark"),
    ] {
        let (mut app, payment, reference) = with_reference(options(lang, theme));
        let orders = ai::system(app.project(), "Commandes").id;
        // Double-clic sur le renvoi : la cible, dans son graphe, sélectionnée.
        act(&mut app, Action::GoToTarget(reference));
        let editor = app.harness.state().editor().unwrap();
        assert_eq!(editor.graph, app.project().root());
        assert!(
            editor
                .canvas
                .selection
                .nodes
                .contains(&NodeId::System(payment))
        );

        // Menu « Voir les références » de la cible : une ligne par renvoi, qui y mène.
        act(&mut app, Action::ShowReferences(payment));
        let go = lang.tr_with(
            "references.go",
            &[("place", "Boutique en ligne / Commandes")],
        );
        assert!(
            app.harness
                .query_by_role_and_label(Role::Button, &go)
                .is_some()
        );
        app.snapshot(&mut shots, name);
        app.click(&go);
        let editor = app.harness.state().editor().unwrap();
        assert!(!editor.has_dialog());
        assert_eq!(editor.graph, orders);
        assert!(
            editor
                .canvas
                .selection
                .nodes
                .contains(&NodeId::System(reference))
        );
    }
}

#[test]
fn a_reference_without_target_says_so() {
    let mut app = App::shop(options(Lang::Fr, ThemeChoice::Light));
    let orders = ai::system(app.project(), "Commandes").id;
    act(&mut app, Action::GoToTarget(orders));
    assert!(app.has("Ce renvoi ne vise plus aucun système."));
}

#[test]
fn refresh_reads_the_database_now() {
    let mut app = App::shop(options(Lang::Fr, ThemeChoice::Light));
    app.click("Rafraîchir");
    app.until("answered", |a| a.has("Déjà à jour."));
    ai::edit_main(&app, |p| ai::rename(p, "Paiement", "Encaissement"));
    app.key(Key::F5);
    app.until("reloaded", |a| {
        a.project().systems().any(|s| s.name == "Encaissement")
    });
}

#[test]
fn other_kinds_are_created_where_allowed() {
    let mut app = App::shop(options(Lang::Fr, ThemeChoice::Light));
    app.menu("Autres nœuds", "Nouvelle tâche");
    let root = app.project().root();
    let task = app
        .project()
        .child_systems(root)
        .find(|s| s.kind == SystemKind::Task)
        .expect("a task");
    assert_eq!(task.name, "Nouvelle tâche");
    let task = task.id;
    // Un point d'entrée ne contient rien : le menu le dit, rien n'est créé.
    act(&mut app, Action::OpenGraph(task));
    act(
        &mut app,
        Action::NewNode(NewNode::System(SystemKind::Action)),
    );
    assert_eq!(app.project().child_systems(task).count(), 0);
    assert!(app.has("Ce genre d'élément ne peut pas aller ici."));

    // Un renvoi se crée en choisissant sa cible, jamais plus haut qu'elle dans sa branche.
    let payment = ai::system(app.project(), "Paiement").id;
    act(&mut app, Action::OpenGraph(payment));
    act(
        &mut app,
        Action::NewNode(NewNode::System(SystemKind::Reference)),
    );
    app.field("Filtrer les systèmes").type_text("Stock");
    app.settle();
    app.key(Key::Enter);
    app.settle();
    let stock = ai::system(app.project(), "Stock").id;
    let made = app
        .project()
        .child_systems(payment)
        .find(|s| s.kind == SystemKind::Reference)
        .expect("a reference");
    assert_eq!((made.target, made.name.as_str()), (Some(stock), "Stock"));
    // Une seule commande : une seule annulation l'efface.
    act(&mut app, Action::Undo);
    assert!(app.project().child_systems(payment).count() == 0);
}

/// Depuis le graphe du projet, rien ne peut être visé : chaque système reste dans la liste, grisé,
/// avec la raison, et Entrée ne crée rien.
#[test]
fn refused_targets_are_shown_with_their_reason() {
    let mut app = App::shop(options(Lang::Fr, ThemeChoice::Light));
    let root = app.project().root();
    act(&mut app, Action::NewReference(Position::new(0.0, 400.0)));
    app.field("Filtrer les systèmes").type_text("Paiement");
    app.settle();
    let why = "Paiement — Le renvoi serait au niveau de sa cible ou plus haut dans sa branche.";
    let row = app.harness.get_by_label(why);
    assert!(row.accesskit_node().is_disabled());
    app.key(Key::Enter);
    app.settle();
    assert!(
        !app.project()
            .child_systems(root)
            .any(|s| s.kind == SystemKind::Reference)
    );
}

/// Une tâche n'a pas d'intérieur : le double-clic la nomme au lieu de l'ouvrir.
#[test]
fn a_double_click_on_a_leaf_renames_it() {
    let mut app = App::shop(options(Lang::Fr, ThemeChoice::Light));
    let root = app.project().root();
    create(&mut app, root, "Réindexer", |s| s.kind = SystemKind::Task);
    let at = app
        .harness
        .get_by_label_contains("Réindexer")
        .rect()
        .center();
    for _ in 0..2 {
        for pressed in [true, false] {
            app.harness.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        app.harness.run();
    }
    app.settle();
    let editor = app.harness.state().editor().unwrap();
    assert_eq!(editor.graph, root, "a leaf does not open");
    let name = app.harness.get_by_label("Nom");
    assert!(
        name.accesskit_node().is_focused(),
        "its name is being typed"
    );
}

/// Un projet SQLite a un dossier : l'inspecteur propose d'y renvoyer par un chemin local.
#[test]
fn a_sqlite_project_offers_local_paths() {
    let mut app = App::shop(options(Lang::Fr, ThemeChoice::Light));
    app.go_to("Commandes");
    let path = Lang::Fr.tr("inspecting.add_path");
    app.until("links shown", |a| {
        a.harness
            .query_by_role_and_label(Role::Button, path)
            .is_some()
    });
}

/// Le double-clic du graphe et le bouton de l'inspecteur mènent au même endroit.
#[test]
fn the_inspector_goes_to_the_target_like_the_canvas() {
    let (mut app, payment, reference) = with_reference(options(Lang::Fr, ThemeChoice::Light));
    let orders = ai::system(app.project(), "Commandes").id;
    let selection = archibald_canvas::Selection {
        nodes: std::collections::BTreeSet::from([NodeId::System(reference)]),
        dependency: None,
    };
    act(&mut app, Action::Select(orders, selection));
    app.click_containing("Aller à la cible");
    let editor = app.harness.state().editor().unwrap();
    assert_eq!(editor.graph, app.project().root());
    assert!(
        editor
            .canvas
            .selection
            .nodes
            .contains(&NodeId::System(payment))
    );
}

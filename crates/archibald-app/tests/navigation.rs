//! Entrées et sorties, renvois et rafraîchissement : fenêtres, clavier et navigation.

mod common;

use archibald_app::{action::Action, settings::ThemeChoice};
use archibald_canvas::NewNode;
use archibald_core::{
    Class, ClassKind, Command, Entity, HttpMethod, NodeId, Position, Project, System, SystemId,
    SystemKind, TypeRef,
};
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
    app.wait_until_idle();
    id
}

/// La boutique, avec une application qui offre un endpoint et une tâche, et une tâche orpheline.
fn with_entries(options: Options) -> (App, SystemId) {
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

/// La même, qui débite la carte, écrit la facture, annonce le paiement et prévient le client.
fn with_exits(options: Options) -> (App, SystemId) {
    let (mut app, _) = with_entries(options);
    let api = ai::system(app.project(), "API").id;
    let server = ai::system(app.project(), "Serveur boutique").id;
    let call = create(&mut app, api, "Débiter la carte", |s| {
        s.kind = SystemKind::HttpCall;
        s.http_method = HttpMethod::Post;
        s.route = "https://api.paiement.exemple/debits".into();
    });
    for (name, kind, destination) in [
        ("Facturer", SystemKind::File, "factures/{mois}.pdf"),
        (
            "Annoncer le paiement",
            SystemKind::Message,
            "commandes.payees",
        ),
        (
            "Confirmer la commande",
            SystemKind::Notification,
            "e-mail au client",
        ),
    ] {
        create(&mut app, server, name, |s| {
            s.kind = kind;
            s.destination = destination.into();
        });
    }
    // Un graphe voisin : derrière la fenêtre, les captures ne dépendent pas du dessin des sorties.
    app.go_to("Stock");
    (app, call)
}

fn segment<'a>(app: &'a App, name: &'a str) -> egui_kittest::Node<'a> {
    app.harness.get_by_role_and_label(Role::RadioButton, name)
}

fn tree_items(app: &App) -> Vec<String> {
    app.harness
        .query_all_by(|n| n.role() == Role::TreeItem)
        .filter_map(|n| n.accesskit_node().label())
        .collect()
}

#[test]
fn the_window_lists_entries_and_exits_and_leads_to_them() {
    let mut shots = SnapshotResults::new();
    let (mut app, call) = with_exits(options(Lang::Fr, ThemeChoice::Light));
    app.shortcut(CTRL_SHIFT, Key::E);
    assert_eq!(
        tree_items(&app),
        [
            "Application Serveur boutique",
            "Message commandes.payees, Annoncer le paiement",
            "Système API",
            "Appel HTTP POST api.paiement.exemple/debits, Débiter la carte",
            "Endpoint HTTP POST /commandes, Passer une commande",
            "Notification Confirmer la commande, e-mail au client",
            "Fichier factures/{mois}.pdf, Facturer",
            "Tâche Réindexer le catalogue, chaque nuit à 3 h",
            "Hors application",
            "Système Commandes",
            "Tâche Relancer les paniers, toutes les heures",
        ]
    );
    assert!(app.harness.query_by_role(Role::Tree).is_some());
    app.snapshot(&mut shots, "boundary_fr_light");

    // Le filtre ne garde que ce qui répond, ses groupes compris ; Entrée y va.
    app.field("Filtrer les entrées et sorties")
        .type_text("debits");
    app.wait_until_idle();
    assert_eq!(tree_items(&app).len(), 3);
    app.snapshot(&mut shots, "boundary_fr_filtered");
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
            .contains(&NodeId::System(call))
    );
}

#[test]
fn the_window_shows_entries_or_exits_alone_with_the_keyboard() {
    let (mut app, _) = with_exits(options(Lang::Fr, ThemeChoice::Light));
    app.shortcut(CTRL_SHIFT, Key::E);
    let group = app.harness.get_by_role(Role::RadioGroup);
    assert_eq!(group.accesskit_node().label().as_deref(), Some("Montrer"));
    for name in ["Tout · 7", "Entrées · 3", "Sorties · 4"] {
        segment(&app, name);
    }
    // Maj+Tab quitte la recherche pour le dernier choix ; les flèches choisissent.
    app.harness.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    app.wait_until_idle();
    assert!(segment(&app, "Sorties · 4").is_focused());
    app.key(Key::ArrowLeft);
    assert!(segment(&app, "Entrées · 3").is_focused());
    assert_eq!(tree_items(&app).len(), 7);
    app.key(Key::ArrowRight);
    assert_eq!(tree_items(&app).len(), 6);
    // Entrée ne part pas vers un nœud tant qu'on choisit ; bas revient à la recherche.
    app.key(Key::Enter);
    assert!(app.harness.state().editor().unwrap().has_dialog());
    app.key(Key::ArrowDown);
    assert!(app.field("Filtrer les entrées et sorties").is_focused());
    app.field("Filtrer les entrées et sorties")
        .type_text("réindexer");
    app.wait_until_idle();
    assert!(app.has("Aucun point de sortie ne correspond."));
}

#[test]
fn clicking_a_choice_keeps_the_search_at_hand() {
    let (mut app, _) = with_entries(options(Lang::Fr, ThemeChoice::Light));
    app.shortcut(CTRL_SHIFT, Key::E);
    segment(&app, "Sorties · 0").click();
    app.wait_until_idle();
    assert!(tree_items(&app).is_empty());
    assert!(
        app.harness
            .query_by_label_contains("Aucun point de sortie dans ce projet")
            .is_some()
    );
    assert!(app.field("Filtrer les entrées et sorties").is_focused());
}

#[test]
fn the_tree_of_entries_folds_with_the_arrows() {
    let (mut app, _) = with_entries(options(Lang::Fr, ThemeChoice::Light));
    app.click("Entrées et sorties (Ctrl+Maj+E)");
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
fn the_window_in_dark() {
    let mut shots = SnapshotResults::new();
    let (mut app, _) = with_exits(options(Lang::En, ThemeChoice::Dark));
    app.shortcut(CTRL_SHIFT, Key::E);
    app.snapshot(&mut shots, "boundary_en_dark");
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
        app.perform_and_wait(Action::GoToTarget(reference));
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
        app.perform_and_wait(Action::ShowReferences(payment));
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
    app.perform_and_wait(Action::GoToTarget(orders));
    assert!(app.has("Ce renvoi ne vise plus aucun système."));
}

#[test]
fn refresh_reads_the_database_now() {
    let mut app = App::shop(options(Lang::Fr, ThemeChoice::Light));
    app.click("Rafraîchir");
    app.wait_until("answered", |a| a.has("Déjà à jour."));
    ai::edit_main(&app, |p| ai::rename(p, "Paiement", "Encaissement"));
    app.key(Key::F5);
    app.wait_until("reloaded", |a| {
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
    app.perform_and_wait(Action::OpenGraph(task));
    app.perform_and_wait(Action::NewNode(NewNode::System(SystemKind::Action)));
    assert_eq!(app.project().child_systems(task).count(), 0);
    assert!(app.has("Ce genre d'élément ne peut pas aller ici."));

    // Un renvoi se crée en choisissant sa cible, jamais plus haut qu'elle dans sa branche.
    let payment = ai::system(app.project(), "Paiement").id;
    app.perform_and_wait(Action::OpenGraph(payment));
    app.perform_and_wait(Action::NewNode(NewNode::System(SystemKind::Reference)));
    app.field("Filtrer les systèmes").type_text("Stock");
    app.wait_until_idle();
    app.key(Key::Enter);
    app.wait_until_idle();
    let stock = ai::system(app.project(), "Stock").id;
    let made = app
        .project()
        .child_systems(payment)
        .find(|s| s.kind == SystemKind::Reference)
        .expect("a reference");
    assert_eq!((made.target, made.name.as_str()), (Some(stock), "Stock"));
    // Une seule commande : une seule annulation l'efface.
    app.perform_and_wait(Action::Undo);
    assert!(app.project().child_systems(payment).count() == 0);
}

/// Depuis le graphe du projet, rien ne peut être visé : chaque système reste dans la liste, grisé,
/// avec la raison, et Entrée ne crée rien.
#[test]
fn refused_targets_are_shown_with_their_reason() {
    let mut app = App::shop(options(Lang::Fr, ThemeChoice::Light));
    let root = app.project().root();
    app.perform_and_wait(Action::NewReference(Position::new(0.0, 400.0)));
    app.field("Filtrer les systèmes").type_text("Paiement");
    app.wait_until_idle();
    let why = "Paiement — Le renvoi serait au niveau de sa cible ou plus haut dans sa branche.";
    let row = app.harness.get_by_label(why);
    assert!(row.accesskit_node().is_disabled());
    app.key(Key::Enter);
    app.wait_until_idle();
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
    app.wait_until_idle();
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
    app.wait_until("links shown", |a| {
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
    app.perform_and_wait(Action::Select(orders, selection));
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

#[test]
fn an_exit_point_is_created_from_the_bar() {
    let mut app = App::shop(options(Lang::Fr, ThemeChoice::Light));
    app.menu(Lang::Fr.tr("node.menu_other"), "Nouvel appel HTTP");
    let kinds = |app: &App, kind| app.project().systems().filter(|s| s.kind == kind).count();
    assert_eq!(kinds(&app, SystemKind::HttpCall), 1);
}

#[test]
fn the_menu_of_new_nodes_scrolls_in_a_low_window() {
    let mut app = App::shop(Options {
        size: [450.0, 300.0],
        ui_scale: 200,
        ..Options::default()
    });
    app.click(Lang::Fr.tr("node.menu_other"));
    let window = app.harness.ctx.content_rect();
    for name in ["Nouveau renvoi…", "Nouvelle action"] {
        app.harness.get_by_label(name).focus();
        app.wait_until_idle();
        let rect = app.harness.get_by_label(name).rect();
        assert!(window.contains_rect(rect), "{name}: {rect:?} in {window:?}");
    }
}

/// La boutique, une énumération et une interface en plus, pour voir plusieurs genres de modèles.
fn with_models(options: Options) -> App {
    let mut app = App::shop(options);
    let orders = ai::system(app.project(), "Commandes").id;
    let mut status = Class::new(orders, "État", Position::new(0.0, 520.0));
    status.kind = ClassKind::Enumeration;
    status.attributes_exhaustive = true;
    let mut payable = Class::new(orders, "Payable", Position::new(320.0, 520.0));
    payable.kind = ClassKind::Interface;
    payable.description = "Ce qui peut être réglé en une fois.".into();
    let mut order = class_named(app.project(), "Commande").clone();
    order.implements = vec![TypeRef::Class(payable.id)];
    for command in [
        Command::Create(status.into()),
        Command::Create(payable.into()),
        Command::Update(order.into()),
    ] {
        let editor = app.harness.state_mut().editor_mut().unwrap();
        editor.session.execute(command).unwrap();
    }
    app.wait_until_idle();
    app
}

fn class_named<'a>(project: &'a Project, name: &str) -> &'a Class {
    project.classes().find(|c| c.name == name).unwrap()
}

/// Les modèles de la fenêtre, et ceux qui sont désignés. Le graphe, derrière, est une autre liste.
fn listed_models(app: &App) -> (Vec<String>, Vec<String>) {
    let list = "Modèles de données du projet";
    let Some(list) = app
        .harness
        .query_by(|n| n.role() == Role::ListBox && n.label().as_deref() == Some(list))
    else {
        return (Vec::new(), Vec::new());
    };
    let named = |selected: bool| {
        list.query_all_by(move |n| {
            n.role() == Role::ListBoxOption && (!selected || n.is_selected() == Some(true))
        })
        .filter_map(|n| n.accesskit_node().label())
        .collect()
    };
    (named(false), named(true))
}

#[test]
fn the_window_of_models_lists_them_and_leads_to_them() {
    let mut shots = SnapshotResults::new();
    let mut app = with_models(options(Lang::Fr, ThemeChoice::Light));
    app.shortcut(CTRL_SHIFT, Key::D);
    let (models, _) = listed_models(&app);
    assert_eq!(models.len(), app.project().classes().count(), "{models:?}");
    assert!(
        models.iter().any(|m| m.starts_with("Énumération État, ")),
        "{models:?}"
    );
    // La recherche a le focus ; le modèle désigné se lit à côté de la liste.
    app.field("Filtrer les modèles de données")
        .type_text("Commande");
    app.wait_until_idle();
    app.snapshot(&mut shots, "models_fr_light");
    app.key(Key::Enter);
    let editor = app.harness.state().editor().unwrap();
    assert!(!editor.has_dialog());
    let orders = ai::system(app.project(), "Commandes").id;
    assert_eq!(editor.graph, orders);
}

#[test]
fn models_are_browsed_with_the_arrows_and_filtered_by_kind() {
    let mut app = with_models(options(Lang::Fr, ThemeChoice::Light));
    app.click("Modèles de données (Ctrl+Maj+D)");
    let selected = |app: &App| {
        let (_, names) = listed_models(app);
        assert_eq!(names.len(), 1, "{names:?}");
        names[0].clone()
    };
    let first = selected(&app);
    app.key(Key::ArrowDown);
    let second = selected(&app);
    assert_ne!(first, second);
    app.key(Key::ArrowUp);
    assert_eq!(selected(&app), first);

    app.field("Filtrer les modèles de données")
        .type_text("introuvable");
    app.wait_until_idle();
    assert!(listed_models(&app).0.is_empty());
    assert!(app.has("Aucun modèle ne correspond."));
    app.key(Key::Escape);
    assert!(!app.harness.state().editor().unwrap().has_dialog());
}

#[test]
fn the_window_of_models_in_dark_and_enlarged() {
    let mut shots = SnapshotResults::new();
    let mut app = with_models(options(Lang::En, ThemeChoice::Dark));
    app.shortcut(CTRL_SHIFT, Key::D);
    app.field("Filter the data models").type_text("payable");
    app.wait_until_idle();
    app.snapshot(&mut shots, "models_en_dark");

    let mut app = with_models(Options {
        ui_scale: 200,
        ..options(Lang::Fr, ThemeChoice::Light)
    });
    app.shortcut(CTRL_SHIFT, Key::D);
    app.snapshot(&mut shots, "models_fr_200");
}

/// À 200 % dans une petite fenêtre, aucun bouton de la barre ne sort de l'écran : ceux qui n'ont
/// plus de place sont dans le menu.
#[test]
fn a_narrow_top_bar_moves_its_tools_to_the_menu() {
    for size in [
        [320.0, 300.0],
        [450.0, 300.0],
        [600.0, 420.0],
        [900.0, 600.0],
    ] {
        let mut app = with_models(Options {
            size,
            ui_scale: 200,
            ..options(Lang::Fr, ThemeChoice::Light)
        });
        for name in ["Nouveau système", "Nouvelle classe", "Exporter pour l'IA"] {
            let rect = app.button(name).rect();
            assert!(
                rect.left() >= 0.0 && rect.right() <= size[0],
                "{name} in {size:?}: {rect:?}"
            );
        }
        if size[0] < 640.0 {
            app.menu("Plus d'actions", "Modèles de données");
        } else {
            app.click("Modèles de données (Ctrl+Maj+D)");
        }
        assert!(!listed_models(&app).0.is_empty(), "{size:?}");
    }
}

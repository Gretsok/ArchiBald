//! Captures de référence : `UPDATE_SNAPSHOTS=1 cargo test -p archibald-canvas`, puis les regarder.

mod common;

use archibald_canvas::ChangeMark;
use archibald_core::{EntityId, NodeId, Project, SystemId};
use common::{Host, Shop, contracts, exits, gallery, harness, harness_at, shop, snapshot_options};
use egui::{Event, Key, Theme, pos2};
use egui_kittest::kittest::Queryable;
use std::collections::HashMap;

fn shop_host() -> (Host, common::ShopIds) {
    let (project, ids) = shop();
    let mut host = Host::new(project);
    host.flagged = ids.flagged.clone();
    (host, ids)
}

fn shop_graph(theme: Theme, name: &str) {
    let (host, _) = shop_host();
    let mut h = harness(host, (1280.0, 960.0), theme);
    h.run();
    h.snapshot_options(name, &snapshot_options());
}

#[test]
fn shop_light() {
    shop_graph(Theme::Light, "shop_light");
}

#[test]
fn shop_dark() {
    shop_graph(Theme::Dark, "shop_dark");
}

#[test]
fn selected_class_lights_its_type_arrows() {
    let (mut host, ids) = shop_host();
    host.canvas.reveal_node(ids.root, NodeId::Class(ids.order));
    host.canvas.set_zoom(ids.root, 1.5);
    let mut h = harness(host, (1100.0, 800.0), Theme::Light);
    h.run();
    h.snapshot_options("selected_class", &snapshot_options());
}

#[test]
fn selected_and_hovered_system_shows_its_handles() {
    let (mut host, ids) = shop_host();
    host.canvas
        .reveal_node(ids.root, NodeId::System(ids.orders));
    host.canvas.set_zoom(ids.root, 1.0);
    let mut h = harness(host, (900.0, 520.0), Theme::Dark);
    h.run();
    h.hover_at(pos2(450.0, 270.0));
    h.run();
    // Sur la poignée droite, qui s'agrandit.
    h.hover_at(pos2(450.0 + 120.0 + 14.0, 260.0));
    h.run();
    h.snapshot_options("selected_system", &snapshot_options());
}

fn far(theme: Theme, name: &str) {
    let (host, ids) = shop_host();
    let mut h = harness(host, (720.0, 520.0), theme);
    h.run();
    h.state_mut().canvas.set_zoom(ids.root, 0.4);
    h.run();
    h.snapshot_options(name, &snapshot_options());
}

#[test]
fn far_light() {
    far(Theme::Light, "far_light");
}

#[test]
fn far_dark() {
    far(Theme::Dark, "far_dark");
}

#[test]
fn empty_graph_invites_to_start() {
    let project = Shop::empty("Boutique").project();
    let mut h = harness(Host::new(project), (800.0, 520.0), Theme::Light);
    h.run();
    h.snapshot_options("empty_light", &snapshot_options());
}

/// Relecture d'une transaction : ajout, modification et retrait à tous les niveaux.
fn reviewed() -> Host {
    use ChangeMark::{Added, Modified, Removed};
    let (mut host, ids) = shop_host();
    host.flagged.clear();
    let p = &host.project;
    let mut marks = HashMap::from([
        (EntityId::System(ids.payment), Added),
        (EntityId::System(ids.stock), Modified),
        (EntityId::System(ids.catalogue), Removed),
    ]);
    for d in p.dependencies() {
        let mark = match (d.from, d.to) {
            (_, to) if to == ids.payment => Added,
            (_, to) if to == ids.catalogue => Removed,
            (from, _) if from == ids.catalogue => Removed,
            (from, to) if (from, to) == (ids.orders, ids.delivery) => Modified,
            _ => continue,
        };
        marks.insert(EntityId::Dependency(d.id), mark);
    }
    for s in p.child_systems(ids.orders) {
        marks.insert(EntityId::System(s.id), Modified);
    }
    let attributes = p.attributes_of(ids.order);
    marks.insert(EntityId::Attribute(attributes[1].id), Modified);
    marks.insert(EntityId::Attribute(attributes[3].id), Added);
    let methods = p.methods_of(ids.order);
    marks.insert(EntityId::Method(methods[0].id), Removed);
    let quantity = p.parameters_of(methods[1].id)[1].id;
    marks.insert(EntityId::Parameter(quantity), Added);
    for c in p.classes_of(ids.root).filter(|c| c.name != "Commande") {
        let mark = if c.name == "Statut" { Removed } else { Added };
        marks.insert(EntityId::Class(c.id), mark);
    }
    host.marks = marks;
    host
}

#[test]
fn review_light() {
    let mut h = harness(reviewed(), (1280.0, 960.0), Theme::Light);
    h.run();
    h.snapshot_options("review_light", &snapshot_options());
}

#[test]
fn review_dark() {
    let mut h = harness(reviewed(), (1280.0, 960.0), Theme::Dark);
    h.run();
    h.snapshot_options("review_dark", &snapshot_options());
}

#[test]
fn review_is_spoken() {
    let mut h = harness(reviewed(), (1280.0, 960.0), Theme::Light);
    h.run();
    for label in [
        "utilisé par Commandes, dépendances strictes, ajout",
        "2 changements à l'intérieur",
        "Dépendance de Commandes vers Catalogue, lit les prix, retrait",
        "client : modification, statut : ajout, total : retrait, ajouter.quantite : ajout",
    ] {
        assert!(h.query_by_label_contains(label).is_some(), "{label}");
    }
}

#[test]
fn linking_with_the_keyboard_shows_the_target() {
    let (mut host, ids) = shop_host();
    host.canvas.request_focus();
    host.canvas.reveal_node(ids.root, NodeId::System(ids.stock));
    let mut h = harness(host, (900.0, 620.0), Theme::Light);
    h.run();
    h.key_press(Key::D);
    h.run();
    h.snapshot_options("linking", &snapshot_options());
}

#[test]
fn context_menu_of_a_system() {
    let (host, _) = shop_host();
    let mut h = harness(host, (1280.0, 960.0), Theme::Light);
    h.run();
    h.get_by_label_contains("Système Commandes")
        .click_secondary();
    h.run();
    h.get_by_label_contains("Relier à").click();
    h.run();
    h.snapshot_options("menu", &snapshot_options());
}

/// Trente systèmes et près de quatre-vingt-dix dépendances.
#[test]
fn cut_nodes_wait_faded() {
    let (mut host, ids) = shop_host();
    host.canvas.selection.nodes = [NodeId::System(ids.stock), NodeId::System(ids.delivery)].into();
    host.canvas.request_focus();
    let mut h = harness(host, (1280.0, 960.0), Theme::Light);
    h.run();
    h.event(Event::Cut);
    h.run();
    h.snapshot_options("cut", &snapshot_options());
}

#[test]
fn dropping_into_a_system_shows_the_target() {
    let (host, _) = shop_host();
    let mut h = harness(host, (1280.0, 960.0), Theme::Dark);
    h.run();
    let at = |h: &common::TestApp, name: &str| h.get_by_label_contains(name).rect().center();
    let (from, to) = (at(&h, "Classe Statut"), at(&h, "Système Livraison"));
    h.hover_at(from);
    h.run();
    h.drag_at(from);
    h.run();
    for step in 1..=4 {
        h.hover_at(from + (to - from) * (step as f32 / 4.0));
        h.run();
    }
    h.snapshot_options("drop_into", &snapshot_options());
}

fn linked() -> Project {
    let mut s = Shop::empty("Trente");
    let root = s.root;
    let ids: Vec<SystemId> = (0..30)
        .map(|i| {
            s.system(
                root,
                &format!("Système {i}"),
                if i % 2 == 0 {
                    "Fait une chose et la fait bien."
                } else {
                    ""
                },
                ((i % 6) as f32 * 320.0, (i / 6) as f32 * 240.0),
            )
        })
        .collect();
    let mut seed = 5_usize;
    let mut seen = std::collections::HashSet::new();
    for i in 0..90 {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let (a, b) = ((seed >> 33) % 30, (seed >> 45) % 30);
        if a != b && seen.insert((a, b)) {
            s.link(ids[a], ids[b], if i % 3 == 0 { "utilise" } else { "" });
        }
    }
    s.project()
}

#[test]
fn dense_graph() {
    let mut h = harness(Host::new(linked()), (1900.0, 1250.0), Theme::Light);
    h.run();
    h.snapshot_options("dense", &snapshot_options());
}

/// Dépendances réciproques et croisées, directes et groupées.
fn crossed() -> Project {
    let mut s = Shop::empty("Croisées");
    let root = s.root;
    let a = s.system(root, "A", "", (0.0, 0.0));
    let b = s.system(root, "B", "", (480.0, 0.0));
    let c = s.system(root, "C", "", (0.0, 240.0));
    let d = s.system(root, "D", "", (480.0, 240.0));
    for (x, y, t) in [
        (a, d, "croise"),
        (b, c, "croise aussi"),
        (a, b, "aller"),
        (b, a, "retour"),
        (c, d, "envoie"),
        (d, c, "répond"),
        (a, c, ""),
        (c, a, ""),
    ] {
        s.link(x, y, t);
    }
    // Réciproques verticales, et directe + groupée dans les deux sens.
    let e = s.system(root, "E", "", (960.0, 0.0));
    let f = s.system(root, "F", "", (960.0, 320.0));
    let e1 = s.system(e, "E1", "", (0.0, 0.0));
    let f1 = s.system(f, "F1", "", (0.0, 0.0));
    s.link(e, f, "demande");
    s.link(f, e, "informe");
    s.link(e1, f1, "");
    s.link(f1, e1, "");
    s.project()
}

#[test]
fn crossed_dependencies() {
    let mut h = harness(Host::new(crossed()), (1300.0, 560.0), Theme::Light);
    h.run();
    h.snapshot_options("crossed", &snapshot_options());
}

/// Textes trop longs pour une ligne : sur un segment court, sur un vertical, et zoomés.
fn long_texts() -> (Project, SystemId) {
    let mut s = Shop::empty("Longs");
    let root = s.root;
    let a = s.system(root, "Caisse", "", (0.0, 0.0));
    let b = s.system(root, "Paiement", "", (342.0, 0.0));
    let c = s.system(root, "Expédition", "", (0.0, 420.0));
    s.link(a, b, "Encaisser la commande");
    s.link(
        a,
        c,
        "Préparer le colis puis prévenir le transporteur et le service client",
    );
    (s.project(), a)
}

#[test]
fn long_texts_take_two_lines() {
    let (project, caisse) = long_texts();
    let mut h = harness(Host::new(project), (720.0, 620.0), Theme::Light);
    h.run();
    h.snapshot_options("two_lines", &snapshot_options());
    let root = h.state().graph;
    let canvas = &mut h.state_mut().canvas;
    canvas.reveal_node(root, NodeId::System(caisse));
    canvas.set_zoom(root, 1.5);
    h.run();
    h.snapshot_options("two_lines_zoomed", &snapshot_options());
}

/// De près, sur un écran dense : cartes, ombres, pastilles et pointes de flèche.
fn close_up(theme: Theme, name: &str, node: impl Fn(&common::ShopIds) -> NodeId) {
    let (mut host, ids) = shop_host();
    host.canvas.reveal_node(ids.root, node(&ids));
    host.canvas.set_zoom(ids.root, 1.0);
    let mut h = harness_at(host, (620.0, 400.0), theme, 2.0);
    h.run();
    h.snapshot_options(name, &snapshot_options());
}

#[test]
fn close_up_light() {
    close_up(Theme::Light, "close_up_light", |ids| {
        NodeId::System(ids.orders)
    });
}

#[test]
fn close_up_dark() {
    close_up(Theme::Dark, "close_up_dark", |ids| NodeId::Class(ids.order));
}

/// Tous les genres de nœuds côte à côte : système, application, externe, référence, action,
/// tâche, endpoint, classe, structure, énumération.
fn all_kinds(theme: Theme, name: &str) {
    let (project, _) = gallery();
    let mut h = harness(Host::new(project), (1480.0, 960.0), theme);
    h.run();
    h.snapshot_options(name, &snapshot_options());
}

#[test]
fn all_kinds_light() {
    all_kinds(Theme::Light, "all_kinds_light");
}

#[test]
fn all_kinds_dark() {
    all_kinds(Theme::Dark, "all_kinds_dark");
}

/// De loin : silhouettes, contours et icônes restent, le nom seul.
#[test]
fn all_kinds_far() {
    let (project, ids) = gallery();
    let mut h = harness(Host::new(project), (900.0, 560.0), Theme::Light);
    h.run();
    h.state_mut().canvas.set_zoom(ids.root, 0.42);
    h.run();
    h.snapshot_options("all_kinds_far", &snapshot_options());
}

/// Un endpoint choisi (anneau qui épouse la flèche) et une référence survolée, de près.
#[test]
fn entry_point_selected_and_reference_hovered() {
    let (project, ids) = gallery();
    let mut host = Host::new(project);
    host.canvas.set_zoom(ids.root, 1.0);
    host.canvas
        .reveal_node(ids.root, NodeId::System(ids.endpoint));
    let mut h = harness_at(host, (900.0, 300.0), Theme::Dark, 2.0);
    h.run();
    let reference = h.get_by_label_contains("Renvoi vers").rect().center();
    h.hover_at(reference);
    h.run();
    h.snapshot_options("entry_selected_reference_hovered", &snapshot_options());
}

/// Une entrée, une action, les quatre genres de sortie : silhouettes, flèches dans les encoches,
/// adresse sur deux lignes, destination manquante, compte des sorties d'une application.
fn exit_points(theme: Theme, name: &str) {
    let (project, _) = exits();
    let mut h = harness(Host::new(project), (1480.0, 800.0), theme);
    h.run();
    h.snapshot_options(name, &snapshot_options());
}

#[test]
fn exit_points_light() {
    exit_points(Theme::Light, "exit_points_light");
}

#[test]
fn exit_points_dark() {
    exit_points(Theme::Dark, "exit_points_dark");
}

#[test]
fn exit_points_far() {
    let (project, ids) = exits();
    let mut h = harness(Host::new(project), (720.0, 420.0), Theme::Light);
    h.run();
    h.state_mut().canvas.set_zoom(ids.root, 0.42);
    h.run();
    h.snapshot_options("exit_points_far", &snapshot_options());
}

/// De près : anneau de sélection, focus et poignée dans l'encoche ; ajout, modification et
/// retrait suivent la silhouette.
#[test]
fn exit_points_selected_and_reviewed() {
    use ChangeMark::{Added, Modified, Removed};
    let (project, ids) = exits();
    let mut host = Host::new(project);
    host.marks = HashMap::from([
        (EntityId::System(ids.call), Added),
        (EntityId::System(ids.message), Modified),
        (EntityId::System(ids.notification), Removed),
    ]);
    host.canvas.set_zoom(ids.root, 1.0);
    host.canvas.request_focus();
    host.canvas.reveal_node(ids.root, NodeId::System(ids.file));
    let mut h = harness_at(host, (620.0, 760.0), Theme::Light, 2.0);
    h.run();
    let file = h.get_by_label_contains("Fichier Écrire").rect();
    h.hover_at(file.center());
    h.run();
    h.hover_at(file.left_center() + egui::vec2(4.0, 0.0));
    h.run();
    h.snapshot_options("exit_points_selected_and_reviewed", &snapshot_options());
}

/// Tirer un lien jusqu'à une sortie, au clavier : il se loge dans l'encoche, le contour de la
/// cible la suit.
#[test]
fn linking_to_an_exit_point() {
    let (project, ids) = exits();
    let entities = project
        .entities()
        .into_iter()
        .filter(|e| !matches!(e, archibald_core::Entity::Dependency(_)));
    let project = Project::from_entities(entities).expect("une racine");
    let mut host = Host::new(project);
    host.canvas.request_focus();
    host.canvas
        .reveal_node(ids.root, NodeId::System(ids.action));
    let mut h = harness(host, (1000.0, 700.0), Theme::Dark);
    h.run();
    h.key_press(Key::D);
    h.run();
    for _ in 0..2 {
        h.key_press(Key::ArrowRight);
        h.run();
    }
    h.snapshot_options("linking_to_an_exit_point", &snapshot_options());
}

/// Les quatorze nœuds à créer, par familles, dans une fenêtre où ils tiennent.
#[test]
fn creation_menu() {
    let (project, ids) = exits();
    let mut host = Host::new(project);
    host.canvas.request_focus();
    host.canvas
        .reveal_node(ids.root, NodeId::System(ids.action));
    let mut h = harness(host, (900.0, 720.0), Theme::Light);
    h.run();
    h.key_press(Key::N);
    h.run();
    h.snapshot_options("creation_menu", &snapshot_options());
}

/// Interfaces, traits, et la flèche « implémente », distincte de celle d'un type.
fn implementations(theme: Theme, name: &str) {
    let mut h = harness(Host::new(contracts()), (1000.0, 640.0), theme);
    h.run();
    h.snapshot_options(name, &snapshot_options());
}

#[test]
fn contracts_light() {
    implementations(Theme::Light, "contracts_light");
}

#[test]
fn contracts_dark() {
    implementations(Theme::Dark, "contracts_dark");
}

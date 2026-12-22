//! Genres de nœuds sur le graphe : création permise, références, noms lus par un lecteur
//! d'écran.

mod common;

use archibald_canvas::{CanvasEvent, NewNode, creatable};
use archibald_core::*;
use common::{GalleryIds, Host, TestApp, gallery, harness};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Theme};
use egui_kittest::kittest::{NodeT, Queryable};

fn open() -> (TestApp, GalleryIds) {
    let (project, ids) = gallery();
    let mut h = harness(Host::new(project), (1480.0, 960.0), Theme::Light);
    h.run();
    (h, ids)
}

fn press(h: &mut TestApp, at: Pos2, button: PointerButton) {
    h.hover_at(at);
    h.run();
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
}

fn label(h: &TestApp, part: &str) -> String {
    let node = h.get_by_label_contains(part).accesskit_node();
    node.label().unwrap_or_default()
}

#[test]
fn every_node_says_its_kind_to_a_screen_reader() {
    let (h, _) = open();
    assert!(label(&h, "Tâche Nettoyage nocturne").contains("quand : chaque nuit à 3 h"));
    assert!(
        label(&h, "Endpoint HTTP POST /commandes").contains("Passer une commande"),
        "{}",
        label(&h, "Endpoint HTTP")
    );
    let reference = label(&h, "Renvoi vers Comptabilité");
    assert!(reference.contains("Back-office › Finances"), "{reference}");
    let application = label(&h, "Application Serveur boutique");
    assert!(application.contains("3 points d'entrée"), "{application}");
    assert!(label(&h, "Système externe Banque").contains("1 action"));
    let action = label(&h, "Action Calculer les frais");
    assert!(
        action.contains("entrée : panier: Panier, l'adresse de livraison"),
        "{action}"
    );
    let orders = label(&h, "Système Commandes");
    assert!(
        orders.contains("4 actions") && orders.contains("a un commentaire"),
        "{orders}"
    );
    assert!(orders.contains("2 liens de contexte"), "{orders}");
    assert!(label(&h, "Structure Ligne").contains("2 attributs"));
    let status = label(&h, "Énumération Statut");
    assert!(
        status.contains("3 variantes") && !status.contains("méthode"),
        "{status}"
    );
    assert!(label(&h, "Classe Panier").contains("méthode"));
}

#[test]
fn a_dependency_to_a_hidden_target_is_drawn_to_its_reference() {
    let (h, _) = open();
    assert!(
        (h.query_by_label_contains("Dépendance de Commandes vers Comptabilité")).is_some(),
        "{:?}",
        label(&h, "Système Commandes")
    );
    // Elle n'est plus comptée « hors du graphe ».
    assert!(!label(&h, "Système Commandes").contains("hors du graphe"));
}

#[test]
fn double_click_or_enter_on_a_reference_goes_to_its_target() {
    let (mut h, ids) = open();
    let at = h.get_by_label_contains("Renvoi vers").rect().center();
    press(&mut h, at, PointerButton::Primary);
    press(&mut h, at, PointerButton::Primary);
    h.run();
    let events = h.state_mut().take();
    assert!(
        events.contains(&CanvasEvent::OpenReferenceTarget(ids.reference)),
        "{events:?}"
    );

    let (mut h, ids) = open();
    let at = h.get_by_label_contains("Renvoi vers").rect().center();
    press(&mut h, at, PointerButton::Primary);
    h.run();
    h.key_press(Key::Enter);
    h.run();
    let events = h.state_mut().take();
    assert_eq!(events, [CanvasEvent::OpenReferenceTarget(ids.reference)]);
    // Comme l'application, l'hôte ouvre alors le graphe de la cible.
    let finances = h
        .state()
        .project
        .system(ids.accounting)
        .and_then(|s| s.parent);
    assert_eq!(Some(h.state().graph), finances);
}

#[test]
fn a_referenced_system_lists_its_references_from_its_menu() {
    let (mut h, ids) = open();
    h.state_mut().graph = ids.back_office;
    h.run();
    // Comptabilité est plus profond : on ouvre Finances.
    let finances = h
        .state()
        .project
        .system(ids.accounting)
        .and_then(|s| s.parent);
    h.state_mut().graph = finances.expect("parent");
    h.run();
    let at = h
        .get_by_label_contains("Système Comptabilité")
        .rect()
        .center();
    press(&mut h, at, PointerButton::Secondary);
    h.run();
    h.get_by_label("Voir les références (1)").click();
    h.run();
    assert_eq!(
        h.state_mut().take(),
        [CanvasEvent::ShowReferences(ids.accounting)]
    );
    // Un système sans référence n'a pas l'entrée.
    h.state_mut().graph = ids.root;
    h.run();
    let at = h.get_by_label_contains("Système Commandes").rect().center();
    press(&mut h, at, PointerButton::Secondary);
    h.run();
    assert!(h.query_by_label_contains("Voir les références").is_none());
}

#[test]
fn linking_to_a_reference_links_to_its_target() {
    let (mut h, ids) = open();
    let at = h
        .get_by_label_contains("Système externe Banque")
        .rect()
        .center();
    press(&mut h, at, PointerButton::Secondary);
    h.run();
    h.get_by_label_contains("Relier à").click();
    h.run();
    h.get_by_label("Comptabilité").click();
    h.run();
    let created = h
        .state()
        .project
        .dependencies()
        .any(|d| d.from == ids.bank && d.to == ids.accounting);
    assert!(created);
}

#[test]
fn only_actions_can_be_created_in_an_external_system() {
    let (mut h, ids) = open();
    h.state_mut().graph = ids.bank;
    h.run();
    assert_eq!(
        creatable(&h.state().project, ids.bank),
        [NewNode::System(SystemKind::Action)]
    );
    // N ne propose que l'action, C ne crée rien, S crée une action.
    let at = h.get_by_label_contains("Action Payer").rect().center();
    press(&mut h, at, PointerButton::Primary);
    h.run();
    h.key_press(Key::N);
    h.run();
    assert!(h.query_by_label_contains("Nouvelle action").is_some());
    assert!(h.query_by_label_contains("Nouveau système").is_none());
    assert!(h.query_by_label_contains("Nouvelle classe").is_none());
    h.key_press(Key::Escape);
    h.run();
    h.key_press(Key::C);
    h.run();
    assert!(h.state_mut().take().is_empty());
    h.key_press(Key::S);
    h.run();
    let events = h.state_mut().take();
    assert!(
        matches!(&events[..], [CanvasEvent::Execute(Command::Create(Entity::System(s))), CanvasEvent::Rename(_)] if s.kind == SystemKind::Action),
        "{events:?}"
    );
}

#[test]
fn the_background_menu_offers_every_kind_allowed_here() {
    let (mut h, _) = open();
    press(&mut h, egui::pos2(1400.0, 900.0), PointerButton::Secondary);
    h.run();
    h.get_by_label("Autres nœuds").click();
    h.run();
    h.get_by_label("Nouvelle tâche").click();
    h.run();
    let events = h.state_mut().take();
    assert!(
        matches!(&events[..], [CanvasEvent::Execute(Command::Create(Entity::System(s))), CanvasEvent::Rename(_)] if s.kind == SystemKind::Task && s.name == "Nouvelle tâche"),
        "{events:?}"
    );
}

#[test]
fn a_shortcut_creates_an_action_and_leaves_open_a_leaf_for_renaming() {
    let (mut h, ids) = open();
    let at = h.get_by_label_contains("Tâche Nettoyage").rect().center();
    press(&mut h, at, PointerButton::Primary);
    press(&mut h, at, PointerButton::Primary);
    h.run();
    // Une feuille ne s'ouvre pas : on la nomme.
    let events = h.state_mut().take();
    assert!(
        events.contains(&CanvasEvent::Rename(EntityId::System(ids.task))),
        "{events:?}"
    );
    assert_eq!(h.state().graph, ids.root);
    h.key_press(Key::A);
    h.run();
    let events = h.state_mut().take();
    assert!(
        matches!(&events[..], [CanvasEvent::Execute(Command::Create(Entity::System(s))), CanvasEvent::Rename(_)] if s.kind == SystemKind::Action),
        "{events:?}"
    );
}

/// Un renvoi demande une cible : le graphe dit où le placer et laisse l'application la choisir.
#[test]
fn the_background_menu_asks_for_a_new_reference() {
    let (mut h, _) = open();
    press(&mut h, egui::pos2(1400.0, 900.0), PointerButton::Secondary);
    h.run();
    h.get_by_label("Autres nœuds").click();
    h.run();
    h.get_by_label("Nouveau renvoi…").click();
    h.run();
    let events = h.state_mut().take();
    assert!(
        matches!(&events[..], [CanvasEvent::NewReference(_)]),
        "{events:?}"
    );
}

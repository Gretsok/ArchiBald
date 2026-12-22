//! Transactions et historique, de bout en bout.

mod common;

use archibald_core::{NodeId, Project};
use archibald_store::{Signature, TransactionStatus};
use common::{App, Options, ai};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;

fn has_system(project: &Project, name: &str) -> bool {
    project.systems().any(|s| s.name == name)
}

/// Menu « Version » du cartouche, dont le nom accessible porte aussi le compte à relire.
fn open_version_menu(app: &mut App) {
    let name = {
        let mut buttons = app.harness.query_all_by(|n| {
            n.label().is_some_and(|l| {
                (l.starts_with("Version, ") || l.starts_with("Transaction, "))
                    && n.role() == egui::accesskit::Role::Button
            })
        });
        let button = buttons.next().expect("version cell");
        egui_kittest::kittest::NodeT::accesskit_node(&button)
            .label()
            .unwrap()
    };
    app.click(&name);
}

fn begin(app: &mut App, title: &str) {
    open_version_menu(app);
    app.click("Nouvelle transaction…");
    app.field("Titre").type_text(title);
    app.key(Key::Enter);
    app.wait_until("transaction opened", |a| a.in_transaction());
    app.wait_until_idle();
}

#[test]
fn work_in_a_transaction_then_review_and_apply() {
    let mut app = App::shop(Options::default());
    begin(&mut app, "Renommages");
    app.go_to("Paiement");
    app.fill("Nom", "Caisse");
    app.key(Key::Enter);
    assert!(has_system(app.project(), "Caisse"));
    assert!(!has_system(&app.stored("Boutique.archibald"), "Caisse"));
    app.shortcut(Modifiers::COMMAND, Key::Z);
    app.shortcut(Modifiers::COMMAND, Key::Y);

    app.click("Relire et appliquer");
    app.until_button("Appliquer");
    app.click("Appliquer");
    app.wait_until("applied", |a| !a.in_transaction());
    app.wait_until_idle();
    assert!(has_system(app.project(), "Caisse"));
    assert!(has_system(&app.stored("Boutique.archibald"), "Caisse"));
    assert!(app.has("Transaction appliquée"));
}

#[test]
fn an_ai_transaction_is_announced_and_reviewed_without_leaving_the_main_version() {
    let mut app = App::shop(Options::default());
    ai::submit_returns(&app);
    app.wait_until("announced", |a| a.has("est prête à relire"));
    app.wait_until_idle();
    // Rien ne surgit, rien ne change dans le projet.
    assert!(!app.harness.state().editor().unwrap().has_dialog());
    assert!(!has_system(app.project(), "Retours"));
    assert!(app.has("1 transaction à relire"));

    app.click("Relire");
    app.until_button("Appliquer");
    app.wait_until_idle();
    app.click("Appliquer");
    app.wait_until("applied", |a| has_system(a.project(), "Retours"));
    assert!(!has_system(app.project(), "Notifications"));
    app.wait_until_idle();
    assert!(!app.has("hors de cette fenêtre"), "it was applied here");
    ai::edit_main(&app, |p| ai::rename(p, "Clients", "Comptes"));
    app.wait_until("announced", |a| a.has("hors de cette fenêtre"));
}

#[test]
fn conflicts_must_be_settled_one_by_one() {
    let mut app = App::shop(Options::default());
    ai::submit_returns(&app);
    ai::edit_main(&app, |p| ai::rename(p, "Paiement", "Encaissement"));
    app.wait_until("announced", |a| a.has("est prête à relire"));
    app.wait_until("reloaded", |a| has_system(a.project(), "Encaissement"));
    app.wait_until_idle();
    app.click("Relire");
    app.until_button("Appliquer");
    app.wait_until_idle();
    assert!(app.has("Il reste un choix à faire"));
    assert!(app.is_disabled("Appliquer"));

    app.choose("Prendre la transaction");
    assert!(!app.is_disabled("Appliquer"));
    app.choose("Garder la version principale");
    app.click("Appliquer");
    app.wait_until("applied", |a| has_system(a.project(), "Retours"));
    let payment = ai::system(app.project(), "Encaissement");
    assert!(
        payment.description.contains("garde la trace"),
        "the rest is merged"
    );
}

#[test]
fn the_review_follows_changes_made_meanwhile() {
    let mut app = App::shop(Options::default());
    ai::submit_returns(&app);
    app.wait_until("announced", |a| a.has("est prête à relire"));
    app.click("Relire");
    app.until_button("Appliquer");
    ai::edit_main(&app, |p| ai::rename(p, "Paiement", "Encaissement"));
    app.wait_until("refreshed", |a| a.has("À trancher"));
    assert!(app.has("Le projet a changé pendant la relecture"));
}

#[test]
fn an_element_of_the_transaction_is_shown_in_it() {
    let mut app = App::shop(Options::default());
    ai::submit_returns(&app);
    app.wait_until("announced", |a| a.has("est prête à relire"));
    app.click("Relire");
    app.until_button("Appliquer");
    app.wait_until_idle();
    app.click_containing("Retours, ajouté");
    app.wait_until("in the transaction", |a| a.in_transaction());
    app.wait_until_idle();
    assert_eq!(app.field("Nom").value().as_deref(), Some("Retours"));

    app.click("Version principale");
    app.wait_until("back", |a| !a.in_transaction());
    assert!(!has_system(app.project(), "Retours"));
}

#[test]
fn discarding_asks_first() {
    let mut app = App::shop(Options::default());
    let id = ai::submit_returns(&app);
    app.wait_until("announced", |a| a.has("est prête à relire"));
    app.click("Relire");
    app.until_button("Appliquer");
    app.wait_until_idle();
    app.click("Abandonner…");
    let status = |app: &App| {
        ai::store(app)
            .read_transaction(id)
            .unwrap()
            .transaction
            .status
    };
    assert_eq!(status(&app), TransactionStatus::Submitted);
    app.click("Abandonner la transaction");
    app.wait_until("discarded", |a| a.has("Transaction abandonnée"));
    assert_eq!(status(&app), TransactionStatus::Discarded);
    app.wait_until("no longer counted", |a| !a.has("à relire"));
}

#[test]
fn a_commit_of_the_history_can_be_reverted() {
    let mut app = App::shop(Options::default());
    ai::edit_main(&app, |p| ai::rename(p, "Paiement", "Encaissement"));
    app.wait_until("reloaded", |a| has_system(a.project(), "Encaissement"));
    app.go_to("Clients");
    app.fill("Nom", "Comptes");
    app.key(Key::Enter);

    app.click("Plus d'actions");
    app.click("Historique…");
    app.wait_until("history read", |a| a.has("Noé"));
    app.wait_until_idle();
    app.click_containing("Noé");
    app.click("Annuler ce commit…");
    app.until_button("Annuler ce commit");
    app.wait_until_idle();
    app.click("Annuler ce commit");
    app.wait_until("reverted", |a| has_system(a.project(), "Paiement"));
    assert!(has_system(app.project(), "Comptes"), "later work is kept");
}

#[test]
fn text_being_typed_stays_in_the_version_where_it_was_typed() {
    let mut app = App::shop(Options::default());
    begin(&mut app, "Essai");
    app.go_to("Paiement");
    app.fill("Nom", "Caisse");
    app.click("Version principale");
    app.wait_until("back", |a| !a.in_transaction());
    app.wait_until_idle();
    assert!(has_system(app.project(), "Paiement"));
    let mut store = ai::store(&app);
    let id = store.list_transactions(false).unwrap()[0].id;
    assert!(has_system(
        &store.read_transaction(id).unwrap().project,
        "Caisse"
    ));
}

#[test]
fn ai_changes_are_marked_in_a_transaction_opened_by_the_user() {
    let mut app = App::shop(Options::default());
    begin(&mut app, "Essai");
    let mut store = ai::store(&app);
    let open = store.list_transactions(false).unwrap().remove(0);
    let project = store.read_transaction(open.id).unwrap().project;
    let changes = ai::rename(&project, "Paiement", "Caisse");
    let by = Signature {
        author: "Claude".into(),
        by_ai: true,
        ..Signature::default()
    };
    store
        .commit_to_transaction(open.id, open.commits, &changes, &by)
        .unwrap();
    app.wait_until("reloaded", |a| has_system(a.project(), "Caisse"));
    app.wait_until_idle();

    app.click("Relire et appliquer");
    app.until_button("Appliquer");
    assert!(app.has("contient des changements de l'IA"));
    app.click("Appliquer");
    app.wait_until("applied", |a| !a.in_transaction());
    app.wait_until_idle();
    app.menu("Plus d'actions", "Historique…");
    app.wait_until("history read", |a| {
        a.has("contient des changements de l'IA")
    });
}

/// Ouvre la transaction de Claude, qui supprime « Notifications ».
fn open_returns(app: &mut App) {
    ai::submit_returns(app);
    app.wait_until("announced", |a| a.has("est prête à relire"));
    app.wait_until_idle();
    open_version_menu(app);
    app.choose("Ajouter les retours de produits");
    app.wait_until("opened", |a| a.in_transaction());
    app.wait_until_idle();
}

#[test]
fn what_a_transaction_deletes_is_shown_but_cannot_be_changed() {
    let mut app = App::shop(Options::default());
    let gone = ai::system(app.project(), "Notifications").id;
    open_returns(&mut app);
    assert!(!has_system(app.project(), "Notifications"));
    assert!(app.has("Notifications"), "still drawn on the graph");

    let drawn = "Système Notifications, utilisé par Commandes, retrait";
    app.harness.get_by_label(drawn).click_accesskit();
    app.wait_until_idle();
    let selected = |app: &App| {
        let editor = app.harness.state().editor().unwrap();
        editor
            .canvas
            .selection
            .nodes
            .contains(&NodeId::System(gone))
    };
    assert!(selected(&app));
    assert!(app.has("Supprimé dans cette transaction"));
    let before = app.project().clone();
    for key in [Key::Delete, Key::F2, Key::Enter] {
        app.key(key);
        assert!(app.has("n'est montré que pour mémoire"), "{key:?}");
        assert!(selected(&app), "{key:?}");
        assert_eq!(*app.project(), before);
    }
    app.shortcut(Modifiers::COMMAND, Key::ArrowRight);
    assert_eq!(*app.project(), before);

    app.click("Version principale");
    app.wait_until("back", |a| !a.in_transaction());
    app.wait_until_idle();
    assert!(!app.has("Supprimé dans cette transaction"));
}

#[test]
fn a_deletion_listed_in_the_review_is_shown_on_the_graph() {
    let mut app = App::shop(Options::default());
    ai::submit_returns(&app);
    app.wait_until("announced", |a| a.has("est prête à relire"));
    app.click("Relire");
    app.until_button("Appliquer");
    app.wait_until_idle();
    app.click_containing("Système Boutique en ligne / Notifications, supprimé");
    app.wait_until("opened", |a| a.in_transaction());
    app.wait_until("shown", |a| a.has("Supprimé dans cette transaction"));
}

#[test]
fn undoing_a_deletion_in_a_transaction_brings_the_element_back() {
    let mut app = App::shop(Options::default());
    begin(&mut app, "Essai");
    app.go_to("Notifications");
    app.click("Actions sur la sélection");
    app.click("Supprimer");
    assert!(!has_system(app.project(), "Notifications"));
    app.wait_until("still drawn", |a| {
        a.has("Supprimé dans") || a.has("Notifications, ")
    });
    app.shortcut(Modifiers::COMMAND, Key::Z);
    assert!(has_system(app.project(), "Notifications"));
    app.go_to("Notifications");
    assert_eq!(app.field("Nom").value().as_deref(), Some("Notifications"));
}

//! Parcours complets, comme un utilisateur : clavier, souris et noms accessibles.

mod common;

use archibald_app::{
    action::Action,
    settings::{Motion, Settings, WheelAction},
};
use archibald_core::{
    Command, Entity, EntityId, MetadataContent, NodeId, Passing, Project, System, TypeRef,
    Workspace,
};
use archibald_store::{Location, Store};
use common::{App, Options};
use egui::{Event, Key, Modifiers, OutputCommand, accesskit::Role, pos2};
use egui_kittest::kittest::Queryable;
use std::sync::atomic::Ordering;

const CTRL: Modifiers = Modifiers::COMMAND;

fn system<'a>(project: &'a Project, name: &str) -> &'a System {
    project.systems().find(|s| s.name == name).unwrap()
}

/// Écrit dans le fichier ouvert comme le ferait un autre programme.
fn edit_elsewhere(app: &App, edit: impl FnOnce(&mut Workspace)) {
    let location = Location::Sqlite(app.dir.path().join("Boutique.archibald"));
    let (mut store, snapshot) = Store::open(&location).unwrap();
    let mut workspace = Workspace::new(snapshot.project.clone());
    edit(&mut workspace);
    let mut changes = Vec::new();
    for after in workspace.project().entities() {
        let before = snapshot.project.entity(after.id());
        if before.as_ref() != Some(&after) {
            changes.push(archibald_core::Change {
                before,
                after: Some(after),
            });
        }
    }
    for before in snapshot.project.entities() {
        if workspace.project().entity(before.id()).is_none() {
            changes.push(archibald_core::Change {
                before: Some(before),
                after: None,
            });
        }
    }
    store
        .commit_to_main(&archibald_core::ChangeSet(changes))
        .unwrap();
}

#[test]
fn create_a_project_then_a_system() {
    let mut app = App::home(Options::default());
    app.click("Nouveau projet");
    app.field("Nom du projet").type_text("Atelier");
    app.wait_until_idle();
    let path = app.dir.path().join("Atelier.archibald");
    *app.files.0.lock().unwrap() = Some(path.clone());
    app.click("Parcourir…");
    app.button("Créer le projet").click();
    app.wait_until("project created", |a| a.harness.state().editor().is_some());
    app.wait_until_idle();
    assert!(path.is_file());

    app.shortcut(CTRL, Key::N);
    // Le nom du nouveau système est prêt à être tapé.
    app.harness
        .get_by(|n| n.is_focused())
        .type_text("Facturation");
    app.key(Key::Enter);
    let stored = app.stored("Atelier.archibald");
    assert_eq!(stored.name(), "Atelier");
    assert!(system(&stored, "Facturation").parent == Some(stored.root()));

    let settings = app.harness.state().settings();
    assert_eq!(settings.recents[0].name, "Atelier");
}

#[test]
fn renaming_is_one_undo_step_and_escape_restores() {
    let mut app = App::shop(Options::default());
    app.go_to("Paiement");
    app.fill("Nom", "Encaissement");
    app.key(Key::Enter);
    assert_eq!(
        app.stored("Boutique.archibald")
            .systems()
            .filter(|s| s.name == "Encaissement")
            .count(),
        1
    );

    app.fill("Nom", "Zut");
    app.key(Key::Escape);
    system(app.project(), "Encaissement");

    // Le nom du bouton suit le système vu par egui, comme dans l'application.
    let os = app.harness.ctx.os();
    app.click(&archibald_canvas::shortcut_text_for_os(
        os,
        "Annuler (Ctrl+Z)",
    ));
    system(app.project(), "Paiement");
    app.click(&archibald_canvas::shortcut_text_for_os(
        os,
        "Rétablir (Ctrl+Y)",
    ));
    system(app.project(), "Encaissement");
}

#[test]
fn text_being_typed_follows_its_element() {
    let mut app = App::shop(Options::default());
    app.go_to("Paiement");
    app.fill("Nom", "Caisse");
    // Aller ailleurs sans valider.
    app.go_to("Clients");
    system(app.project(), "Caisse");
    system(app.project(), "Clients");
    assert_eq!(app.field("Nom").value().as_deref(), Some("Clients"));
}

#[test]
fn attributes_are_added_from_the_keyboard() {
    let mut app = App::shop(Options::default());
    app.go_to("LigneCommande");
    let add = |app: &mut App, text: &str| {
        app.field("nom: Type").focus();
        app.harness.run();
        app.field("nom: Type").type_text(text);
        app.key(Key::Enter);
    };
    add(&mut app, "remise: Decimal");
    // Le champ garde le focus : on enchaîne.
    assert!(app.field("nom: Type").is_focused());
    add(&mut app, "fiche: Client");
    let project = app.stored("Boutique.archibald");
    let class = project
        .classes()
        .find(|c| c.name == "LigneCommande")
        .unwrap();
    let attributes = project.attributes_of(class.id);
    let names: Vec<_> = attributes.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["produit", "quantite", "remise", "fiche"]);
    assert_eq!(attributes[2].spec.ty, TypeRef::External("Decimal".into()));
    assert!(matches!(attributes[3].spec.ty, TypeRef::Class(_)));
    assert_eq!(attributes[3].spec.passing, Passing::Unspecified);
}

#[test]
fn an_automatic_dependency_is_announced() {
    let mut app = App::shop(Options::default());
    app.go_to("Client");
    app.field("nom: Type").focus();
    app.harness.run();
    app.field("nom: Type").type_text("favori: Produit");
    app.key(Key::Enter);
    assert!(app.has("Dépendance ajoutée"), "Clients now uses Catalogue");
}

#[test]
fn metadata_is_chosen_from_the_list() {
    let mut app = App::shop(Options::default());
    app.go_to("Paiement");
    app.harness
        .get_by_role_and_label(Role::ComboBox, "Criticité")
        .click();
    app.wait_until_idle();
    app.choose("Importante");
    let project = app.stored("Boutique.archibald");
    let payment = system(&project, "Paiement").id;
    let field = project
        .metadata_fields()
        .find(|f| f.name == "Criticité")
        .unwrap();
    let value = project.metadata_value(payment, field.id).unwrap();
    assert!(matches!(value.content, MetadataContent::Option(_)));
}

#[test]
fn search_opens_the_right_graph() {
    let mut app = App::shop(Options::default());
    app.go_to("stock");
    let editor = app.harness.state().editor().unwrap();
    assert_eq!(editor.graph, system(app.project(), "Catalogue").id);
    let stock = system(app.project(), "Stock").id;
    assert!(
        editor
            .canvas
            .selection
            .nodes
            .contains(&NodeId::System(stock))
    );
}

#[test]
fn export_is_saved_to_the_chosen_file() {
    let mut app = App::shop(Options::default());
    let path = app.dir.path().join("specs.md");
    *app.files.0.lock().unwrap() = Some(path.clone());
    app.shortcut(CTRL, Key::E);
    app.click("Enregistrer…");
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("Boutique en ligne") && text.contains("LigneCommande"));
    app.key(Key::Escape);
    assert!(!app.harness.state().editor().unwrap().has_dialog());
}

#[test]
fn a_failed_write_is_shown_and_retried() {
    let mut app = App::shop(Options::default());
    app.broken.store(true, Ordering::SeqCst);
    app.go_to("Paiement");
    app.fill("Nom", "Caisse");
    app.key(Key::Enter);
    assert!(app.has("changement n'est pas enregistré"));
    system(&app.stored("Boutique.archibald"), "Paiement");

    // Fermer prévient au lieu de perdre le travail.
    app.click("Plus d'actions");
    app.click("Fermer le projet");
    app.click("Rester et réessayer");
    app.wait_until("still failing", |a| a.has("pas enregistré"));

    app.broken.store(false, Ordering::SeqCst);
    app.click("Réessayer");
    app.wait_until("written", |a| !a.has("pas enregistré"));
    system(&app.stored("Boutique.archibald"), "Caisse");
}

#[test]
fn changes_made_elsewhere_appear_without_losing_the_place() {
    let mut app = App::shop(Options::default());
    app.go_to("Commande");
    let graph = app.harness.state().editor().unwrap().graph;
    edit_elsewhere(&app, |w| {
        let mut payment = system(w.project(), "Paiement").clone();
        payment.name = "Caisse".into();
        w.execute(Command::Update(payment.into())).unwrap();
    });
    app.wait_until("reloaded", |a| {
        a.project().systems().any(|s| s.name == "Caisse")
    });
    app.wait_until_idle();
    assert!(app.has("Projet mis à jour hors de cette fenêtre"));
    let editor = app.harness.state().editor().unwrap();
    assert_eq!(editor.graph, graph);
    assert_eq!(editor.canvas.selection.nodes.len(), 1);

    // Le système ouvert disparaît : on remonte.
    edit_elsewhere(&app, |w| {
        w.execute(Command::Delete(vec![EntityId::System(graph)]))
            .unwrap();
    });
    app.wait_until("went up", |a| {
        let editor = a.harness.state().editor().unwrap();
        editor.graph == a.project().root()
    });
}

#[test]
fn a_reload_waits_for_the_text_being_typed() {
    let mut app = App::shop(Options::default());
    app.go_to("Paiement");
    app.fill("Nom", "Caisse");
    edit_elsewhere(&app, |w| {
        let mut clients = system(w.project(), "Clients").clone();
        clients.name = "Comptes".into();
        w.execute(Command::Update(Entity::System(clients))).unwrap();
    });
    for _ in 0..40 {
        app.harness.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(app.field("Nom").value().as_deref(), Some("Caisse"));
    app.key(Key::Enter);
    app.wait_until("both changes are there", |a| {
        let names: Vec<_> = a.project().systems().map(|s| s.name.as_str()).collect();
        names.contains(&"Caisse") && names.contains(&"Comptes")
    });
}

#[test]
fn closing_a_dialog_gives_the_focus_back() {
    let mut app = App::shop(Options::default());
    app.go_to("Paiement");
    app.field("Nom").focus();
    app.harness.run();
    app.key(Key::F1);
    assert!(!app.field("Nom").is_focused());
    app.key(Key::Escape);
    assert!(app.field("Nom").is_focused());
}

/// Un lecteur d'écran actionne une case sans déplacer le focus : la saisie en cours est encore là.
#[test]
fn a_checkbox_does_not_undo_the_text_being_typed() {
    let mut app = App::shop(Options::default());
    app.go_to("Paiement");
    app.fill("Nom", "Caisse");
    let strict = app
        .harness
        .get_by_role_and_label(Role::CheckBox, "Strictes");
    strict.click_accesskit();
    app.wait_until_idle();
    app.key(Key::Enter);
    let stored = app.stored("Boutique.archibald");
    assert!(system(&stored, "Caisse").strict_dependencies);
}

/// Au clavier seul, valider un nom ou choisir un résultat ramène dans le graphe : sans cela, il
/// faudrait retraverser toute la barre d'outils.
#[test]
fn the_keyboard_comes_back_to_the_graph() {
    let mut app = App::shop(Options::default());
    app.go_to("Catalogue");
    app.key(Key::ArrowRight);
    let name = |app: &App| app.field("Nom").value();
    assert_eq!(name(&app).as_deref(), Some("Commandes"));

    app.key(Key::F2);
    app.field("Nom").type_text("Achats");
    app.key(Key::Enter);
    app.key(Key::ArrowLeft);
    assert_eq!(name(&app).as_deref(), Some("Catalogue"));
    assert!(app.project().systems().any(|s| s.name == "Achats"));

    // Les autres touches ne déplacent pas le focus : Tab continue dans l'inspecteur.
    app.key(Key::F2);
    app.key(Key::Tab);
    assert!(app.field("Responsabilité").is_focused());
}

#[test]
fn a_project_reopened_at_once_has_the_last_text_typed() {
    let mut app = App::shop(Options::default());
    app.go_to("Paiement");
    app.fill("Nom", "Caisse");
    app.click("Plus d'actions");
    app.button("Fermer le projet").click();
    app.wait_until("closed", |a| a.harness.state().editor().is_none());
    // L'accueil n'est dessiné qu'à l'image suivante.
    app.harness.step();
    app.click_containing("Boutique");
    app.wait_until("open again", |a| a.harness.state().editor().is_some());
    assert!(app.project().systems().any(|s| s.name == "Caisse"));
}

/// Sous macOS, un double-clic dans le Finder arrive à l'application déjà ouverte.
#[test]
fn a_file_opened_from_the_system_replaces_the_project_after_saving_it() {
    let mut app = App::shop(Options::default());
    let shop = app.dir.path().join("Boutique.archibald");
    let other = app.dir.path().join("Été.archibald");
    Store::create(&Location::Sqlite(other.clone()), &Project::new("Été")).unwrap();
    app.go_to("Paiement");
    app.fill("Nom", "Caisse");

    for file in [other, shop] {
        app.opened_files.push(file.clone());
        app.wait_until("the file opened", |a| {
            let editor = a.harness.state().editor();
            editor.is_some_and(|e| e.session.location == Location::Sqlite(file.clone()))
        });
    }
    assert!(app.project().systems().any(|s| s.name == "Caisse"));
}

/// Un lecteur d'écran lit le nom seul : dans une liste, il doit dire de quelle ligne il s'agit.
#[test]
fn repeated_fields_say_which_element_they_edit() {
    let mut app = App::shop(Options::default());
    let named = |app: &App, name: &str| app.harness.query_all_by_label(name).next().is_some();
    // La racine, affichée au départ, définit deux champs.
    assert!(named(&app, "Nom du champ Criticité"));
    assert!(named(&app, "Nom du champ Équipe"));
    assert!(!named(&app, "Nom du champ"));

    app.go_to("Commande");
    assert!(named(&app, "Nom de total"));
    assert!(named(&app, "Nom de lignes"));
    assert!(named(&app, "Nom de valider"));
    let inputs = app
        .harness
        .query_all_by(|n| n.role() == Role::TextInput && n.label().as_deref() == Some("Nom"));
    assert_eq!(inputs.count(), 1, "the class only");

    // Deux lignes dépliées à la fois : leurs détails doivent rester distincts à l'oreille.
    app.click("Déplier total");
    app.click("Déplier lignes");
    for name in ["total", "lignes"] {
        assert!(named(&app, &format!("Description de {name}")), "{name}");
        assert!(named(&app, &format!("Passage de {name}")), "{name}");
    }
    let bare = app
        .harness
        .query_all_by(|n| n.role() == Role::ComboBox && n.label().as_deref() == Some("Passage"));
    assert_eq!(bare.count(), 0);
    let combo = |label: &str| {
        let label = label.to_owned();
        app.harness
            .query_all_by(move |n| n.role() == Role::ComboBox && n.label() == Some(label.clone()))
            .count()
    };
    assert_eq!(combo("Passage de total"), 1);
}

/// Réglages par défaut d'un utilisateur : animations activées.
fn animated() -> Options {
    Options {
        settings: Settings::default(),
        ..Options::default()
    }
}

/// Moins de mouvement : choisi dans les réglages, gardé au prochain lancement, et les fenêtres
/// s'ouvrent alors sans transition.
#[test]
fn reduced_motion_is_kept_and_windows_open_at_once() {
    let mut app = App::home(animated());
    app.click("Réglages");
    app.click("Animations");
    app.choose("Réduites");
    assert_eq!(app.harness.state().settings().motion, Motion::Reduced);
    let saved = Settings::load(&app.dir.path().join("settings.toml"));
    assert_eq!(saved.motion, Motion::Reduced);
    app.harness.key_press(Key::F1);
    let steps = app.harness.run();
    assert!(steps <= 3, "no transition: {steps} images");
    assert!(app.has("Raccourcis clavier"));
}

/// Une souris à défilement fluide passe pour un pavé tactile : le réglage force le zoom, et il est
/// gardé au prochain lancement.
#[test]
fn wheel_choice_is_kept() {
    let mut app = App::home(Options::default());
    assert_eq!(app.harness.state().settings().wheel, WheelAction::Auto);
    app.click("Réglages");
    app.click("Molette de la souris");
    app.choose("Zoome");
    assert_eq!(app.harness.state().settings().wheel, WheelAction::Zoom);
    let saved = Settings::load(&app.dir.path().join("settings.toml"));
    assert_eq!(saved.wheel, WheelAction::Zoom);
}

/// Les animations accompagnent un changement puis s'arrêtent : au repos, plus aucune image.
#[test]
fn animations_end_and_nothing_runs_at_rest() {
    let mut app = App::home(animated());
    assert_eq!(app.harness.state().settings().motion, Motion::Full);
    app.harness.key_press(Key::F1);
    let steps = app.harness.run();
    assert!(
        steps > 5,
        "the window opens with a transition: {steps} images"
    );
    assert_eq!(app.harness.run(), 1, "nothing left running");
}

/// Copier un système, le coller dans un autre ; puis faire remonter un nœud en le lâchant sur le
/// chemin, en haut. Tout arrive sur le disque.
#[test]
fn nodes_are_copied_elsewhere_and_dragged_up_the_path() {
    let mut app = App::shop(Options::default());
    app.go_to("Stock");
    app.harness.event(Event::Copy);
    app.harness.step();
    let commands = &app.harness.output().platform_output.commands;
    let copied = commands.iter().find_map(|c| match c {
        OutputCommand::CopyText(text) => Some(text.clone()),
        _ => None,
    });
    let copied = copied.expect("texte copié");
    app.wait_until_idle();

    app.go_to("Commandes");
    app.key(Key::Enter);
    let orders = system(app.project(), "Commandes").id;
    assert_eq!(app.harness.state().editor().unwrap().graph, orders);
    app.harness.event(Event::Paste(copied));
    app.wait_until_idle();
    let stored = app.stored("Boutique.archibald");
    let stock = system(&stored, "Stock");
    let copy = stored.child_systems(orders).find(|s| s.name == "Stock");
    let copy = copy.expect("copie de Stock dans Commandes").clone();
    assert_ne!(copy.id, stock.id);
    assert_eq!(copy.description, stock.description);

    // La copie, encore choisie, remonte à la racine : son nom y est libre.
    let card = app.harness.get_by(|n| {
        let label = n.label().unwrap_or_default();
        label == "Système Stock" || label.starts_with("Système Stock,")
    });
    let from = card.rect().center();
    let crumb = app
        .harness
        .get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("Boutique en ligne"));
    let to = crumb.rect().center();
    app.harness.hover_at(from);
    app.harness.run();
    app.harness.drag_at(from);
    app.harness.run();
    for step in 1..=6 {
        let at = from + (to - from) * (step as f32 / 6.0);
        app.harness.hover_at(pos2(at.x, at.y));
        app.harness.run();
    }
    app.harness.drop_at(to);
    app.wait_until_idle();
    let stored = app.stored("Boutique.archibald");
    let moved = stored.system(copy.id).expect("toujours là");
    assert_eq!(moved.parent, Some(stored.root()));
    assert_eq!(
        app.harness.state().editor().unwrap().graph,
        orders,
        "on reste où l'on est"
    );
}

/// Une dépendance dit quels éléments elle met en jeu : ceux que l'application a trouvés, et ceux
/// que l'on choisit.
#[test]
fn a_dependency_is_linked_to_what_it_involves() {
    let mut app = App::shop(Options::default());
    let project = app.project();
    let orders = system(project, "Commandes").id;
    let catalog = system(project, "Catalogue").id;
    let dependency = (project.dependencies())
        .find(|d| (d.from, d.to) == (orders, catalog))
        .unwrap()
        .id;
    app.perform_and_wait(Action::Reveal(EntityId::Dependency(dependency)));
    let linked = |app: &App| {
        let project = app.stored("Boutique.archibald");
        let linked = &project.dependency(dependency).unwrap().linked;
        let names = linked.iter().map(|id| match id {
            EntityId::Attribute(id) => project.attribute(*id).unwrap().name.clone(),
            EntityId::Method(id) => project.method(*id).unwrap().name.clone(),
            other => panic!("{other:?}"),
        });
        names.collect::<Vec<_>>()
    };

    // Trouvés d'après les types : relier en un clic.
    app.click("Relier LigneCommande.produit");
    assert_eq!(linked(&app), ["produit"]);
    assert!(app.has("Ne plus relier LigneCommande.produit"));

    // N'importe quel autre, par la recherche.
    app.click("Relier un élément…");
    let search = app.harness.get_by_role(Role::TextInput);
    assert!(search.is_focused());
    search.type_text("prix");
    app.wait_until_idle();
    app.key(Key::Enter);
    let mut both = linked(&app);
    both.sort();
    assert_eq!(both, ["prix", "produit"]);

    app.click("Ne plus relier LigneCommande.produit");
    assert_eq!(linked(&app), ["prix"]);
    app.shortcut(CTRL, Key::Z);
    assert_eq!(linked(&app).len(), 2, "one step to undo");
}

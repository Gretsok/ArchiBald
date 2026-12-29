//! Les sons, de bout en bout : ce que l'utilisateur fait s'entend une fois, le reste jamais.

mod common;

use archibald_app::{
    action::{Action, PickerPurpose},
    settings::{Effects, Motion, Settings, ThemeChoice},
};
use archibald_core::{Command, Dependency, DependencyId, Entity, NodeId};
use archibald_i18n::Lang;
use archibald_sound::{Cue, Timbre};
use common::{App, Options, ai};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{
    SnapshotResults,
    kittest::{NodeT, Queryable},
};

const CTRL: Modifiers = Modifiers::COMMAND;
const CTRL_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);
const NONE: [Cue; 0] = [];

fn saved(app: &App) -> Settings {
    Settings::load(&app.dir.path().join("settings.toml"))
}

#[test]
fn creating_is_heard_once_and_typing_never() {
    let mut app = App::shop(Options::default());
    assert_eq!(app.take_cues(), NONE, "opening a project is silent");
    app.click("Nouveau système");
    assert_eq!(app.take_cues(), [Cue::Create]);
    app.harness.get_by(|n| n.is_focused()).type_text("Achats");
    app.key(Key::Enter);
    assert!(app.project().systems().any(|s| s.name == "Achats"));
    assert_eq!(app.take_cues(), NONE);
    app.shortcut(CTRL, Key::N);
    app.shortcut(CTRL_SHIFT, Key::N);
    assert_eq!(app.take_cues(), [Cue::Create, Cue::Create]);
    for (item, cue) in [
        ("Nouvelle action", Cue::CreateAction),
        ("Nouvelle tâche", Cue::CreateEntry),
        ("Nouvel appel HTTP", Cue::CreateExit),
    ] {
        app.menu("Autres nœuds", item);
        assert_eq!(app.take_cues(), [cue], "{item}");
    }
}

#[test]
fn linking_deleting_undoing_and_redoing() {
    let mut app = App::shop(Options::default());
    let from = ai::system(app.project(), "Paiement").id;
    app.perform_and_wait(Action::Pick(PickerPurpose::AddDependency { from }));
    app.harness.get_by(|n| n.is_focused()).type_text("Clients");
    app.wait_until_idle();
    let count = app.project().dependencies().count();
    app.key(Key::Enter);
    assert_eq!(app.project().dependencies().count(), count + 1);
    assert_eq!(app.take_cues(), [Cue::Link]);

    // La même encore : refusée.
    let to = ai::system(app.project(), "Clients").id;
    let again = Dependency {
        id: DependencyId::new(),
        from,
        to,
        description: String::new(),
        linked: Vec::new(),
    };
    let again = Command::Create(Entity::Dependency(again));
    app.perform_and_wait(Action::Execute(again));
    assert_eq!(app.take_cues(), [Cue::Refuse]);

    app.go_to("Notifications");
    app.key(Key::Delete);
    assert!(!app.project().systems().any(|s| s.name == "Notifications"));
    assert_eq!(app.take_cues(), [Cue::Delete]);

    app.shortcut(CTRL, Key::Z);
    app.shortcut(CTRL, Key::Y);
    app.shortcut(CTRL, Key::Z);
    app.shortcut(CTRL, Key::Z);
    let undone = [Cue::Undo, Cue::Redo, Cue::Undo, Cue::Undo];
    assert_eq!(app.take_cues(), undone);
    app.shortcut(CTRL, Key::Z);
    assert_eq!(app.take_cues(), [Cue::Refuse], "nothing left to undo");
}

#[test]
fn moving_into_a_system_drops() {
    let mut app = App::shop(Options::default());
    let node = NodeId::System(ai::system(app.project(), "Paiement").id);
    let orders = ai::system(app.project(), "Commandes").id;
    let into = archibald_canvas::move_into_system_command(app.project(), &[node], orders);
    app.perform_and_wait(Action::Execute(into));
    assert_eq!(ai::system(app.project(), "Paiement").parent, Some(orders));
    assert_eq!(app.take_cues(), [Cue::Drop]);
}

#[test]
fn going_in_and_out() {
    let mut app = App::shop(Options::default());
    app.go_to("Commandes");
    assert_eq!(app.take_cues(), NONE, "already in this graph");
    app.key(Key::Enter);
    assert_eq!(app.take_cues(), [Cue::Enter]);
    app.key(Key::Backspace);
    assert_eq!(app.take_cues(), [Cue::Leave]);
    // Un saut par la recherche, puis le fil d'Ariane.
    app.go_to("Stock");
    assert_eq!(app.take_cues(), [Cue::Enter]);
    app.click("Boutique en ligne");
    let editor = app.harness.state().editor().unwrap();
    assert_eq!(editor.graph, app.project().root());
    assert_eq!(app.take_cues(), [Cue::Leave]);
}

#[test]
fn a_read_only_project_refuses() {
    let mut app = App::old_shop(Options {
        lang: Lang::En,
        ..Options::default()
    });
    app.until_button("Open read-only");
    app.button("Open read-only").click();
    app.wait_until("project opened", |a| a.harness.state().editor().is_some());
    app.wait_until_idle();
    assert_eq!(app.take_cues(), NONE);
    app.shortcut(CTRL, Key::N);
    assert!(app.has("This project is read-only"));
    assert_eq!(app.take_cues(), [Cue::Refuse]);
}

#[test]
fn what_happens_elsewhere_is_silent() {
    let mut app = App::shop(Options::default());
    ai::edit_main(&app, |p| ai::delete(p, "Clients"));
    app.wait_until("reloaded", |a| {
        !a.project().systems().any(|s| s.name == "Clients")
    });
    app.wait_until_idle();
    assert!(app.has("hors de cette fenêtre"));
    ai::submit_returns(&app);
    app.wait_until("announced", |a| a.has("est prête à relire"));
    app.wait_until_idle();
    assert_eq!(app.take_cues(), NONE);
}

#[test]
fn an_applied_transaction_is_celebrated_once() {
    let mut shots = SnapshotResults::new();
    let mut app = App::shop(Options::default());
    ai::submit_returns(&app);
    app.wait_until("announced", |a| a.has("est prête à relire"));
    app.wait_until_idle();
    app.click("Relire");
    app.until_button("Appliquer");
    app.wait_until_idle();
    app.click("Appliquer");
    app.wait_until("applied", |a| {
        a.project().systems().any(|s| s.name == "Retours")
    });
    app.wait_until_idle();
    assert_eq!(app.take_cues(), [Cue::Done]);
    app.snapshot(&mut shots, "applied_fr_light");
}

#[test]
fn the_sound_is_cut_and_restored_from_the_keyboard() {
    let mut app = App::shop(Options::default());
    assert_eq!(app.tuning().volume, 50);
    app.shortcut(CTRL_SHIFT, Key::M);
    assert!(app.has("Son coupé"));
    assert!(!saved(&app).sound);
    assert_eq!(saved(&app).volume, 50, "kept for later");
    assert_eq!(app.tuning().volume, 0);
    app.shortcut(CTRL, Key::N);
    assert_eq!(app.take_cues(), NONE);

    app.shortcut(CTRL_SHIFT, Key::M);
    assert!(app.has("Son remis") && !app.has("Son coupé"));
    assert_eq!(app.tuning().volume, 50);
    assert!(saved(&app).sound);
    app.harness.run_steps(40);
    assert_eq!(app.take_cues(), [Cue::Create, Cue::Drop], "a sample");
}

#[test]
fn the_panel_answers_with_small_clicks() {
    let mut app = App::shop(Options::default());
    app.go_to("Paiement");
    app.take_all_cues();
    // Une case à cocher.
    let strict = app
        .harness
        .get_by_role_and_label(Role::CheckBox, "Strictes");
    strict.click();
    app.wait_until_idle();
    assert_eq!(app.take_all_cues(), [Cue::Toggle]);
    // Un champ : le toucher s'entend, y écrire non, le valider si.
    let name = app.harness.get_by_role_and_label(Role::TextInput, "Nom");
    name.click();
    app.wait_until_idle();
    assert_eq!(app.take_all_cues(), [Cue::Field]);
    app.harness.get_by(|n| n.is_focused()).type_text("ments");
    app.harness.run_steps(100);
    assert_eq!(app.take_all_cues(), NONE, "typing is silent");
    app.key(Key::Enter);
    assert!(app.project().systems().any(|s| s.name.contains("ments")));
    assert_eq!(app.take_all_cues(), [Cue::Confirm]);
    // Un bouton qui crée ne fait entendre que la création.
    app.click("Nouveau système");
    assert_eq!(app.take_all_cues(), [Cue::Create]);
}

#[test]
fn volume_and_tone_are_heard_when_chosen_and_kept() {
    let mut app = App::home(Options::default());
    let choose = |app: &mut App, choice: &str| {
        app.click("Réglages");
        app.click("Sons");
        app.choose(choice);
        app.harness.run_steps(40);
    };
    choose(&mut app, "75");
    assert_eq!(app.take_cues(), [Cue::Create, Cue::Drop]);
    choose(&mut app, "Verre");
    assert_eq!(app.take_cues(), [Cue::Create, Cue::Drop]);
    let tuning = app.tuning();
    assert_eq!((tuning.volume, tuning.timbre), (75, Timbre::Glass));
    choose(&mut app, "Coupés");
    assert_eq!(app.take_cues(), NONE);
    let kept = saved(&app);
    assert_eq!(
        (kept.sound, kept.volume, kept.timbre),
        (false, 75, Timbre::Glass)
    );
    // Choisir un volume remet le son.
    choose(&mut app, "25");
    assert_eq!(app.take_cues(), [Cue::Create, Cue::Drop]);
    assert_eq!(app.tuning().volume, 25);
}

#[test]
fn the_first_open_project_asks_once_whether_to_keep_the_sound() {
    let mut shots = SnapshotResults::new();
    let first = || Options {
        first_launch: true,
        ..Options::default()
    };
    // L'accueil ne demande rien, et se tait en attendant.
    let mut app = App::home(first());
    app.click("Réglages");
    assert!(!app.has("Avec ou sans le son"));
    assert_eq!(app.take_all_cues(), NONE);

    let mut app = App::shop(first());
    app.wait_until_idle();
    app.snapshot(&mut shots, "sound_question_fr_light");
    assert_eq!(app.take_all_cues(), NONE);
    assert!(!saved(&app).sound_question_answered);
    app.click("Garder les sons");
    app.harness.run_steps(40);
    assert_eq!(app.take_cues(), [Cue::Create, Cue::Drop], "a sample");
    let kept = saved(&app);
    assert!(kept.sound && kept.sound_question_answered);
    assert!(!app.has("Avec ou sans le son"));

    let mut app = App::shop(first());
    app.click("Couper les sons");
    app.harness.run_steps(40);
    assert_eq!(app.take_all_cues(), NONE);
    let muted = saved(&app);
    assert!(!muted.sound && muted.sound_question_answered);

    // Fermer sans choisir garde les sons.
    let mut app = App::shop(first());
    app.key(Key::Escape);
    let kept = saved(&app);
    assert!(kept.sound && kept.sound_question_answered);
}

#[test]
fn tuning_the_sound_from_the_home_screen_is_already_an_answer() {
    let mut app = App::home(Options {
        first_launch: true,
        ..Options::default()
    });
    app.click("Réglages");
    app.click("Sons");
    app.choose("Verre");
    assert!(saved(&app).sound_question_answered);
    app.harness.run_steps(40);
    assert_eq!(app.take_cues(), [Cue::Create, Cue::Drop]);
}

#[test]
fn effects_are_chosen_and_wait_for_animations() {
    let mut app = App::home(Options {
        settings: Settings::default(),
        ..Options::default()
    });
    app.click("Réglages");
    app.click("Effets du graphe");
    app.choose("Généreux");
    assert_eq!(saved(&app).effects, Effects::Generous);

    app.click("Réglages");
    app.click("Animations");
    app.choose("Réduites");
    assert_eq!(saved(&app).motion, Motion::Reduced);
    app.click("Réglages");
    app.click("Effets du graphe");
    assert!(app.has("les animations sont réduites"));
    let none = app
        .harness
        .get_by_role_and_label(Role::RadioButton, "Aucun");
    assert!(none.accesskit_node().is_disabled());
}

#[test]
fn menus() {
    let mut shots = SnapshotResults::new();
    for (lang, theme, name) in [
        (Lang::Fr, ThemeChoice::Light, "fr_light"),
        (Lang::En, ThemeChoice::Dark, "en_dark"),
    ] {
        for (menu, shot) in [("app.sounds", "sounds"), ("app.effects", "effects")] {
            let mut app = App::shop(Options {
                lang,
                theme,
                ..Options::default()
            });
            app.click(lang.tr("bar.more"));
            app.click(lang.tr(menu));
            app.snapshot(&mut shots, &format!("menu_{shot}_{name}"));
        }
    }
}

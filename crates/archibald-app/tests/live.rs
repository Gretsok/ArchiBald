//! Les changements d'une IA ou d'un autre poste, rejoués sous les yeux de l'utilisateur.

mod common;

use archibald_app::{
    action::{Action, PickerPurpose},
    replay::Replay,
    settings::{Motion, OutsideChangesDisplay, ReplaySpeed, Settings, ThemeChoice},
};
use archibald_canvas::{
    CanvasInput, CanvasState, EffectsIntensity, Selection, WheelMode, theme::Palette,
};
use archibald_core::*;
use archibald_i18n::Lang;
use archibald_sound::Cue;
use archibald_store::{Signature, Store, TransactionId};
use common::{App, Options, ai};
use egui::{Key, Modifiers, PointerButton, Pos2, accesskit::Role, vec2};
use egui_kittest::{
    Harness, SnapshotOptions, SnapshotResults,
    kittest::{NodeT, Queryable},
};
use std::collections::{HashMap, HashSet};

const CTRL_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);

fn options() -> Options {
    Options {
        settings: Settings {
            motion: Motion::Full,
            ..Settings::default()
        },
        ..Options::default()
    }
}

/// L'IA est annoncée, mais on ne la rejoint qu'à la demande.
fn options_without_following() -> Options {
    let mut options = options();
    options.settings.follow_ai = false;
    options
}

/// L'application connaît la liste des transactions : la suivante sera nouvelle.
fn wait_until_transactions_are_known(app: &mut App) {
    app.harness.run_steps(20);
    std::thread::sleep(std::time::Duration::from_millis(100));
    app.harness.run_steps(5);
}

fn replay(app: &App) -> &Replay {
    app.harness.state().editor().unwrap().replay()
}

fn displayed(app: &App) -> &Project {
    app.harness.state().editor().unwrap().displayed_project()
}

fn open_graph(app: &App) -> SystemId {
    app.harness.state().editor().unwrap().graph
}

fn perform_and_step(app: &mut App, action: Action) {
    app.perform(action);
    app.harness.run_steps(2);
}

fn click_and_step(app: &mut App, name: &str) {
    app.button(name).click();
    app.harness.run_steps(3);
}

fn has(project: &Project, name: &str) -> bool {
    project.systems().any(|s| s.name == name)
}

fn system_named(parent: SystemId, name: &str, at: (f32, f32)) -> System {
    System::new(Some(parent), name, Position::new(at.0, at.1))
}

/// Ce qu'une suite de commandes change à ce projet, en un seul commit.
fn changes_of(project: &Project, commands: Vec<Command>) -> ChangeSet {
    let mut workspace = Workspace::new(project.clone());
    workspace.execute(Command::Batch(commands)).unwrap()
}

/// Un autre poste ajoute ces systèmes à la racine.
fn add_elsewhere(app: &App, names: &[&str]) {
    ai::edit_main(app, |p| {
        let systems = (0..).zip(names).map(|(i, name)| {
            let at = (300.0 * i as f32, 620.0);
            Command::Create(system_named(p.root(), name, at).into())
        });
        changes_of(p, systems.collect())
    });
}

fn wait_until_playing(app: &mut App) {
    app.wait_until("a replay starts", |a| {
        replay(a).is_playing() && replay(a).shows_bar()
    });
}

fn wait_until_result(app: &mut App) {
    app.wait_until("the replay ends", |a| !replay(a).is_playing());
}

/// La transaction d'une IA, commit par commit.
struct AiWork {
    store: Store,
    id: TransactionId,
    commits: i64,
    workspace: Workspace,
    by: Signature,
}

impl AiWork {
    fn begin(app: &App) -> Self {
        let mut store = ai::store(app);
        let by = Signature {
            author: "Claude".into(),
            by_ai: true,
            message: "Facturation".into(),
        };
        let snapshot = store.begin_transaction(&by).unwrap();
        Self {
            store,
            id: snapshot.transaction.id,
            commits: 0,
            workspace: Workspace::new(snapshot.project),
            by,
        }
    }

    fn commit(&mut self, command: Command) {
        let changes = self.workspace.execute(command).unwrap();
        let done = self
            .store
            .commit_to_transaction(self.id, self.commits, &changes, &self.by)
            .unwrap();
        self.commits = done.commits;
    }

    fn create(&mut self, name: &str, at: (f32, f32)) -> SystemId {
        let system = system_named(self.workspace.project().root(), name, at);
        let id = system.id;
        self.commit(Command::Create(system.into()));
        id
    }
}

#[test]
fn changes_compose_step_by_step_while_the_project_is_already_there() {
    let mut app = App::shop(options());
    app.take_cues();
    add_elsewhere(&app, &["Un", "Deux", "Trois"]);
    app.wait_until("held back", |a| replay(a).is_playing());
    assert!(has(app.project(), "Trois"), "the real project never waits");
    assert!(!has(displayed(&app), "Un"), "no flash of the result");
    let mut seen = Vec::new();
    for _ in 0..1000 {
        app.harness.step();
        let now: Vec<_> = ["Un", "Deux", "Trois"]
            .map(|n| has(displayed(&app), n))
            .into();
        if seen.last() != Some(&now) {
            seen.push(now);
        }
        if replay(&app).shows_bar() && !replay(&app).is_playing() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(
        seen,
        [
            [false, false, false],
            [true, false, false],
            [true, true, false],
            [true, true, true],
        ]
    );
    app.harness.run_steps(2);
    let create = Cue::Create;
    let heard = app.take_cues();
    // La dernière étape et la fin tombent ensemble : une image ne fait entendre qu'un son.
    assert_eq!(heard, [create, create, Cue::Done]);
    assert!(app.has("Tout est à jour"));
    assert!(!app.has("hors de cette fenêtre"), "the bar says it");
    app.wait_until("the bar leaves", |a| !replay(a).shows_bar());
    app.harness.run_steps(5);
    assert!(!app.has("Tout est à jour"));
    assert!(!app.has("hors de cette fenêtre"));
}

#[test]
fn pausing_changing_speed_and_skipping() {
    let mut app = App::shop(options());
    add_elsewhere(&app, &["Un", "Deux", "Trois", "Quatre", "Cinq", "Six"]);
    app.wait_until("first step", |a| replay(a).played_count() == 1);
    click_and_step(&mut app, "Pause");
    app.harness.run_steps(200);
    assert_eq!(replay(&app).played_count(), 1);
    assert!(app.has("1 sur 6 changements · en pause"));

    app.harness
        .get_by_role_and_label(Role::RadioButton, "×4")
        .click();
    app.harness.run_steps(3);
    assert_eq!(replay(&app).speed(), ReplaySpeed::Quadruple);
    let saved = Settings::load(&app.dir.path().join("settings.toml"));
    assert_eq!(saved.live_speed, ReplaySpeed::Quadruple);

    app.harness.key_press_modifiers(CTRL_SHIFT, Key::L);
    app.harness.run_steps(35);
    let done = replay(&app).played_count();
    assert!((3..=4).contains(&done), "{done}");
    app.take_cues();
    click_and_step(&mut app, "Passer");
    assert!(!replay(&app).is_playing());
    assert!(has(displayed(&app), "Six"));
    assert_eq!(app.take_cues(), [Cue::Done]);
    assert_eq!(displayed(&app), app.project());
}

#[test]
fn skipping_brings_everything_that_arrived_into_view() {
    let mut app = App::shop(options());
    ai::edit_main(&app, |p| {
        let far = [("Un", 620.0), ("Deux", 800.0), ("Trois", 980.0)];
        let systems =
            far.map(|(name, y)| Command::Create(system_named(p.root(), name, (0.0, y)).into()));
        changes_of(p, systems.into())
    });
    wait_until_playing(&mut app);
    app.until_button("Passer");
    click_and_step(&mut app, "Passer");
    app.harness.run_steps(60);
    let bar = app.harness.get_by_label_contains("Tout est à jour").rect();
    for name in ["Un", "Deux", "Trois"] {
        let rect = app
            .harness
            .get_by_label_contains(&format!("Système {name}"))
            .rect();
        assert!(rect.bottom() <= bar.top(), "{name} : {rect:?} / {bar:?}");
    }
}

#[test]
fn a_second_batch_joins_the_first() {
    let mut app = App::shop(options());
    add_elsewhere(&app, &["Un", "Deux", "Trois"]);
    app.wait_until("first step", |a| replay(a).played_count() == 1);
    add_elsewhere(&app, &["Quatre", "Cinq"]);
    app.wait_until("five in all", |a| replay(a).changes().len() == 5);
    assert!(replay(&app).is_playing());
    assert!(!has(displayed(&app), "Cinq"));
    wait_until_result(&mut app);
    assert!(has(displayed(&app), "Cinq"));
    assert_eq!(replay(&app).played_count(), 5);
}

#[test]
fn a_change_made_meanwhile_goes_to_the_result_first_and_nothing_is_lost() {
    let mut app = App::shop(options());
    add_elsewhere(&app, &["Un", "Deux", "Trois"]);
    wait_until_playing(&mut app);
    let mine = system_named(app.project().root(), "Le mien", (900.0, 0.0));
    perform_and_step(&mut app, Action::Execute(Command::Create(mine.into())));
    assert!(!replay(&app).is_playing());
    app.wait_until_idle();
    for name in ["Un", "Deux", "Trois", "Le mien"] {
        assert!(has(app.project(), name), "{name}");
        assert!(has(&app.stored("Boutique.archibald"), name), "{name}");
    }
}

#[test]
fn a_command_that_would_overwrite_unseen_changes_is_refused() {
    let mut app = App::shop(options());
    let mut payment = ai::system(app.project(), "Paiement");
    ai::edit_main(&app, |p| ai::rename(p, "Paiement", "Encaissement"));
    wait_until_playing(&mut app);
    payment.description = "Préparé sur la scène".into();
    perform_and_step(&mut app, Action::Execute(Command::Update(payment.into())));
    assert!(has(app.project(), "Encaissement"));
    assert!(!replay(&app).is_playing());
    app.harness.run_steps(2);
    assert!(app.has("Refaites ce geste"));
}

#[test]
fn other_requests_act_on_the_real_project() {
    for action in [
        Action::Undo,
        Action::NewSystem,
        Action::ShowExport,
        Action::ShowHistory,
        Action::ShowBoundary,
        Action::ShowModels,
        Action::AskNewTransaction,
    ] {
        let mut app = App::shop(options());
        add_elsewhere(&app, &["Un", "Deux", "Trois"]);
        wait_until_playing(&mut app);
        perform_and_step(&mut app, action.clone());
        assert!(!replay(&app).is_playing(), "{action:?}");
        assert!(has(app.project(), "Trois"), "{action:?}");
    }
}

#[test]
fn looking_at_a_block_pauses_and_editing_it_goes_to_the_result() {
    let mut app = App::shop(options());
    add_elsewhere(&app, &["Un", "Deux", "Trois"]);
    wait_until_playing(&mut app);
    app.harness
        .get_by_label_contains("Système Clients")
        .click_accesskit();
    app.harness.run_steps(3);
    assert!(replay(&app).is_playing() && replay(&app).is_paused());
    assert_eq!(app.field("Nom").value().as_deref(), Some("Clients"));

    app.field("Nom").click();
    app.harness.run_steps(3);
    assert!(!replay(&app).is_playing());
    app.harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    app.field("Nom").type_text("Comptes");
    app.harness.key_press(Key::Enter);
    app.wait_until_idle();
    assert!(has(app.project(), "Comptes") && has(app.project(), "Trois"));
}

#[test]
fn the_view_turns_to_the_graph_that_changes_unless_the_user_leads() {
    let mut app = App::shop(options());
    let root = app.project().root();
    let outer = system_named(root, "Facturation", (0.0, 620.0));
    let inside = outer.id;
    ai::edit_main(&app, |p| {
        let inner =
            ["A", "B", "C"].map(|n| Command::Create(system_named(inside, n, (0.0, 0.0)).into()));
        let mut commands = vec![Command::Create(outer.into())];
        commands.extend(inner);
        changes_of(p, commands)
    });
    wait_until_playing(&mut app);
    assert_eq!(open_graph(&app), root);
    app.wait_until("it turns", |a| open_graph(a) == inside);
    assert!(!has(displayed(&app), "A"), "opened before A arrives");
    assert!(app.harness.query_by_label("Suivre").is_none());

    perform_and_step(&mut app, Action::OpenGraph(root));
    app.harness.run_steps(100);
    assert_eq!(open_graph(&app), root, "no longer follows");
    assert!(replay(&app).is_playing());
    click_and_step(&mut app, "Suivre");
    assert_eq!(open_graph(&app), inside);
}

#[test]
fn a_deleted_open_graph_is_left_without_a_fuss() {
    let mut app = App::shop(options());
    let gone = ai::system(app.project(), "Paiement").id;
    perform_and_step(&mut app, Action::OpenGraph(gone));
    ai::edit_main(&app, |p| ai::delete(p, "Paiement"));
    wait_until_playing(&mut app);
    wait_until_result(&mut app);
    app.harness.run_steps(3);
    assert_eq!(open_graph(&app), app.project().root());
    assert!(!has(displayed(&app), "Paiement"));
}

#[test]
fn watching_an_ai_starts_from_the_base_and_goes_on() {
    let mut app = App::shop(options_without_following());
    wait_until_transactions_are_known(&mut app);
    let mut work = AiWork::begin(&app);
    work.create("Facturation", (0.0, 620.0));
    app.wait_until("announced", |a| a.has("L'IA travaille sur « Facturation »"));
    assert!(!app.in_transaction());
    work.create("Relances", (300.0, 620.0));
    work.commit(Command::Delete(vec![EntityId::System(
        ai::system(work.workspace.project(), "Notifications").id,
    )]));
    click_and_step(&mut app, "Regarder en direct");
    app.wait_until("inside", App::in_transaction);
    wait_until_playing(&mut app);
    assert!(!has(displayed(&app), "Facturation"), "from the very start");
    assert!(has(displayed(&app), "Notifications"));
    assert!(app.has("0 sur 3 changements") || replay(&app).changes().len() > 3);
    app.wait_until("played", |a| has(displayed(a), "Facturation"));

    work.create("Avoirs", (600.0, 620.0));
    app.wait_until("goes on", |a| has(displayed(a), "Avoirs"));
    wait_until_result(&mut app);
    app.wait_until_idle();
    assert!(!has(app.project(), "Notifications"));
    assert!(has(displayed(&app), "Notifications"), "shown as removed");
    assert_eq!(
        app.harness
            .query_all_by_label_contains("travaille sur")
            .count(),
        0
    );
}

#[test]
fn the_ai_is_announced_once_per_transaction() {
    let mut app = App::shop(options_without_following());
    std::thread::sleep(std::time::Duration::from_millis(100));
    app.harness.run_steps(5);
    let mut work = AiWork::begin(&app);
    work.create("Facturation", (0.0, 620.0));
    app.wait_until("announced", |a| a.has("travaille sur"));
    // Un message à action reste quatorze secondes.
    app.harness.run_steps(1500);
    assert!(!app.has("travaille sur"));
    work.create("Relances", (300.0, 620.0));
    for _ in 0..40 {
        app.harness.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!app.has("travaille sur"));
}

#[test]
fn direct_or_reduced_shows_the_result_at_once_and_keeps_the_list() {
    let direct = Settings {
        live: OutsideChangesDisplay::Direct,
        ..Settings::default()
    };
    let reduced = Settings {
        motion: Motion::Reduced,
        ..Settings::default()
    };
    for settings in [direct, reduced] {
        let mut app = App::shop(Options {
            settings,
            ..Options::default()
        });
        app.take_cues();
        add_elsewhere(&app, &["Un", "Deux"]);
        app.wait_until("reloaded", |a| has(displayed(a), "Deux"));
        assert!(!replay(&app).is_playing());
        app.wait_until("announced", |a| a.has("hors de cette fenêtre"));
        assert!(!replay(&app).shows_bar());
        assert_eq!(app.take_cues(), []);
        app.menu("Plus d'actions", "Derniers changements reçus");
        assert!(app.has("Deux, ajouté, fait"));
        click_and_step(&mut app, "Fermer la liste des changements");
        assert!(!app.has("Deux, ajouté, fait"));
    }
}

#[test]
fn the_list_leads_to_what_is_done() {
    let mut app = App::shop(options());
    add_elsewhere(&app, &["Un", "Deux", "Trois"]);
    app.wait_until("first step", |a| replay(a).played_count() == 1);
    click_and_step(&mut app, "Liste");
    assert!(app.has("Deux, ajouté, en cours") && app.has("Trois, ajouté, à venir"));
    click_and_step(&mut app, "Un, ajouté, fait");
    assert!(replay(&app).is_paused());
    assert_eq!(app.field("Nom").value().as_deref(), Some("Un"));
    assert!(app.has("Suivre"));
}

#[test]
fn searching_finds_only_what_is_there_and_holds_the_rest() {
    let mut app = App::shop(options());
    add_elsewhere(&app, &["Un", "Deux", "Trois"]);
    app.wait_until("first step", |a| replay(a).played_count() == 1);
    perform_and_step(&mut app, Action::Pick(PickerPurpose::Search));
    app.harness.run_steps(200);
    assert_eq!(replay(&app).played_count(), 1);
    // Un point à revoir peut mener à ce qui n'est pas encore arrivé : le résultat d'abord.
    app.harness.key_press(Key::Escape);
    app.harness.run_steps(3);
    let three = ai::system(app.project(), "Trois").id;
    perform_and_step(&mut app, Action::Reveal(EntityId::System(three)));
    assert!(!replay(&app).is_playing());
    let node = NodeId::System(three);
    let editor = app.harness.state().editor().unwrap();
    assert!(editor.canvas.selection.nodes.contains(&node));
}

#[test]
fn the_ai_is_followed_without_a_click() {
    let mut app = App::shop(options());
    wait_until_transactions_are_known(&mut app);
    let mut work = AiWork::begin(&app);
    work.create("Facturation", (0.0, 620.0));
    app.wait_until("inside", App::in_transaction);
    wait_until_playing(&mut app);
    assert!(!has(displayed(&app), "Facturation"), "from the very start");
    assert!(!app.has("travaille sur"));
    wait_until_result(&mut app);
    assert!(has(displayed(&app), "Facturation"));

    // Partir, c'est refuser : la suite de cette transaction ne ramène pas.
    perform_and_step(&mut app, Action::SwitchVersion(None));
    app.wait_until("back", |a| !a.in_transaction());
    work.create("Relances", (300.0, 620.0));
    app.harness.run_steps(400);
    wait_until_transactions_are_known(&mut app);
    assert!(!app.in_transaction());

    // Une autre transaction, si.
    AiWork::begin(&app).create("Stock", (600.0, 620.0));
    app.wait_until("inside again", App::in_transaction);
}

#[test]
fn the_next_transaction_of_the_ai_is_followed_too() {
    let mut app = App::shop(options());
    wait_until_transactions_are_known(&mut app);
    AiWork::begin(&app).create("Facturation", (0.0, 620.0));
    app.wait_until("first", |a| has(displayed(a), "Facturation"));
    AiWork::begin(&app).create("Stock", (600.0, 620.0));
    app.wait_until("second", |a| has(displayed(a), "Stock"));
}

#[test]
fn a_transaction_ready_for_review_waits_for_the_end_of_the_replay() {
    let mut app = App::shop(options());
    wait_until_transactions_are_known(&mut app);
    let mut work = AiWork::begin(&app);
    work.create("Facturation", (0.0, 620.0));
    work.create("Relances", (300.0, 620.0));
    work.store.submit_transaction(work.id).unwrap();
    app.wait_until("inside", App::in_transaction);
    wait_until_playing(&mut app);
    while replay(&app).shows_bar() {
        assert!(!app.has("prête à relire"));
        app.harness.step();
    }
    app.wait_until("announced", |a| a.has("prête à relire"));
}

#[test]
fn with_reduced_motion_the_ai_is_followed_to_its_result() {
    let mut options = Options::default();
    options.settings.follow_ai = true;
    let mut app = App::shop(options);
    wait_until_transactions_are_known(&mut app);
    AiWork::begin(&app).create("Facturation", (0.0, 620.0));
    app.wait_until("inside", App::in_transaction);
    app.harness.run_steps(3);
    assert!(!replay(&app).is_playing());
    assert!(has(displayed(&app), "Facturation"));
    assert!(app.has("Vous suivez l'IA : « Facturation »"));
}

#[test]
fn a_busy_user_is_not_taken_away() {
    let mut app = App::shop(options());
    wait_until_transactions_are_known(&mut app);
    perform_and_step(&mut app, Action::ShowExport);
    AiWork::begin(&app).create("Facturation", (0.0, 620.0));
    app.wait_until("announced", |a| a.has("travaille sur"));
    app.harness.run_steps(300);
    assert!(!app.in_transaction());
    app.harness.key_press(Key::Escape);
    app.harness.run_steps(30);
    assert!(!app.in_transaction(), "not right under the hands");
    app.wait_until("then followed", App::in_transaction);
}

#[test]
fn a_transaction_of_ones_own_is_not_left() {
    let mut app = App::shop(options());
    wait_until_transactions_are_known(&mut app);
    perform_and_step(&mut app, Action::BeginTransaction("À moi".into()));
    app.wait_until("inside", App::in_transaction);
    AiWork::begin(&app).create("Facturation", (0.0, 620.0));
    app.wait_until("announced", |a| a.has("travaille sur"));
    app.harness.run_steps(600);
    assert!(!has(app.project(), "Facturation"));
}

#[test]
fn without_replay_the_ai_is_joined_where_it_is() {
    let mut app = App::shop(Options {
        settings: Settings {
            live: OutsideChangesDisplay::Direct,
            motion: Motion::Full,
            follow_ai: false,
            ..Settings::default()
        },
        ..Options::default()
    });
    std::thread::sleep(std::time::Duration::from_millis(100));
    app.harness.run_steps(5);
    AiWork::begin(&app).create("Facturation", (0.0, 620.0));
    app.until_button("Ouvrir");
    app.harness.run_steps(80);
    click_and_step(&mut app, "Ouvrir");
    app.wait_until("inside", App::in_transaction);
    assert!(has(displayed(&app), "Facturation"));
    assert!(!replay(&app).is_playing());
}

#[test]
fn a_roomy_graph_opens_the_list_by_itself() {
    let mut app = App::shop(Options {
        size: [1600.0, 900.0],
        ..options()
    });
    add_elsewhere(&app, &["Un", "Deux", "Trois"]);
    wait_until_playing(&mut app);
    app.harness.run_steps(2);
    assert!(app.has("Trois, ajouté, à venir"));
    click_and_step(&mut app, "Fermer la liste des changements");
    assert!(!app.has("Trois, ajouté, à venir"));
}

/// Tire de `from` à `to` et relâche.
fn drag(app: &mut App, from: Pos2, to: Pos2) {
    app.harness.hover_at(from);
    app.harness.run_steps(2);
    app.harness.drag_at(from);
    app.harness.run_steps(2);
    for i in 1..=8 {
        app.harness.hover_at(from + (to - from) * (i as f32 / 8.0));
        app.harness.run_steps(2);
    }
    app.harness.event(egui::Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    app.harness.run_steps(3);
}

#[test]
fn putting_a_block_down_is_heard_once_wherever_it_lands() {
    let mut app = App::shop(options());
    let at = |app: &App, name: &str| app.harness.get_by_label_contains(name).rect().center();
    let block = at(&app, "Système Clients");
    app.take_cues();
    let before = app.project().clone();
    drag(&mut app, block, block + vec2(3.0, 40.0));
    assert_ne!(*app.project(), before);
    assert_eq!(app.take_cues(), [Cue::Drop]);

    // Un aller-retour : rien ne change, mais le bloc se repose.
    let before = app.project().clone();
    let block = at(&app, "Système Clients");
    app.harness.hover_at(block);
    app.harness.run_steps(2);
    app.harness.drag_at(block);
    app.harness.run_steps(2);
    app.harness.hover_at(block + vec2(0.0, 60.0));
    app.harness.run_steps(3);
    drag_end(&mut app, block);
    assert_eq!(*app.project(), before);
    assert_eq!(app.take_cues(), [Cue::Drop]);

    let (block, into) = (at(&app, "Système Clients"), at(&app, "Système Paiement"));
    drag(&mut app, block, into);
    let parent = ai::system(app.project(), "Clients").parent;
    assert_eq!(parent, Some(ai::system(app.project(), "Paiement").id));
    assert_eq!(app.take_cues(), [Cue::Drop]);
}

fn drag_end(app: &mut App, at: Pos2) {
    app.harness.hover_at(at);
    app.harness.run_steps(2);
    app.harness.event(egui::Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    app.harness.run_steps(3);
}

/// Un projet où tout ce que le modèle sait dire est présent.
fn project_with_everything() -> Project {
    let mut workspace = Workspace::new(Project::new("Tout"));
    let root = workspace.project().root();
    let mut add = |entity: Entity| {
        workspace.execute(Command::Create(entity)).unwrap();
    };
    let shop = system_named(root, "Boutique", (0.0, 0.0));
    let office = system_named(root, "Bureau", (400.0, 0.0));
    add(shop.clone().into());
    add(office.clone().into());
    let mut leaves = Vec::new();
    for (i, kind) in archibald_app::kinds::ALL_SYSTEM_KINDS
        .into_iter()
        .enumerate()
    {
        if kind == SystemKind::Reference {
            continue;
        }
        let mut node = system_named(shop.id, &format!("{kind:?}"), (300.0 * i as f32, 0.0));
        node.kind = kind;
        node.route = "/x/{id}".into();
        node.schedule = "0 2 * * *".into();
        node.destination = "client".into();
        leaves.push(node.id);
        add(node.into());
    }
    let mut reference = system_named(office.id, "Renvoi", (0.0, 0.0));
    reference.kind = SystemKind::Reference;
    reference.target = Some(leaves[3]);
    add(reference.into());
    for pair in leaves.windows(2) {
        add(link(pair[0], pair[1]).into());
    }
    add(link(shop.id, office.id).into());
    let mut classes = Vec::new();
    let kinds = [
        ClassKind::Class,
        ClassKind::Struct,
        ClassKind::Enumeration,
        ClassKind::Interface,
        ClassKind::Trait,
    ];
    for (i, kind) in kinds.into_iter().enumerate() {
        let at = Position::new(300.0 * i as f32, 400.0);
        let mut class = Class::new(shop.id, format!("{kind:?}"), at);
        class.kind = kind;
        classes.push(class.id);
        add(class.into());
    }
    // Un type imbriqué qui vise une classe racontée plus tard.
    let last = TypeRef::Class(classes[4]);
    let list = TypeRef::List(Box::new(last));
    let map = TypeRef::Map(Box::new(TypeRef::External("Id".into())), Box::new(list));
    let spec = TypeSpec {
        ty: map,
        passing: Passing::Reference,
    };
    let text = String::new;
    for (i, class) in classes.iter().enumerate() {
        add(Entity::Attribute(Attribute {
            id: AttributeId::new(),
            class: *class,
            name: format!("a{i}"),
            description: text(),
            comment: text(),
            spec: spec.clone(),
            order: 0,
        }));
    }
    let method = MethodId::new();
    add(Entity::Method(Method {
        id: method,
        class: classes[0],
        name: "chercher".into(),
        description: text(),
        comment: text(),
        order: 0,
    }));
    add(Entity::Parameter(Parameter {
        id: ParameterId::new(),
        method,
        name: "clé".into(),
        description: text(),
        comment: text(),
        spec: spec.clone(),
        order: 0,
    }));
    add(Entity::ReturnValue(ReturnValue {
        method,
        description: text(),
        comment: text(),
        spec: spec.clone(),
    }));
    for direction in [IoDirection::Input, IoDirection::Output] {
        add(Entity::IoValue(IoValue {
            id: IoValueId::new(),
            owner: leaves[3],
            direction,
            name: "valeur".into(),
            description: text(),
            comment: text(),
            spec: spec.clone(),
            order: 0,
        }));
    }
    let option = MetadataOption {
        id: MetadataOptionId::new(),
        label: "Haute".into(),
    };
    let field = |scope, kind| MetadataField {
        id: MetadataFieldId::new(),
        owner: root,
        name: "Priorité".into(),
        description: text(),
        kind,
        scope,
        required: true,
        order: 0,
    };
    let given = field(
        MetadataScope::Descendants,
        MetadataKind::Enumeration(vec![option.clone()]),
    );
    let own = field(MetadataScope::Own, MetadataKind::FreeText);
    add(Entity::MetadataField(given.clone()));
    add(Entity::MetadataField(own.clone()));
    for (system, field, content) in [
        (shop.id, given.id, MetadataContent::Option(option.id)),
        (root, own.id, MetadataContent::Text("Oui".into())),
    ] {
        let set = Command::SetMetadata {
            system,
            field,
            content: Some(content),
        };
        workspace.execute(set).unwrap();
    }
    workspace.project().clone()
}

fn link(from: SystemId, to: SystemId) -> Dependency {
    Dependency {
        id: DependencyId::new(),
        from,
        to,
        description: String::new(),
        linked: Vec::new(),
    }
}

/// Le vrai graphe affiche chaque étape de `before` à `after`, dans le graphe de l'étape.
fn render_every_step(before: &Project, after: &Project) {
    struct Host {
        canvas: CanvasState,
        project: Project,
        graph: SystemId,
    }
    let host = Host {
        canvas: CanvasState::default(),
        project: before.clone(),
        graph: before.root(),
    };
    let mut harness = Harness::builder()
        .with_size(vec2(900.0, 600.0))
        .with_context_setup(archibald_canvas::theme::install_theme)
        .build_ui_state(
            |ui, host: &mut Host| {
                let input = CanvasInput {
                    project: &host.project,
                    graph: host.graph,
                    palette: Palette::of(ui.ctx()),
                    lang: Lang::Fr,
                    flagged: &HashSet::new(),
                    marks: &HashMap::new(),
                    motion: true,
                    effects: EffectsIntensity::Generous,
                    wheel: WheelMode::Auto,
                };
                host.canvas.show(ui, &input);
            },
            host,
        );
    let steps = steps_between(before, after);
    assert!(steps.len() > 15);
    for step in steps {
        let host = harness.state_mut();
        host.project.apply(&step.changes);
        assert!(host.project.is_valid(), "{:?}", step.subject);
        host.graph = step.graph;
        host.canvas.follow_nodes(step.graph, []);
        harness.run_steps(2);
    }
    assert!(harness.state().project == *after);
}

#[test]
fn every_step_of_a_rich_project_can_be_drawn() {
    let full = project_with_everything();
    let entities = full.entities();
    let root = entities
        .into_iter()
        .filter(|e| matches!(e, Entity::System(s) if s.parent.is_none()));
    let empty = Project::from_entities(root).unwrap();
    render_every_step(&empty, &full);
    render_every_step(&full, &empty);
}

#[test]
fn a_rich_project_is_composed_by_the_whole_application() {
    let full = project_with_everything();
    let root = full.system(full.root()).unwrap().clone();
    let empty = Project::from_entities([Entity::System(root)]).unwrap();
    let mut app = App::open(options(), empty);
    ai::edit_main(&app, |p| {
        let steps = steps_between(p, &full);
        ChangeSet(steps.into_iter().flat_map(|s| s.changes.0).collect())
    });
    wait_until_playing(&mut app);
    let root = app.project().root();
    perform_and_step(&mut app, Action::Select(root, Selection::default()));
    app.harness.key_press_modifiers(CTRL_SHIFT, Key::L);
    app.harness.run_steps(2);
    // Vingt secondes au plus.
    app.harness.run_steps(2000);
    app.wait_until("composed", |a| !replay(a).is_playing());
    assert_eq!(*displayed(&app), full);
}

/// Une IA a composé une facturation ; la lecture est en pause au milieu.
fn app_paused_halfway(options: Options) -> App {
    let mut options = options;
    options.settings.follow_ai = false;
    let mut app = App::shop(options);
    wait_until_transactions_are_known(&mut app);
    let mut work = AiWork::begin(&app);
    let billing = system_named(work.workspace.project().root(), "Facturation", (0.0, 260.0));
    let reminders = system_named(work.workspace.project().root(), "Relances", (320.0, 260.0));
    let (from, to) = (billing.id, reminders.id);
    let payment = ai::system(work.workspace.project(), "Paiement");
    let mut renamed = payment.clone();
    renamed.name = "Paiement et remboursement".into();
    work.commit(Command::Batch(vec![
        Command::Create(billing.into()),
        Command::Create(reminders.into()),
        Command::Create(link(payment.id, from).into()),
        Command::Create(link(from, to).into()),
        Command::Update(renamed.into()),
        Command::Create(system_named(from, "Écrire la facture", (0.0, 0.0)).into()),
        Command::Create(system_named(from, "Archiver", (320.0, 0.0)).into()),
        Command::Delete(vec![EntityId::System(
            ai::system(work.workspace.project(), "Notifications").id,
        )]),
    ]));
    let watch = app.harness.state().settings().lang().tr("live.watch");
    app.until_button(watch);
    click_and_step(&mut app, watch);
    app.wait_until("halfway", |a| replay(a).played_count() == 3);
    perform_and_step(&mut app, Action::ToggleReplayPause);
    // Le temps que tout se pose, et que le message d'accueil s'efface.
    app.harness.run_steps(200);
    app
}

fn snapshot_mid_replay(app: &mut App, shots: &mut SnapshotResults, name: &str) {
    app.harness.remove_cursor();
    app.harness.run_steps(100);
    let options = SnapshotOptions::new().threshold(1.5).max_failed_pixels(16);
    app.harness.snapshot_options(name, &options);
    shots.extend(app.harness.take_snapshot_results());
}

#[test]
fn the_bar_and_the_list_look_right() {
    let mut shots = SnapshotResults::new();
    for (name, lang, theme, size, list) in [
        (
            "live_fr_light",
            Lang::Fr,
            ThemeChoice::Light,
            [1280.0, 800.0],
            true,
        ),
        (
            "live_en_dark",
            Lang::En,
            ThemeChoice::Dark,
            [1280.0, 800.0],
            false,
        ),
        (
            "live_small",
            Lang::Fr,
            ThemeChoice::Light,
            [760.0, 560.0],
            true,
        ),
    ] {
        let mut app = app_paused_halfway(Options {
            lang,
            theme,
            size,
            ..options()
        });
        let open = |app: &App| {
            app.harness
                .query_by_label(lang.tr("live.changes"))
                .is_some()
        };
        assert!(!open(&app), "it would cover what is being composed");
        if name == "live_small" {
            snapshot_mid_replay(&mut app, &mut shots, "live_small_bar");
        }
        if list {
            click_and_step(&mut app, lang.tr("live.list"));
            assert!(open(&app));
        }
        snapshot_mid_replay(&mut app, &mut shots, name);
    }
}

#[test]
fn messages_stay_clear_of_the_bar() {
    let mut app = App::shop(options());
    add_elsewhere(&app, &["Un", "Deux", "Trois"]);
    wait_until_playing(&mut app);
    app.harness.run_steps(60);
    perform_and_step(&mut app, Action::ToggleReplayPause);
    click_and_step(&mut app, "Liste");
    app.harness.key_press_modifiers(CTRL_SHIFT, Key::M);
    app.harness.run_steps(80);
    let message = app.harness.get_by_label("Son coupé").rect();
    let bar = app.button("Reprendre").rect();
    assert!(message.bottom() < bar.top() - 10.0);
    let list = app.harness.get_by_label("Changements").accesskit_node();
    assert!(!list.is_hidden());
}

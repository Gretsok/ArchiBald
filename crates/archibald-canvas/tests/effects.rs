//! Images clés des gestes, animations permises, à des instants fixes ; et la preuve que tout
//! s'arrête. `UPDATE_SNAPSHOTS=1 cargo test -p archibald-canvas --test effects`, puis les regarder.

mod common;

use archibald_canvas::EffectsIntensity;
use archibald_core::*;
use common::{Host, Shop, TestApp, harness, snapshot_options};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Theme, ViewportId, pos2, vec2};
use egui_kittest::kittest::Queryable;
use std::time::Duration;

struct Ids {
    entry: SystemId,
    action: SystemId,
    exit: SystemId,
    system: SystemId,
}

/// Une entrée, une action, une sortie et un système : trois silhouettes et trois couleurs.
fn world() -> (Project, Ids) {
    let mut s = Shop::empty("Boutique");
    let root = s.root;
    let entry = s.kind(root, SystemKind::HttpEndpoint, "Commander", (0.0, 0.0));
    let action = s.kind(root, SystemKind::Action, "Encaisser", (340.0, 40.0));
    let exit = s.kind(root, SystemKind::File, "Facture", (680.0, 0.0));
    let system = s.system(root, "Comptabilité", "Tient les comptes.", (340.0, 260.0));
    s.link(entry, action, "encaisse");
    s.link(action, exit, "");
    let ids = Ids {
        entry,
        action,
        exit,
        system,
    };
    (s.project(), ids)
}

fn open(theme: Theme) -> (TestApp, Ids) {
    let (project, ids) = world();
    let mut host = Host::new(project);
    host.motion = true;
    let mut h = harness(host, (1040.0, 560.0), theme);
    rest(&mut h);
    (h, ids)
}

fn animating(h: &TestApp) -> bool {
    let output = &h.output().viewport_output[&ViewportId::ROOT];
    output.repaint_delay == Duration::ZERO
}

/// Laisse tout se poser : si une animation ne finissait pas, l'essai échouerait ici.
fn rest(h: &mut TestApp) {
    h.run_steps(90);
    assert!(!animating(h), "au repos : {:?}", h.ctx.repaint_causes());
}

fn at(h: &TestApp, name: &str) -> Pos2 {
    h.get_by_label_contains(name).rect().center()
}

/// Prend la carte et la déplace, image par image.
fn hold(h: &mut TestApp, from: Pos2, by: egui::Vec2) {
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    for i in 1..=10 {
        h.hover_at(from + by * (i as f32 / 10.0));
        h.step();
    }
}

fn execute(h: &mut TestApp, command: Command) {
    let mut workspace = Workspace::new(h.state().project.clone());
    workspace.execute(command).expect("commande acceptée");
    h.state_mut().project = workspace.project().clone();
}

fn create(theme: Theme, name: &str) {
    let (mut h, ids) = open(theme);
    let root = h.state().graph;
    let mut new = System::new(Some(root), "Relancer", Position::new(0.0, 260.0));
    new.kind = SystemKind::Task;
    let id = NodeId::System(new.id);
    execute(&mut h, Command::Create(new.into()));
    h.state_mut().canvas.selection.nodes = [id].into();
    let _ = ids;
    h.run_steps(9);
    h.snapshot_options(name, &snapshot_options());
    rest(&mut h);
}

#[test]
fn creating() {
    create(Theme::Light, "feel_create");
}

#[test]
fn creating_at_night() {
    create(Theme::Dark, "feel_create_dark");
}

#[test]
fn holding_then_dropping() {
    let (mut h, _) = open(Theme::Light);
    let from = at(&h, "Comptabilité");
    let by = vec2(-90.0, -20.0);
    hold(&mut h, from, by);
    h.run_steps(20);
    h.snapshot_options("feel_hold", &snapshot_options());
    assert!(!animating(&h), "tenue sans bouger");
    h.drop_at(from + by);
    h.run_steps(8);
    h.snapshot_options("feel_drop", &snapshot_options());
    rest(&mut h);
}

#[test]
fn dropping_an_exit_point_at_night() {
    let (mut h, _) = open(Theme::Dark);
    h.state_mut().effects = EffectsIntensity::Generous;
    let from = at(&h, "Fichier Facture");
    let by = vec2(-20.0, 90.0);
    hold(&mut h, from, by);
    h.drop_at(from + by);
    h.run_steps(8);
    h.snapshot_options("feel_drop_dark", &snapshot_options());
    rest(&mut h);
}

#[test]
fn deleting() {
    let (mut h, ids) = open(Theme::Light);
    execute(&mut h, Command::Delete(vec![EntityId::System(ids.exit)]));
    h.run_steps(8);
    h.snapshot_options("feel_delete", &snapshot_options());
    rest(&mut h);
}

#[test]
fn linking() {
    let (mut h, ids) = open(Theme::Light);
    let dependency = Dependency {
        id: DependencyId::new(),
        from: ids.entry,
        to: ids.system,
        description: String::new(),
        linked: Vec::new(),
    };
    execute(&mut h, Command::Create(dependency.into()));
    h.run_steps(5);
    h.snapshot_options("feel_link", &snapshot_options());
    rest(&mut h);
}

/// Ranger une carte dans un système : elle y file, puis plus rien ne bouge.
#[test]
fn storing() {
    let (mut h, ids) = open(Theme::Light);
    let (from, to) = (at(&h, "Action Encaisser"), at(&h, "Comptabilité"));
    hold(&mut h, from, to - from);
    h.drop_at(to);
    h.run_steps(8);
    let parent = h.state().project.system(ids.action).and_then(|s| s.parent);
    assert_eq!(parent, Some(ids.system));
    assert!(animating(&h), "elle s'y range");
    rest(&mut h);
}

/// Annuler, une IA, le clavier : la carte glisse, mais on la vise déjà à sa place finale.
#[test]
fn a_card_moved_elsewhere_slides_while_its_place_is_final() {
    let (mut h, ids) = open(Theme::Light);
    let before = at(&h, "Comptabilité");
    let id = NodeId::System(ids.system);
    execute(
        &mut h,
        Command::MoveNodes(vec![(id, Position::new(340.0, 340.0))]),
    );
    h.run_steps(2);
    assert!(animating(&h));
    let zoom = h.state().canvas.zoom(h.state().graph);
    assert!((at(&h, "Comptabilité").y - before.y - 80.0 * zoom).abs() < 1.5);
    rest(&mut h);
}

#[test]
fn a_change_of_view_of_the_project_has_no_effect() {
    let (mut h, ids) = open(Theme::Light);
    h.state_mut().canvas.skip_next_change_effects();
    execute(&mut h, Command::Delete(vec![EntityId::System(ids.exit)]));
    h.run_steps(2);
    assert!(!animating(&h));
}

/// Sans animations, aucun geste ne demande d'image de plus.
#[test]
fn without_motion_a_whole_session_is_still() {
    let (project, ids) = world();
    let mut h = harness(Host::new(project), (1040.0, 560.0), Theme::Light);
    h.state_mut().effects = EffectsIntensity::Generous;
    h.run();
    let from = at(&h, "Comptabilité");
    hold(&mut h, from, vec2(60.0, 30.0));
    // egui demande lui-même une image de plus après un mouvement de la souris.
    h.run_steps(2);
    assert!(!animating(&h), "{:?}", h.ctx.repaint_causes());
    h.drop_at(from + vec2(60.0, 30.0));
    h.run_steps(3);
    assert!(!animating(&h));
    execute(&mut h, Command::Delete(vec![EntityId::System(ids.exit)]));
    h.run_steps(2);
    assert!(!animating(&h));
}

/// Au clavier : la nouvelle carte jaillit et la flèche se trace, puis tout s'arrête.
#[test]
fn the_keyboard_gets_the_same_effects() {
    let (mut h, _) = open(Theme::Light);
    h.state_mut().canvas.request_focus();
    h.run_steps(30);
    h.key_press(Key::S);
    h.run_steps(3);
    assert!(animating(&h));
    rest(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::ArrowDown);
    h.run_steps(2);
    assert!(animating(&h), "elle glisse d'un pas");
    rest(&mut h);
    // Un clic en plein mouvement vise la place finale.
    h.event(Event::PointerMoved(pos2(5.0, 5.0)));
    h.event(Event::PointerButton {
        pos: pos2(5.0, 5.0),
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    rest(&mut h);
}

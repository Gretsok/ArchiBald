//! La vue qui suit ce qui arrive : elle glisse jusqu'à un nœud sans rien sélectionner, et dit
//! quand l'utilisateur l'a déplacée lui-même.

mod common;

use archibald_core::{NodeId, Position, System, SystemId};
use common::{Host, Shop, TestApp, harness};
use egui::{Event, Key, Modifiers, MouseWheelUnit, Rect, Theme, TouchPhase, pos2, vec2};
use egui_kittest::kittest::Queryable;

const SIZE: (f32, f32) = (900.0, 600.0);

fn world(motion: bool) -> (TestApp, SystemId) {
    let mut s = Shop::empty("Racine");
    let root = s.root;
    s.system(root, "A", "", (0.0, 0.0));
    let mut host = Host::new(s.project());
    host.motion = motion;
    let mut h = harness(host, SIZE, Theme::Light);
    h.run_steps(90);
    (h, root)
}

/// Un nœud arrive à cet endroit, et la vue doit le suivre.
fn arrive(h: &mut TestApp, root: SystemId, name: &str, at: (f32, f32)) {
    let system = System::new(Some(root), name, Position::new(at.0, at.1));
    let id = NodeId::System(system.id);
    let host = h.state_mut();
    let created = archibald_core::Change::created(system);
    host.project
        .apply(&archibald_core::ChangeSet(vec![created]));
    host.canvas.follow_nodes(root, [id]);
}

fn rect(h: &TestApp, name: &str) -> Rect {
    h.get_by_label_contains(name).rect()
}

fn view() -> Rect {
    Rect::from_min_size(pos2(0.0, 0.0), vec2(SIZE.0, SIZE.1))
}

#[test]
fn what_is_already_in_sight_does_not_move_the_view() {
    let (mut h, root) = world(false);
    let before = rect(&h, "Système A");
    arrive(&mut h, root, "B", (0.0, 160.0));
    h.run();
    assert!(view().contains_rect(rect(&h, "Système B")));
    assert_eq!(rect(&h, "Système A"), before);
}

#[test]
fn the_view_glides_to_what_arrives_out_of_sight() {
    let (mut h, root) = world(true);
    let before = rect(&h, "Système A");
    arrive(&mut h, root, "B", (900.0, 400.0));
    h.run_steps(4);
    let moving = rect(&h, "Système A");
    assert_ne!(moving, before);
    h.run_steps(90);
    assert_ne!(rect(&h, "Système A"), moving, "it glides, it does not jump");
    assert!(view().contains_rect(rect(&h, "Système B")));
    assert!(h.state().canvas.selection.nodes.is_empty());
    assert!(
        !h.state_mut().canvas.take_view_moved_by_user(),
        "nobody touched it"
    );
}

#[test]
fn what_arrives_under_a_panel_is_brought_out_of_it() {
    let (mut h, root) = world(false);
    let clear = Rect::from_min_max(pos2(0.0, 0.0), pos2(620.0, 420.0));
    h.state_mut().canvas.set_clear_area(Some(clear));
    arrive(&mut h, root, "B", (220.0, 160.0));
    h.run();
    assert!(clear.contains_rect(rect(&h, "Système B")));
    let still = rect(&h, "Système A");
    arrive(&mut h, root, "C", (0.0, 160.0));
    h.run();
    assert!(clear.contains_rect(rect(&h, "Système C")));
    assert_eq!(rect(&h, "Système A"), still);
}

#[test]
fn reduced_motion_goes_there_at_once() {
    let (mut h, root) = world(false);
    arrive(&mut h, root, "B", (4000.0, 0.0));
    h.run_steps(2);
    let there = rect(&h, "Système B");
    assert!(view().contains_rect(there));
    h.run();
    assert_eq!(rect(&h, "Système B"), there);
}

#[test]
fn moving_the_view_is_told_and_stops_the_glide() {
    let (mut h, root) = world(true);
    arrive(&mut h, root, "B", (900.0, 400.0));
    h.run_steps(3);
    h.hover_at(pos2(700.0, 500.0));
    h.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, 40.0),
        source: egui::MouseWheelSource::Unknown,
        phase: TouchPhase::Move,
        modifiers: Modifiers::SHIFT,
    });
    h.run_steps(60);
    assert!(h.state_mut().canvas.take_view_moved_by_user());
    assert!(!h.state_mut().canvas.take_view_moved_by_user(), "told once");
    let still = rect(&h, "Système A");
    h.run_steps(60);
    assert_eq!(rect(&h, "Système A"), still);
}

#[test]
fn framing_by_key_counts_as_moving_the_view() {
    let (mut h, root) = world(false);
    h.state_mut().canvas.set_zoom(root, 2.0);
    h.state_mut().canvas.request_focus();
    h.run();
    assert!(
        !h.state_mut().canvas.take_view_moved_by_user(),
        "the application did"
    );
    h.key_press(Key::F);
    h.run();
    assert!(h.state_mut().canvas.take_view_moved_by_user());
}

//! Gestes signalés à l'application, qu'elle fera entendre. Les animations sont coupées partout
//! ici : le son est un réglage à part.

mod common;

use archibald_canvas::{CanvasEvent, GestureMoment, ReportedGesture};
use archibald_core::*;
use common::{Host, Shop, TestApp, harness};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Theme, pos2, vec2};
use egui_kittest::kittest::Queryable;

struct World {
    h: TestApp,
    root: SystemId,
    b: SystemId,
}

/// A, B et C en ligne ; A dépend de B.
fn world() -> World {
    let mut s = Shop::empty("Racine");
    let root = s.root;
    let a = s.system(root, "A", "", (0.0, 0.0));
    let b = s.system(root, "B", "", (320.0, 0.0));
    s.system(root, "C", "", (640.0, 0.0));
    s.link(a, b, "");
    let mut h = harness(Host::new(s.project()), (1000.0, 640.0), Theme::Light);
    h.run();
    World { h, root, b }
}

const A: &str = "Système A";
const B: &str = "Système B";
const C: &str = "Système C";

impl World {
    fn at(&self, name: &str) -> Pos2 {
        self.h.get_by_label_contains(name).rect().center()
    }

    fn felt(&mut self) -> Vec<ReportedGesture> {
        self.h.state_mut().canvas.take_reported_gestures()
    }

    fn feels(&mut self) -> Vec<GestureMoment> {
        self.felt().into_iter().map(|f| f.moment).collect()
    }

    fn click(&mut self, at: Pos2) {
        self.h.hover_at(at);
        self.h.run();
        for pressed in [true, false] {
            self.h.event(Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        self.h.run();
    }

    /// Prend en `from` et tire jusqu'à `to`, sans relâcher.
    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.h.hover_at(from);
        self.h.run();
        self.h.drag_at(from);
        self.h.run();
        for i in 1..=8 {
            self.h.hover_at(from + (to - from) * (i as f32 / 8.0));
            self.h.run();
        }
    }

    /// Relâche, et rend ce que ressent l'image qui porte la commande.
    fn drop(&mut self, at: Pos2) -> (Command, Vec<GestureMoment>) {
        self.h.state_mut().take();
        self.felt();
        self.h.drop_at(at);
        for _ in 0..4 {
            self.h.step();
            let felt = self.feels();
            for event in self.h.state_mut().take() {
                if let CanvasEvent::Execute(command) = event {
                    return (command, felt);
                }
            }
            assert!(felt.is_empty(), "ressenti avant la commande : {felt:?}");
        }
        panic!("aucune commande");
    }
}

#[test]
fn a_click_that_changes_the_selection_is_felt_once_and_in_place() {
    let mut w = world();
    w.click(w.at(A));
    let left = w.felt();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].moment, GestureMoment::Selected);
    assert!(left[0].node.is_some());
    assert!(left[0].pan < -0.3, "{left:?}");
    // Assez tard pour ne pas faire un double-clic.
    w.h.run_steps(40);
    w.click(w.at(A));
    assert!(w.felt().is_empty(), "déjà sélectionné");
    w.click(w.at(C));
    assert!(w.felt()[0].pan > 0.3);
    // Tout désélectionner n'a rien à dire.
    w.click(pos2(500.0, 600.0));
    assert!(w.felt().is_empty());
}

#[test]
fn the_keyboard_is_felt_but_not_the_application() {
    let mut w = world();
    let canvas = &mut w.h.state_mut().canvas;
    canvas.reveal_node(w.root, NodeId::System(w.b));
    canvas.request_focus();
    w.h.run();
    assert!(w.felt().is_empty(), "sélection imposée");
    w.h.key_press(Key::ArrowRight);
    w.h.run();
    assert_eq!(w.feels(), [GestureMoment::Selected]);
}

#[test]
fn a_selection_rectangle_is_felt_when_it_ends() {
    let mut w = world();
    let from = pos2(20.0, 600.0);
    w.drag(from, w.at(C) + vec2(200.0, 0.0));
    assert!(w.felt().is_empty());
    w.h.drop_at(w.at(C) + vec2(200.0, 0.0));
    w.h.run();
    assert_eq!(w.feels(), [GestureMoment::Selected]);
}

#[test]
fn a_move_is_lifted_crosses_the_grid_then_drops_with_its_command() {
    let mut w = world();
    let from = w.at(A);
    let to = from + vec2(0.0, 160.0);
    w.drag(from, to);
    let felt = w.feels();
    assert_eq!(felt[0], GestureMoment::Lifted, "{felt:?}");
    let crossed: Vec<u8> = (felt[1..].iter())
        .map(|f| match f {
            GestureMoment::GridCellCrossed { degree } => *degree,
            other => panic!("{other:?}"),
        })
        .collect();
    // 160 unités : cinq cases de 32.
    assert!((4..=5).contains(&crossed.len()), "{crossed:?}");
    assert!(crossed.iter().all(|d| *d < 5));
    assert!(crossed.windows(2).all(|w| w[0] != w[1]), "{crossed:?}");

    let (command, felt) = w.drop(to);
    assert!(matches!(command, Command::MoveNodes(_)));
    assert_eq!(felt, [GestureMoment::Dropped]);
    w.h.run();
    assert!(w.felt().is_empty());
}

#[test]
fn dropping_into_a_system_aims_then_drops_with_its_command() {
    let mut w = world();
    let to = w.at(B);
    w.drag(w.at(C), to);
    let felt = w.feels();
    let aimed = felt
        .iter()
        .filter(|f| **f == GestureMoment::TargetReached)
        .count();
    assert_eq!(aimed, 1, "{felt:?}");
    let (command, felt) = w.drop(to);
    assert!(matches!(command, Command::Batch(_)), "{command:?}");
    assert_eq!(felt, [GestureMoment::Dropped]);
}

#[test]
fn a_cancelled_move_does_not_drop() {
    let mut w = world();
    let from = w.at(A);
    w.drag(from, from + vec2(0.0, 80.0));
    w.felt();
    w.h.key_press(Key::Escape);
    w.h.run();
    w.h.drop_at(from + vec2(0.0, 80.0));
    w.h.run();
    assert!(!w.feels().contains(&GestureMoment::Dropped));
}

#[test]
fn a_link_aims_at_possible_targets_only() {
    let mut w = world();
    let a = w.h.get_by_label_contains(A).rect();
    w.h.hover_at(a.center());
    w.h.run();
    // A dépend déjà de B : seul C est possible. On passe par-dessous B.
    let start = a.center_bottom() + vec2(0.0, 14.0);
    w.drag(start, w.at(B));
    assert!(w.felt().is_empty(), "cible refusée");
    w.h.hover_at(w.at(C));
    w.h.run();
    assert_eq!(w.feels(), [GestureMoment::TargetReached]);
}

#[test]
fn every_move_with_the_keyboard_answers() {
    let mut w = world();
    let canvas = &mut w.h.state_mut().canvas;
    canvas.reveal_node(w.root, NodeId::System(w.b));
    canvas.request_focus();
    w.h.run();
    // Des pas plus courts qu'une case : chaque appui répond quand même.
    for _ in 0..8 {
        w.h.key_press_modifiers(Modifiers::COMMAND, Key::ArrowDown);
        w.h.run();
    }
    let felt = w.feels();
    assert_eq!(felt.len(), 8, "{felt:?}");
    assert!(
        felt.iter()
            .all(|f| matches!(f, GestureMoment::GridCellCrossed { .. }))
    );
}

#[test]
fn unheard_gestures_do_not_pile_up() {
    let mut w = world();
    for _ in 0..40 {
        w.click(w.at(A));
        w.click(w.at(C));
    }
    let felt = w.felt();
    assert_eq!(felt.len(), 32);
    // Les plus récents restent.
    assert!(felt[31].pan > 0.0);
}

#[test]
fn a_place_is_told_within_the_view() {
    let mut w = world();
    let place = |x| Position::new(x, 0.0);
    let canvas = &mut w.h.state_mut().canvas;
    canvas.reveal_node(w.root, NodeId::System(w.b));
    assert_eq!(
        canvas.stereo_pan_of(w.b, place(500.0)),
        0.0,
        "graphe jamais montré"
    );
    w.h.run();
    let (root, center) = (w.root, w.h.get_by_label_contains(B).rect().width() / 2.0);
    let zoom = w.h.state().canvas.zoom(root);
    let pan = |x| w.h.state().canvas.stereo_pan_of(root, place(x));
    // B est au centre de la vue, large de mille points.
    let middle = 320.0 + center / zoom;
    assert!(pan(middle).abs() < 0.01, "{}", pan(middle));
    assert!((pan(middle + 250.0 / zoom) - 0.5).abs() < 0.01);
    assert_eq!(pan(-90_000.0), -1.0);
    assert_eq!(pan(90_000.0), 1.0);
    assert_eq!(
        archibald_canvas::CanvasState::default().stereo_pan_of(root, place(9.0)),
        0.0
    );
}

//! Animations du graphe : elles se jouent avec `motion`, s'arrêtent d'elles-mêmes, et n'existent
//! pas sans.

mod common;

use archibald_canvas::ChangeMark;
use archibald_core::*;
use common::{Host, Shop};
use egui::{Event, Modifiers, PointerButton, Theme, ViewportId, pos2};
use egui_kittest::{Harness, kittest::Queryable};
use std::{collections::HashMap, time::Duration};

/// Assez d'images pour une seconde et demie à 60 images par seconde.
const PATIENCE: u64 = 90;

/// A dépend de B ; A contient trois systèmes.
fn small() -> (Project, SystemId, DependencyId) {
    let mut s = Shop::empty("Racine");
    let root = s.root;
    let a = s.system(root, "A", "", (0.0, 0.0));
    let b = s.system(root, "B", "", (320.0, 0.0));
    for (i, name) in ["A1", "A2", "A3"].into_iter().enumerate() {
        s.system(a, name, "", (i as f32 * 280.0, 0.0));
    }
    let link = s.link(a, b, "utilise");
    (s.project(), a, link)
}

fn harness(host: Host) -> Harness<'static, Host> {
    Harness::builder()
        .with_size(egui::vec2(800.0, 500.0))
        .with_theme(Theme::Light)
        .with_pixels_per_point(1.0)
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(PATIENCE)
        .with_context_setup(archibald_canvas::theme::install_theme)
        .build_ui_state(|ui, host: &mut Host| host.ui(ui), host)
}

/// La dernière image a demandé la suivante tout de suite.
fn animating(h: &Harness<'_, Host>) -> bool {
    let output = &h.output().viewport_output[&ViewportId::ROOT];
    output.repaint_delay == Duration::ZERO
}

fn with_motion(motion: bool) -> Harness<'static, Host> {
    let (project, ..) = small();
    let mut host = Host::new(project);
    host.motion = motion;
    harness(host)
}

#[test]
fn opening_a_system_cascades_its_cards_then_everything_stops() {
    let (project, a, _) = small();
    let mut host = Host::new(project);
    host.motion = true;
    // La construction du banc d'essai joue déjà les premières images jusqu'au repos.
    let mut h = harness(host);
    h.try_run().expect("apparition finie");
    h.state_mut().graph = a;
    h.step();
    assert!(animating(&h), "la cascade d'apparition se joue");
    let steps = h.try_run().expect("les animations finissent");
    assert!(steps > 12, "{steps}");
    assert!(!animating(&h));
}

#[test]
fn without_motion_nothing_moves() {
    let mut h = with_motion(false);
    // Une animation durerait une dizaine d'images au moins.
    let calm = |h: &mut Harness<'static, Host>| {
        let steps = h.try_run().expect("se pose");
        assert!(steps <= 3, "{steps} : {:?}", h.ctx.repaint_causes());
    };
    calm(&mut h);
    // Survol et sélection : posés d'emblée.
    let at = h.get_by_label_contains("Système A").rect().center();
    h.hover_at(at);
    calm(&mut h);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    calm(&mut h);
}

#[test]
fn selecting_springs_then_settles() {
    let mut h = with_motion(true);
    h.try_run().expect("apparition finie");
    let at = h.get_by_label_contains("Système A").rect().center();
    h.hover_at(at);
    h.try_run().expect("survol fini");
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    let steps = h.try_run().expect("le ressort se pose");
    assert!(steps > 12, "la carte se soulève : {steps}");
}

#[test]
fn dragging_a_card_replays_no_appearance() {
    let mut h = with_motion(true);
    h.try_run().expect("apparition finie");
    let from = h.get_by_label_contains("Système B").rect().center();
    h.hover_at(from);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: from,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.try_run().expect("sélection soulevée");
    h.drag_at(from);
    for dx in [6.0, 12.0] {
        h.hover_at(from + egui::vec2(dx, 0.0));
        h.step();
    }
    // Le survol s'éteint pendant le geste.
    h.try_run().expect("prise en main finie");
    // Une apparition durerait une vingtaine d'images : le nœud suit le pointeur, sans plus.
    for i in 2..=7 {
        h.hover_at(from + egui::vec2(i as f32 * 12.0, 0.0));
        let steps = h.try_run().expect("le glisser se pose");
        assert!(steps <= 3, "pendant le glisser : {steps}");
    }
    h.drop_at(from + egui::vec2(84.0, 0.0));
    // Le « poc » de la pose, puis plus rien. Qu'aucune carte ne réapparaisse est vérifié dans `anim`.
    let steps = h.try_run().expect("le dépôt se pose");
    assert!((10..45).contains(&steps), "après le dépôt : {steps}");
    assert!(!animating(&h));
}

#[test]
fn an_added_arrow_flows_only_with_motion() {
    for motion in [true, false] {
        let (project, _, link) = small();
        let mut host = Host::new(project);
        host.motion = motion;
        host.marks = HashMap::from([(EntityId::Dependency(link), ChangeMark::Added)]);
        let mut h = harness(host);
        h.run_steps(70);
        assert_eq!(animating(&h), motion, "motion = {motion}");
    }
}

#[test]
fn a_created_card_springs_in() {
    let mut h = with_motion(true);
    h.try_run().expect("apparition finie");
    let at = pos2(600.0, 420.0);
    h.hover_at(at);
    h.try_run().expect("survol fini");
    // Double-clic sur le fond : un système est créé à cet endroit.
    for _ in 0..2 {
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
    }
    let steps = h
        .try_run()
        .expect("la nouvelle carte apparaît puis se pose");
    assert!(steps > 12, "{steps}");
    assert_eq!(h.state().project.child_systems(h.state().graph).count(), 3);
}

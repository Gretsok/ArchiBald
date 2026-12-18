//! Positions infinies, indéfinies ou démesurées : le graphe reste debout et montre quelque chose.

mod common;

use archibald_canvas::ChangeMark;
use archibald_core::*;
use common::{Host, Shop, harness};
use egui::{Key, Modifiers, Theme, vec2};
use egui_kittest::kittest::Queryable;

/// Systèmes reliés en chaîne à ces positions, plus une dépendance groupée et un retrait.
fn chain(places: &[(f32, f32)]) -> Host {
    let mut s = Shop::empty("Extrêmes");
    let root = s.root;
    let ids: Vec<SystemId> = (places.iter().enumerate())
        .map(|(i, at)| s.system(root, &format!("N{i}"), "Loin de tout.", *at))
        .collect();
    let mut removed = Vec::new();
    for pair in ids.windows(2) {
        s.link(pair[0], pair[1], "va loin");
        removed.push(s.link(pair[1], pair[0], ""));
    }
    let inner = s.system(ids[0], "Interne", "", (0.0, 0.0));
    let other = s.system(ids[ids.len() - 1], "Interne", "", (0.0, 0.0));
    s.link(inner, other, "");
    let class = s.class(root, "Classe", places[0], false);
    let target = s.class(root, "Cible", places[places.len() - 1], false);
    let ty = TypeRef::Class(target);
    s.attribute(class, "champ", ty, Passing::Copy);
    let mut host = Host::new(s.project());
    let marks = removed.into_iter().map(EntityId::Dependency);
    host.marks = marks.map(|id| (id, ChangeMark::Removed)).collect();
    host
}

#[test]
fn wild_positions_never_break_the_graph() {
    const INF: f32 = f32::INFINITY;
    const NAN: f32 = f32::NAN;
    for places in [
        &[(-1e6, -1e6), (1e6, 1e6)][..],
        &[(INF, 0.0), (-INF, INF), (0.0, 0.0)],
        &[(NAN, NAN), (NAN, INF), (300.0, NAN)],
        &[(f32::MAX, f32::MIN), (1e6, -1e6), (-1e30, 5.0)],
    ] {
        let host = chain(places);
        let root = host.graph;
        let mut h = harness(host, (900.0, 600.0), Theme::Light);
        h.run();
        let seen = |h: &common::TestApp| h.query_all_by_label_contains("Système N").count();
        assert!(seen(&h) > 0, "rien à l'écran : {places:?}");
        h.state_mut().canvas.request_focus();
        h.run();
        for zoom in [0.1, 1.0, 3.0] {
            h.state_mut().canvas.set_zoom(root, zoom);
            h.run();
            for key in [
                Key::ArrowRight,
                Key::ArrowDown,
                Key::ArrowLeft,
                Key::ArrowUp,
            ] {
                h.key_press(key);
                h.run();
                assert!(seen(&h) > 0, "{places:?}, {zoom}, {key:?}");
            }
            h.key_press_modifiers(Modifiers::COMMAND, Key::ArrowRight);
            h.run();
            for key in [Key::L, Key::Escape, Key::S, Key::F] {
                h.key_press(key);
                h.run();
            }
            assert!(seen(&h) > 0, "cadrage : {places:?}");
        }
        // Un glisser part d'une position assainie.
        let from = h.query_all_by_label_contains("Système N").next();
        let from = from.expect("un nœud est visible").rect().center();
        h.hover_at(from);
        h.run();
        h.drag_at(from);
        h.run();
        h.hover_at(from + vec2(60.0, 40.0));
        h.run();
        h.drop_at(from + vec2(60.0, 40.0));
        h.run();
        for s in h.state().project.child_systems(root) {
            let moved = s.position.x.is_finite() && s.position.y.is_finite();
            let initial = places.iter().any(|(x, y)| {
                x.to_bits() == s.position.x.to_bits() && y.to_bits() == s.position.y.to_bits()
            });
            assert!(moved || initial, "{:?}", s.position);
        }
    }
}

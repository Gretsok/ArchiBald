//! Infobulles : ce que le dessin abrège (textes coupés, dépendances externes ou regroupées).

use crate::{
    CanvasInput, CanvasState,
    accessibility::{exchange_sentences, inner_changes, name_and_value},
    content::{EdgeKind, NodeBody},
    interaction::link_handle_under,
    paint::DETAIL_ZOOM,
    scene::Scene,
};
use egui::{PopupAnchor, Rect, Response, RichText, Tooltip};

/// Zone survolée et depuis quand.
pub(crate) struct Tip {
    zone: Zone,
    since: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zone {
    Node(usize),
    Padlock(usize),
    Externals(usize),
    Edge(usize),
}

const DELAY: f64 = 0.4;
/// Au-delà, la liste est abrégée.
const MAX_LINES: usize = 12;

impl CanvasState {
    pub(crate) fn show_tip(
        &mut self,
        ui: &egui::Ui,
        input: &CanvasInput<'_>,
        scene: &Scene,
        surface: &Response,
    ) {
        let zone = (surface.contains_pointer() && self.gesture.is_none() && self.menu.is_none())
            .then(|| self.zone_under_pointer(ui, input, scene))
            .flatten();
        let Some(zone) = zone else {
            self.tip = None;
            return;
        };
        let now = ui.input(|i| i.time);
        let since = match &self.tip {
            Some(tip) if tip.zone == zone => tip.since,
            _ => now,
        };
        self.tip = Some(Tip { zone, since });
        if now - since < DELAY {
            let left = (DELAY - (now - since)) as f32;
            ui.ctx().request_repaint_after_secs(left);
            return;
        }
        let Some((title, lines)) = zone_text(zone, input, scene) else {
            return;
        };
        let id = surface.id.with("tip");
        Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), id, PopupAnchor::Pointer)
            .gap(14.0)
            .width(320.0)
            .show(|ui| {
                if !title.is_empty() {
                    ui.label(RichText::new(title).strong());
                }
                for line in lines.iter().take(MAX_LINES) {
                    ui.label(line);
                }
                if lines.len() > MAX_LINES {
                    ui.label(format!("+{}", lines.len() - MAX_LINES));
                }
            });
    }

    fn zone_under_pointer(
        &self,
        ui: &egui::Ui,
        input: &CanvasInput<'_>,
        scene: &Scene,
    ) -> Option<Zone> {
        let view = self.view?;
        let pointer = ui.input(|i| i.pointer.hover_pos())?;
        let camera = self.camera(input.graph);
        let at = camera.to_world(view, pointer);
        let painter = self.graph_painter(ui.painter().clone(), view, input);
        // L'infobulle cacherait le lien qu'on s'apprête à tirer.
        let owner = self.link_handles_owner(scene, camera.zoom);
        if owner.is_some_and(|i| link_handle_under(&painter, scene, i, pointer).is_some()) {
            return None;
        }
        let Some(i) = self.node_at(scene, at) else {
            return scene.edge_at(at, 6.0 / camera.zoom).map(Zone::Edge);
        };
        // Une référence dit toujours où elle mène.
        if camera.zoom < DETAIL_ZOOM || scene.content.nodes[i].is_reference() {
            return Some(Zone::Node(i));
        }
        let rect = scene.rects[i];
        if let Some(body) = scene.content.nodes[i].system() {
            let band = body.kind == archibald_core::SystemKind::External;
            let badge: Rect = painter.padlock_rect(painter.rect(rect), band);
            if body.strict && badge.expand(4.0).contains(pointer) {
                return Some(Zone::Padlock(i));
            }
            if !body.outside_dependencies.is_empty() && at.y - rect.top() >= scene.layouts[i].footer
            {
                return Some(Zone::Externals(i));
            }
        }
        let id = scene.content.nodes[i].id;
        let changed = scene.marks.of_node(id).is_some() || scene.marks.inner_change_count(id) > 0;
        (changed || scene.layouts[i].elided).then_some(Zone::Node(i))
    }
}

fn zone_text(zone: Zone, input: &CanvasInput<'_>, scene: &Scene) -> Option<(String, Vec<String>)> {
    let lang = input.lang;
    let node = |i: usize| &scene.content.nodes[i];
    Some(match zone {
        Zone::Padlock(_) => (
            lang.tr("canvas.strict_title").to_owned(),
            vec![lang.tr("canvas.strict_detail").to_owned()],
        ),
        Zone::Externals(i) => {
            let body = node(i).system()?;
            let line = |outgoing, key| {
                let found = body
                    .outside_dependencies
                    .iter()
                    .filter(move |e| e.outgoing == outgoing);
                found.map(move |e| match &e.inner {
                    Some(inner) => format!("{} {} ({inner})", lang.tr(key), e.outer),
                    None => format!("{} {}", lang.tr(key), e.outer),
                })
            };
            let lines = line(true, "canvas.external_out")
                .chain(line(false, "canvas.external_in"))
                .collect();
            (lang.tr("canvas.external_title").to_owned(), lines)
        }
        Zone::Node(i) if node(i).is_reference() => {
            let target = node(i).system().and_then(|b| b.reference.as_ref());
            let Some(target) = target.filter(|r| r.id.is_some()) else {
                return Some((lang.tr("node.reference_missing").to_owned(), Vec::new()));
            };
            let title = lang.tr_with("node.reference_tip", &[("name", &target.name)]);
            let path = (!target.path.is_empty()).then(|| target.path.join(" › "));
            (title, path.into_iter().collect())
        }
        Zone::Node(i) => {
            let node = node(i);
            let mut lines = Vec::new();
            if !node.description.is_empty() {
                lines.push(node.description.clone());
            }
            if let NodeBody::Class(body) = &node.body
                && !body.implements.is_empty()
            {
                let implements = lang.tr(body.implements_key());
                lines.push(format!("{implements} {}", body.implements_text()));
            }
            if let NodeBody::System(body) = &node.body {
                // La carte d'un point de sortie abrège une longue adresse et ce qu'il envoie.
                if body.kind.is_exit_point() {
                    let method = body.method.verb().filter(|_| body.kind.has_route());
                    let place = method.into_iter().chain([body.address_or_destination()]);
                    let place: Vec<&str> = place.filter(|p| !p.is_empty()).collect();
                    if !place.is_empty() {
                        lines.insert(0, place.join(" "));
                    }
                    lines.extend(exchange_sentences(body, lang));
                }
                lines.extend(
                    body.metadata
                        .iter()
                        .map(|(k, v)| name_and_value(lang, k, v)),
                );
            }
            let mark = scene.marks.of_node(node.id);
            lines.extend(mark.map(|m| lang.tr(m.key()).to_owned()));
            lines.extend(inner_changes(node.id, scene, lang));
            (node.name.clone(), lines)
        }
        Zone::Edge(i) => {
            let edge = &scene.content.edges[i];
            let title = format!("{} → {}", node(edge.from).name, node(edge.to).name);
            let mut lines = match &edge.kind {
                EdgeKind::Direct { description, .. } if description.is_empty() => {
                    vec![lang.tr("canvas.no_description").to_owned()]
                }
                EdgeKind::Direct { description, .. } => vec![description.clone()],
                EdgeKind::Grouped(inner) => inner
                    .iter()
                    .map(|d| format!("{} → {}", d.from, d.to))
                    .collect(),
            };
            let mark = scene.marks.of_edge(i);
            lines.extend(mark.map(|m| lang.tr(m.key()).to_owned()));
            (title, lines)
        }
    })
}

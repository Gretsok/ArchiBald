//! Copier, couper et coller des nœuds ; les déposer dans un autre système.
//!
//! Le texte du presse-papiers est celui de [`Fragment::to_text`] : coller marche d'un graphe à
//! l'autre, d'un projet à l'autre et d'une fenêtre à l'autre. Couper ne retire rien : les nœuds
//! restent estompés jusqu'au collage, qui les déplace avec leurs liens.

use crate::{
    CanvasEvent, CanvasInput, CanvasState, Selection,
    create::{SUPPOSED_SYSTEM, supposed_rect, supposed_rects},
    geometry::{free_spot, snap_pos},
    interaction::InputFrame,
};
use archibald_core::{
    Command, Entity, Fragment, NodeId, Position, Project, SystemId, move_nodes_command,
};
use egui::{Context, Pos2, Rect, Vec2, pos2};
use std::collections::{HashMap, HashSet};

/// Nœuds que l'on fait glisser hors du graphe. Une autre cible (le chemin du système ouvert)
/// peut les accepter en reprenant cette charge : le graphe ne les déplace alors pas lui-même.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraggedNodes(pub Vec<NodeId>);

/// Écart laissé entre ce qu'un système contient déjà et ce qu'on y dépose.
const ARRIVAL_GAP: f32 = 80.0;

/// Déplace ces nœuds dans `to` en une étape d'annulation : à droite de ce qu'il contient déjà,
/// à hauteur de son contenu, leurs écarts conservés. Les tailles sont supposées : `to` n'est pas
/// forcément affiché.
pub fn move_into_system_command(project: &Project, nodes: &[NodeId], to: SystemId) -> Command {
    let moved: HashSet<_> = nodes.iter().copied().collect();
    let content = supposed_rects(project, to)
        .filter(|(id, _)| !moved.contains(id))
        .map(|(_, rect)| rect)
        .reduce(|a, b| a.union(b));
    let at = content.map_or(Pos2::ZERO, |r| {
        snap_pos(pos2(r.right() + ARRIVAL_GAP, r.top()))
    });
    move_nodes_command(project, nodes, to, Position::new(at.x, at.y))
}

/// Ce que le presse-papiers demande au graphe.
pub(crate) enum ClipboardRequest {
    Copy,
    Cut,
    Paste(String),
}

impl CanvasState {
    /// Copier, couper et coller arrivent comme des événements à part, pas comme des touches.
    /// Retirés de l'entrée : le graphe a le focus, ils sont pour lui.
    pub(crate) fn take_clipboard_requests(ui: &egui::Ui) -> Vec<ClipboardRequest> {
        let mut requests = Vec::new();
        ui.input_mut(|i| {
            i.events.retain(|event| {
                let request = match event {
                    egui::Event::Copy => ClipboardRequest::Copy,
                    egui::Event::Cut => ClipboardRequest::Cut,
                    egui::Event::Paste(text) => ClipboardRequest::Paste(text.clone()),
                    _ => return true,
                };
                requests.push(request);
                false
            });
        });
        requests
    }

    pub(crate) fn apply_clipboard_request(
        &mut self,
        frame: &mut InputFrame<'_, '_>,
        request: ClipboardRequest,
    ) {
        match request {
            ClipboardRequest::Copy => self.copy_nodes(frame.ui.ctx(), frame.input.project, false),
            ClipboardRequest::Cut => self.copy_nodes(frame.ui.ctx(), frame.input.project, true),
            ClipboardRequest::Paste(text) => {
                let Some(fragment) = Fragment::from_text(&text) else {
                    // Un autre texte a pris la place : ce que l'on gardait n'est plus à coller.
                    self.clipboard = None;
                    return;
                };
                let at = self.paste_corner(frame, &fragment);
                let events = self.paste(frame.input, fragment, at);
                frame.events.extend(events);
            }
        }
    }

    /// Place les nœuds visés dans le presse-papiers.
    pub(crate) fn copy_nodes(&mut self, ctx: &Context, project: &Project, cut: bool) {
        let nodes = self.target_nodes();
        let fragment = match cut {
            true => Fragment::cut(project, &nodes),
            false => Fragment::copy(project, &nodes),
        };
        if fragment.is_empty() {
            return;
        }
        ctx.copy_text(fragment.to_text());
        self.clipboard = Some(fragment);
        self.pasted_cut = None;
    }

    /// Colle `fragment` dans le graphe, son coin haut-gauche en `at`, et choisit ce qui arrive.
    pub(crate) fn paste(
        &mut self,
        input: &CanvasInput<'_>,
        fragment: Fragment,
        at: Pos2,
    ) -> Vec<CanvasEvent> {
        let at = snap_pos(at);
        let Some(pasted) = fragment.paste(input.project, input.graph, Position::new(at.x, at.y))
        else {
            return Vec::new();
        };
        let selection = Selection::nodes(pasted.nodes.iter().copied());
        self.select_when_ready(input.graph, selection, false);
        if pasted.moved {
            self.clipboard = None;
            self.pasted_cut = Some((input.graph, fragment));
        } else {
            self.clipboard = Some(fragment);
        }
        vec![CanvasEvent::Execute(pasted.command)]
    }

    /// Ce que le menu peut coller.
    pub(crate) fn can_paste(&self) -> bool {
        self.clipboard.is_some()
    }

    pub(crate) fn paste_from_menu(
        &mut self,
        input: &CanvasInput<'_>,
        at: Pos2,
    ) -> Vec<CanvasEvent> {
        match self.clipboard.clone() {
            Some(fragment) => self.paste(input, fragment, at),
            None => Vec::new(),
        }
    }

    /// Sous le pointeur s'il est sur le graphe, sinon dans un emplacement libre près du centre.
    fn paste_corner(&self, frame: &InputFrame<'_, '_>, fragment: &Fragment) -> Pos2 {
        let graph = frame.input.graph;
        let pointer = frame.ui.input(|i| i.pointer.hover_pos());
        match pointer.filter(|p| frame.view.contains(*p) && self.is_pointer_over(frame.ui)) {
            Some(p) => self.camera(graph).to_world(frame.view, p),
            None => free_spot(
                &frame.scene.rects,
                supposed_extent(fragment),
                self.view_center(graph),
            ),
        }
    }

    /// Nœuds coupés de ce projet, en attente d'être collés.
    pub(crate) fn cut_nodes(&self, project: &Project) -> HashSet<NodeId> {
        match &self.clipboard {
            Some(f) if f.cut && f.origin == project.root() => f.nodes.iter().copied().collect(),
            _ => HashSet::new(),
        }
    }

    /// Combien de nœuds coupés existent encore.
    pub(crate) fn cut_count(&self, project: &Project) -> usize {
        let cut = self.cut_nodes(project);
        cut.into_iter()
            .filter(|n| project.entity((*n).into()).is_some())
            .count()
    }

    /// Échap : les nœuds coupés restent où ils sont, le presse-papiers en garde une copie.
    /// Faux s'il n'y avait rien de coupé.
    pub(crate) fn cancel_cut(&mut self, ctx: &Context, project: &Project) -> bool {
        if self.cut_count(project) == 0 {
            return false;
        }
        let nodes = self.clipboard.as_ref().map(|f| f.nodes.clone());
        let copy = Fragment::copy(project, &nodes.unwrap_or_default());
        ctx.copy_text(copy.to_text());
        self.clipboard = Some(copy);
        true
    }

    /// Après un collage de nœuds coupés : s'ils ont bien été déplacés, le presse-papiers n'en
    /// garde qu'une copie, à jour. Sinon (refusé), ils restent coupés.
    pub(crate) fn update_clipboard_after_move(&mut self, ctx: &Context, project: &Project) {
        let Some((graph, fragment)) = self.pasted_cut.take() else {
            return;
        };
        let place = |node: &NodeId| match node {
            NodeId::System(id) => project.system(*id).and_then(|s| s.parent),
            NodeId::Class(id) => project.class(*id).map(|c| c.system),
        };
        let arrived: Vec<_> = (fragment.nodes.iter().copied())
            .filter(|n| place(n) == Some(graph))
            .collect();
        if arrived.is_empty() {
            self.clipboard = Some(fragment);
            return;
        }
        let copy = Fragment::copy(project, &arrived);
        ctx.copy_text(copy.to_text());
        self.clipboard = Some(copy);
    }
}

/// Taille supposée de l'ensemble des nœuds copiés.
fn supposed_extent(fragment: &Fragment) -> Vec2 {
    let places: HashMap<NodeId, Rect> = (fragment.entities.iter())
        .filter_map(|e| match e {
            Entity::System(s) => Some(supposed_rect(NodeId::System(s.id), s.position)),
            Entity::Class(c) => Some(supposed_rect(NodeId::Class(c.id), c.position)),
            _ => None,
        })
        .collect();
    let rects = fragment.nodes.iter().filter_map(|n| places.get(n).copied());
    rects
        .reduce(|a, b| a.union(b))
        .map_or(SUPPOSED_SYSTEM, |r| r.size())
}

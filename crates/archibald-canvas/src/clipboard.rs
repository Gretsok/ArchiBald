//! Copier, couper et coller des nœuds ; les déposer dans un autre système.
//!
//! Le texte du presse-papiers est celui de [`Fragment::to_text`] : coller marche d'un graphe à
//! l'autre, d'un projet à l'autre et d'une fenêtre à l'autre. Couper ne retire rien : les nœuds
//! restent estompés jusqu'au collage, qui les déplace avec leurs liens.

use crate::{
    CanvasEvent, CanvasInput, CanvasState, Selection,
    create::{GUESS_CLASS, GUESS_SYSTEM},
    geometry::{free_spot, snap_pos, tame},
    interaction::Turn,
};
use archibald_core::{Command, Entity, Fragment, NodeId, Position, Project, SystemId, relocate};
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
pub fn move_into(project: &Project, nodes: &[NodeId], to: SystemId) -> Command {
    let moved: HashSet<_> = nodes.iter().copied().collect();
    let rect = |p: Position, size| Rect::from_min_size(tame(p.x, p.y), size);
    let systems = (project.child_systems(to))
        .filter(|s| !moved.contains(&NodeId::System(s.id)))
        .map(|s| rect(s.position, GUESS_SYSTEM));
    let classes = (project.classes_of(to))
        .filter(|c| !moved.contains(&NodeId::Class(c.id)))
        .map(|c| rect(c.position, GUESS_CLASS));
    let content = systems.chain(classes).reduce(|a, b| a.union(b));
    let at = content.map_or(Pos2::ZERO, |r| {
        snap_pos(pos2(r.right() + ARRIVAL_GAP, r.top()))
    });
    relocate(project, nodes, to, Position::new(at.x, at.y))
}

/// Ce que le presse-papiers demande au graphe.
pub(crate) enum Request {
    Copy,
    Cut,
    Paste(String),
}

impl CanvasState {
    /// Copier, couper et coller arrivent comme des événements à part, pas comme des touches.
    /// Retirés de l'entrée : le graphe a le focus, ils sont pour lui.
    pub(crate) fn take_clipboard_requests(ui: &egui::Ui) -> Vec<Request> {
        let mut requests = Vec::new();
        ui.input_mut(|i| {
            i.events.retain(|event| {
                let request = match event {
                    egui::Event::Copy => Request::Copy,
                    egui::Event::Cut => Request::Cut,
                    egui::Event::Paste(text) => Request::Paste(text.clone()),
                    _ => return true,
                };
                requests.push(request);
                false
            });
        });
        requests
    }

    pub(crate) fn handle_clipboard(&mut self, t: &mut Turn<'_, '_>, request: Request) {
        match request {
            Request::Copy => self.copy_nodes(t.ui.ctx(), t.input.project, false),
            Request::Cut => self.copy_nodes(t.ui.ctx(), t.input.project, true),
            Request::Paste(text) => {
                let Some(fragment) = Fragment::from_text(&text) else {
                    // Un autre texte a pris la place : ce que l'on gardait n'est plus à coller.
                    self.clipboard = None;
                    return;
                };
                let at = self.paste_corner(t, &fragment);
                let events = self.paste(t.input, fragment, at);
                t.events.extend(events);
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
        self.moved = None;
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
        let selection = Selection {
            nodes: pasted.nodes.iter().copied().collect(),
            dependency: None,
        };
        self.select_when_ready(input.graph, selection, false);
        if pasted.moved {
            self.clipboard = None;
            self.moved = Some((input.graph, fragment));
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
    fn paste_corner(&self, t: &Turn<'_, '_>, fragment: &Fragment) -> Pos2 {
        let graph = t.input.graph;
        let pointer = t.ui.input(|i| i.pointer.hover_pos());
        match pointer.filter(|p| t.view.contains(*p) && self.hovers(t.ui)) {
            Some(p) => self.camera(graph).to_world(t.view, p),
            None => free_spot(&t.scene.rects, extent(fragment), self.view_center(graph)),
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
            .filter(|n| project.get((*n).into()).is_some())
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
    pub(crate) fn settle_clipboard(&mut self, ctx: &Context, project: &Project) {
        let Some((graph, fragment)) = self.moved.take() else {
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
fn extent(fragment: &Fragment) -> Vec2 {
    let places: HashMap<NodeId, Rect> = (fragment.entities.iter())
        .filter_map(|e| match e {
            Entity::System(s) => Some((NodeId::System(s.id), s.position, GUESS_SYSTEM)),
            Entity::Class(c) => Some((NodeId::Class(c.id), c.position, GUESS_CLASS)),
            _ => None,
        })
        .map(|(id, p, size)| (id, Rect::from_min_size(tame(p.x, p.y), size)))
        .collect();
    let rects = fragment.nodes.iter().filter_map(|n| places.get(n).copied());
    rects
        .reduce(|a, b| a.union(b))
        .map_or(GUESS_SYSTEM, |r| r.size())
}

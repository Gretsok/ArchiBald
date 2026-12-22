//! Souris, pavé tactile et clavier : gestes en cours et actions.

use crate::{
    CanvasEvent, CanvasInput, CanvasState, Selection,
    accessibility::Item,
    clipboard::{DraggedNodes, move_into},
    content::Kind,
    create::{NewNode, corner_under, link_problem},
    effects::Landing,
    feel::{Feel, Felt},
    framing,
    geometry::{GRID, Side, neighbor, notch_depth, snap_pos},
    keyboard::{Action, action},
    layout::NOTCH_DEPTH,
    menu::Target,
    paint::{DETAIL_ZOOM, HANDLE_OFFSET, Pencil},
    scene::Scene,
    text::FontMeasure,
};
use archibald_core::{Command, EntityId, NodeId, Position, SystemId, SystemKind};
use egui::{
    CursorIcon, DragAndDrop, Event, EventFilter, FocusDirection, Key, MouseWheelSource,
    MouseWheelUnit, PointerButton, Pos2, Rect, Response, Vec2, pos2,
};
use std::collections::BTreeSet;

/// Un cran sensible du déplacement, en unités du graphe : une case de la trame dessinée.
const NOTCH: f32 = 32.0;
/// Hauteurs différentes que peut prendre un cran.
const DEGREES: i32 = 5;
/// Secondes entre deux crans signalés, au moins.
const CROSSING_PAUSE: f64 = 0.035;
/// Gestes gardés si l'application ne les prend pas.
const MAX_FELT: usize = 32;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Gesture {
    #[default]
    None,
    Pan,
    /// Sélection rectangulaire depuis ce point du graphe, ajoutée à `base`.
    Marquee {
        from: Pos2,
        base: BTreeSet<NodeId>,
    },
    Move(MoveNodes),
    Link {
        from: SystemId,
        by_key: bool,
    },
    /// Annulé par Échap : on attend que le bouton soit relâché.
    Cancelled,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MoveNodes {
    /// Point du graphe où le bouton a été enfoncé.
    from: Pos2,
    /// Positions de départ ; le premier nœud est celui qu'on tient.
    origins: Vec<(NodeId, Pos2)>,
    delta: Vec2,
    /// Ce que l'accroche à la trame retient du mouvement du pointeur.
    drift: Vec2,
    /// Système du graphe sous le pointeur : relâcher y dépose les nœuds.
    into: Option<SystemId>,
}

impl MoveNodes {
    /// Le nœud tenu s'accroche à la trame ; les autres gardent leur écart avec lui.
    fn drag_to(&mut self, pointer: Pos2) {
        if let Some((_, held)) = self.origins.first() {
            let wanted = pointer - self.from;
            self.delta = snap_pos(*held + wanted) - *held;
            // Hors des limites du graphe, la carte s'arrête : elle ne suit plus le pointeur.
            let half = Vec2::splat(GRID / 2.0);
            self.drift = (wanted - self.delta).clamp(-half, half);
        }
    }

    /// Place du nœud tenu.
    fn place(&self) -> Option<Pos2> {
        self.positions().next().map(|(_, at)| at)
    }

    pub fn positions(&self) -> impl Iterator<Item = (NodeId, Pos2)> + '_ {
        self.origins.iter().map(|(id, p)| (*id, *p + self.delta))
    }
}

impl Gesture {
    pub fn is_none(&self) -> bool {
        *self == Self::None
    }

    /// Système où relâcher déposerait les nœuds portés.
    pub fn drop_target(&self) -> Option<SystemId> {
        match self {
            Self::Move(drag) => drag.into,
            _ => None,
        }
    }

    /// Nœuds portés au-dessus d'un système où les déposer.
    pub fn dropping(&self) -> impl Iterator<Item = NodeId> + '_ {
        let drag = match self {
            Self::Move(drag) if drag.into.is_some() => Some(drag),
            _ => None,
        };
        drag.into_iter()
            .flat_map(|d| d.origins.iter().map(|(id, _)| *id))
    }

    /// Nœuds tenus, celui sous le pointeur d'abord, et leur écart à la trame.
    pub fn held(&self) -> (Vec<NodeId>, Vec2) {
        match self {
            Self::Move(drag) => (drag.origins.iter().map(|(id, _)| *id).collect(), drag.drift),
            _ => (Vec::new(), Vec2::ZERO),
        }
    }

    /// Oublie les nœuds disparus pendant le geste (synchronisation).
    pub fn keep_only(&mut self, exists: impl Fn(NodeId) -> bool) {
        let lost = match self {
            Self::Move(drag) => {
                drag.origins.retain(|(id, _)| exists(*id));
                drag.into.take_if(|id| !exists(NodeId::System(*id)));
                drag.origins.is_empty()
            }
            Self::Link { from, .. } => !exists(NodeId::System(*from)),
            _ => false,
        };
        if lost {
            *self = Self::None;
        }
    }
}

/// Tout ce dont une image a besoin pour traiter les entrées.
pub(crate) struct Turn<'a, 'b> {
    pub ui: &'a mut egui::Ui,
    pub input: &'a CanvasInput<'b>,
    pub view: Rect,
    pub surface: &'a Response,
    pub scene: &'a mut Scene,
    pub events: &'a mut Vec<CanvasEvent>,
}

/// Cran de la trame où se trouve `at`.
fn notch_of(at: Pos2) -> (i32, i32) {
    let cell = |v: f32| (v / NOTCH).round() as i32;
    (cell(at.x), cell(at.y))
}

impl CanvasState {
    // --- Ressenti ---

    /// Signale un moment du geste, situé dans la vue.
    fn feel(&mut self, graph: SystemId, feel: Feel, at: Pos2) {
        let pan = self.pan_of(graph, Position::new(at.x, at.y));
        // Personne n'écoute : on ne garde que les derniers.
        if self.felt.len() >= MAX_FELT {
            self.felt.remove(0);
        }
        self.felt.push(Felt { feel, pan });
    }

    /// Signale un cran franchi entre deux places. Une rafale trop serrée ne ferait qu'un bruit.
    fn feel_crossing(&mut self, t: &Turn<'_, '_>, from: Pos2, to: Pos2) {
        let cell = notch_of(to);
        if cell != notch_of(from) {
            self.feel_notch(t, cell, to);
        }
    }

    /// Un cran, sauf s'il suit le précédent de trop près.
    fn feel_notch(&mut self, t: &Turn<'_, '_>, cell: (i32, i32), at: Pos2) {
        let now = t.ui.input(|i| i.time);
        if (now - self.crossed_at).abs() < CROSSING_PAUSE {
            return;
        }
        self.crossed_at = now;
        let degree = cell.0.wrapping_add(cell.1).rem_euclid(DEGREES) as u8;
        self.feel(t.input.graph, Feel::Crossed { degree }, at);
    }

    /// Après les gestes de l'image : nouvelle sélection, nouvelle cible visée.
    pub(crate) fn settle_feelings(&mut self, t: &Turn<'_, '_>) {
        let graph = t.input.graph;
        // Prendre un bloc le choisit aussi : on n'entend que la prise.
        let quiet = matches!(self.gesture, Gesture::Move(_));
        let picked = std::mem::take(&mut self.picked) && !quiet;
        let group = matches!(self.current, Some(Item::Group(..)));
        if picked && (group || !self.selection_is_empty()) {
            // Un rectangle de sélection laisse l'élément courant où il était.
            let chosen = |item: &Item| match item {
                Item::Node(id) => self.selection.nodes.contains(id),
                Item::Edge(_) | Item::Group(..) => true,
            };
            let current = self.current.filter(chosen);
            let rect = current.and_then(|item| item.rect(t.scene));
            let first = || self.selection.nodes.first();
            let rect = rect.or_else(|| t.scene.rect_of(*first()?));
            let at = rect.map_or(self.view_center(graph), |r| r.center());
            self.feel(graph, Feel::Selected, at);
        }
        let aimed = match &self.gesture {
            Gesture::Move(drag) => drag.into.map(NodeId::System),
            Gesture::Link { .. } => {
                (self.link_target(t.ui, t.view, t.scene)).map(|i| t.scene.content.nodes[i].id)
            }
            _ => None,
        };
        if aimed == self.aimed {
            return;
        }
        self.aimed = aimed;
        let possible = aimed.filter(|id| match self.gesture {
            Gesture::Link { from, .. } => link_problem(t.input.project, from, *id).is_none(),
            _ => true,
        });
        if let Some(rect) = possible.and_then(|id| t.scene.rect_of(id)) {
            self.feel(graph, Feel::Aimed, rect.center());
        }
    }

    pub(crate) fn has_focus(&self, ui: &egui::Ui) -> bool {
        self.focus.is_some_and(|id| ui.memory(|m| m.has_focus(id)))
    }

    /// Le pointeur est sur le graphe, et non sur un menu ou un panneau au-dessus.
    pub(crate) fn hovers(&self, ui: &egui::Ui) -> bool {
        let over = |id| {
            ui.ctx()
                .read_response(id)
                .is_some_and(|r| r.contains_pointer())
        };
        self.menu.is_none() && self.focus.is_some_and(over)
    }

    fn preview(&mut self, t: &mut Turn<'_, '_>, moves: impl IntoIterator<Item = (NodeId, Pos2)>) {
        let mut measure = FontMeasure {
            ctx: t.ui.ctx(),
            advances: &mut self.advances,
        };
        t.scene.preview(moves, &mut measure);
    }

    // --- Focus ---

    /// Entrée au clavier dans le graphe, et touches que le graphe garde pour lui.
    pub(crate) fn follow_focus(&mut self, t: &mut Turn<'_, '_>) {
        let id = t.surface.id;
        if std::mem::take(&mut self.wants_focus) {
            t.ui.memory_mut(|m| m.request_focus(id));
        }
        // `Response::gained_focus` manque l'arrivée par Maj+Tab, accordée en cours d'image.
        let had_focus = self.had_focus;
        self.had_focus = self.has_focus(t.ui);
        if !self.had_focus {
            return;
        }
        let arrived = !had_focus;
        let via = t.ui.memory(|m| m.focused_via());
        let by_tab = matches!(via, Some(FocusDirection::Next | FocusDirection::Previous));
        if arrived && by_tab {
            self.by_key = true;
        }
        if self.current.is_none() {
            self.current = self.first_item(t.scene);
        }
        if self.by_key && arrived {
            if let (true, Some(Item::Node(id))) = (self.selection_is_empty(), self.current) {
                self.selection = Selection::node(id);
                self.picked = true;
            }
            if let Some(item) = self.current {
                self.bring_into_view(t.scene, item, false);
            }
        }
        // Un menu ouvert a besoin des flèches et d'Échap ; Tab quitte toujours le graphe.
        let keep = self.menu.is_none();
        let filter = EventFilter {
            tab: false,
            horizontal_arrows: keep,
            vertical_arrows: keep,
            escape: keep,
        };
        t.ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
    }

    /// Le nœud le plus en haut à gauche de la vue, ou du graphe si la vue est vide.
    fn first_item(&self, scene: &Scene) -> Option<Item> {
        let visible = self.view.map(|v| self.camera(scene.graph).visible(v));
        let rank = |i: &usize| {
            let r = scene.rects[*i];
            let hidden = visible.is_some_and(|v| !v.intersects(r));
            (hidden, r.min.x + r.min.y)
        };
        (0..scene.rects.len())
            .min_by(|a, b| {
                let (a, b) = (rank(a), rank(b));
                a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
            })
            .map(|i| Item::Node(scene.content.nodes[i].id))
    }

    // --- Clavier ---

    pub(crate) fn handle_keyboard(&mut self, t: &mut Turn<'_, '_>) {
        if !self.has_focus(t.ui) || self.menu.is_some() {
            return;
        }
        for request in Self::take_clipboard_requests(t.ui) {
            self.handle_clipboard(t, request);
        }
        let mut actions = Vec::new();
        t.ui.input_mut(|i| {
            i.events.retain(|event| match event {
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    let found = action(*key, *modifiers);
                    actions.extend(found);
                    found.is_none()
                }
                _ => true,
            });
            // La lettre d'un raccourci ne doit pas s'écrire dans le champ qui prendra le focus.
            if !actions.is_empty() {
                i.events.retain(|event| !matches!(event, Event::Text(_)));
            }
        });
        for action in actions {
            if matches!(action, Action::Go { .. }) {
                t.ui.memory_mut(|m| m.move_focus(FocusDirection::None));
            }
            let zooming = matches!(action, Action::Zoom(_) | Action::ActualSize | Action::Fit);
            self.by_key |= !zooming;
            if self.current.is_none() {
                self.current = self.first_item(t.scene);
            }
            self.act(t, action);
        }
    }

    fn act(&mut self, t: &mut Turn<'_, '_>, action: Action) {
        let graph = t.input.graph;
        let linking = match self.gesture {
            Gesture::Link { from, by_key: true } => Some(from),
            _ => None,
        };
        match action {
            Action::Go { dir, extend } => self.go(t, dir, extend, linking),
            Action::Open => match (linking, self.current) {
                (Some(from), Some(Item::Node(to))) => self.finish_link(t, from, to),
                (None, Some(Item::Node(id))) => t.events.push(open_event(t.input, id)),
                _ => {}
            },
            Action::Cancel => match std::mem::take(&mut self.gesture) {
                // Échap rend d'abord leur place aux nœuds coupés, sans toucher à la sélection.
                Gesture::None if self.cancel_cut(t.ui.ctx(), t.input.project) => {}
                Gesture::None => {
                    self.selection = Selection::default();
                    // Un groupe n'est montré que comme élément courant : on revient à son départ.
                    if let Some(group @ Item::Group(..)) = self.current {
                        self.current = group.ends(t.scene).map(|(from, _)| Item::Node(from));
                    }
                }
                Gesture::Link { from, by_key: true } => {
                    self.select_item(Item::Node(NodeId::System(from)));
                }
                Gesture::Move(drag) => {
                    DragAndDrop::clear_payload(t.ui.ctx());
                    self.preview(t, drag.origins);
                    self.gesture = Gesture::Cancelled;
                }
                Gesture::Marquee { base, .. } => {
                    self.selection.nodes = base;
                    self.gesture = Gesture::Cancelled;
                }
                _ => self.gesture = Gesture::Cancelled,
            },
            Action::Fit => self.fit_now(t.view, t.scene),
            Action::Zoom(factor) => {
                let zoom = self.camera(graph).zoom * factor;
                self.zoom_around(t, t.view.center(), zoom);
            }
            Action::ActualSize => self.zoom_around(t, t.view.center(), 1.0),
            // Pendant un lien au clavier, les autres actions attendent.
            _ if linking.is_some() => {}
            Action::Nudge(dir) => self.nudge(t, dir * GRID),
            Action::Parent => {
                if graph != t.input.project.root() {
                    t.events.push(CanvasEvent::OpenParent);
                }
            }
            Action::Rename => {
                let targets = self.targets();
                if let [id] = targets[..]
                    && !matches!(id, EntityId::Dependency(_))
                {
                    t.events.push(CanvasEvent::Rename(id));
                }
            }
            Action::Delete => self.delete(t.events),
            Action::SelectAll => {
                let nodes = t.scene.content.nodes.iter().map(|n| n.id).collect();
                self.select(Selection {
                    nodes,
                    dependency: None,
                });
            }
            Action::NewSystem => {
                let events = self.create_system(t.input);
                t.events.extend(events);
            }
            Action::NewClass => {
                let events = self.create_class(t.input);
                t.events.extend(events);
            }
            Action::NewOperation => {
                let events = self.create_node(t.input, NewNode::System(SystemKind::Action));
                t.events.extend(events);
            }
            Action::NewMenu => {
                let center = self.camera(graph).center;
                self.open_menu(Target::Create(center), Some(t.view.center()));
            }
            Action::Link => {
                if let Some(Item::Node(NodeId::System(from))) = self.current {
                    self.start_link(t.input, t.scene, from);
                }
            }
            Action::NextEdge { back } => self.next_edge(t.scene, back),
            Action::Menu => {
                let Some(item) = self.current else {
                    self.open_menu(Target::Background(self.camera(graph).center), None);
                    return;
                };
                self.bring_into_view(t.scene, item, false);
                let target = match item {
                    Item::Node(id) => Target::Node(id),
                    Item::Edge(id) => Target::Dependency(id),
                    Item::Group(..) => return,
                };
                self.select_for_menu(item);
                let rect = item.rect(t.scene).unwrap_or(Rect::ZERO);
                let at = self.camera(graph).to_screen(t.view, rect.center());
                self.open_menu(target, Some(at));
            }
        }
    }

    fn go(&mut self, t: &mut Turn<'_, '_>, dir: Vec2, extend: bool, linking: Option<SystemId>) {
        let Some(from) = self.current.and_then(|item| item.rect(t.scene)) else {
            return;
        };
        let nodes = &t.scene.content.nodes;
        let accept = |i: usize| linking.is_none() || nodes[i].system().is_some();
        let here = match self.current {
            Some(Item::Node(id)) => t.scene.rank(id),
            _ => None,
        };
        let back = self.step.and_then(|(start, end, way)| {
            let there = t.scene.rank(start)?;
            let reverse = way == -dir && Some(end) == here.map(|i| nodes[i].id);
            (reverse && accept(there)).then_some(there)
        });
        // Des nœuds exactement empilés se parcourent un à un, avant d'aller voir plus loin.
        let stacked = here.and_then(|here| {
            let same =
                |i: &usize| accept(*i) && t.scene.rects[*i].center().distance(from.center()) <= 1.0;
            if dir.x + dir.y > 0.0 {
                (here + 1..nodes.len()).find(same)
            } else {
                (0..here).rev().find(same)
            }
        });
        let found = back
            .or(stacked)
            .or_else(|| neighbor(&t.scene.rects, from, dir, accept));
        let Some(next) = found else { return };
        let item = Item::Node(nodes[next].id);
        self.step = here.map(|i| (nodes[i].id, nodes[next].id, dir));
        self.current = Some(item);
        self.bring_into_view(t.scene, item, false);
        if linking.is_some() {
            return;
        }
        match item {
            Item::Node(id) if extend => {
                self.selection.dependency = None;
                self.picked |= self.selection.nodes.insert(id);
                self.pending = None;
            }
            _ => self.select_item(item),
        }
    }

    /// Parcourt les dépendances de l'élément courant.
    fn next_edge(&mut self, scene: &Scene, back: bool) {
        let home = match self.current {
            Some(Item::Node(id)) => id,
            Some(item) => {
                // Une dépendance qu'on vient de créer n'a pas été atteinte depuis un nœud.
                let Some((from, to)) = item.ends(scene) else {
                    return;
                };
                let known = self.edge_home.filter(|id| *id == from || *id == to);
                known.unwrap_or(from)
            }
            None => return,
        };
        let Some(rank) = scene.rank(home) else { return };
        let edges = scene.content.edges.iter().enumerate();
        let mut around: Vec<(bool, Item)> = edges
            .filter(|(_, e)| e.from == rank || e.to == rank)
            .filter_map(|(i, e)| Some((e.to == rank, Item::of_edge(scene, i)?)))
            .collect();
        // Ce dont le nœud dépend d'abord, puis ce qui dépend de lui.
        around.sort_by_key(|(incoming, _)| *incoming);
        if around.is_empty() {
            return;
        }
        let at = around
            .iter()
            .position(|(_, item)| Some(*item) == self.current);
        let next = match (at, back) {
            (Some(i), false) => (i + 1) % around.len(),
            (Some(i), true) => (i + around.len() - 1) % around.len(),
            (None, false) => 0,
            (None, true) => around.len() - 1,
        };
        let item = around[next].1;
        self.select_item(item);
        self.edge_home = Some(home);
        self.bring_into_view(scene, item, false);
    }

    fn nudge(&mut self, t: &mut Turn<'_, '_>, delta: Vec2) {
        let nodes = self.target_nodes();
        let moves: Vec<(NodeId, Pos2)> = nodes
            .into_iter()
            .filter_map(|id| Some((id, t.scene.rect_of(id)?.min + delta)))
            .collect();
        if moves.is_empty() {
            return;
        }
        t.events.push(move_command(&moves));
        // Le nœud courant donne le cran ; sinon le premier.
        let lead = |(id, _): &&(NodeId, Pos2)| self.current == Some(Item::Node(*id));
        let lead = moves.iter().find(lead).or(moves.first()).map(|(_, at)| *at);
        self.preview(t, moves);
        if let Some(at) = lead {
            // Chaque appui répond, même quand son pas est plus court qu'un cran de la trame.
            let step = delta.length().max(1.0);
            self.feel_notch(
                t,
                ((at.x / step).round() as i32, (at.y / step).round() as i32),
                at,
            );
        }
        t.scene.expire();
        if let Some(item) = self.current {
            self.bring_into_view(t.scene, item, false);
        }
    }

    // --- Sélection ---

    /// Change la sélection à la demande de l'utilisateur.
    pub(crate) fn select(&mut self, selection: Selection) {
        self.picked |= self.selection != selection;
        self.selection = selection;
        self.pending = None;
    }

    pub(crate) fn select_item(&mut self, item: Item) {
        // Un groupe ne passe pas par la sélection.
        self.picked |= matches!(item, Item::Group(..)) && self.current != Some(item);
        self.current = Some(item);
        self.select(match item {
            Item::Node(id) => Selection::node(id),
            Item::Edge(id) => Selection::dependency(id),
            Item::Group(..) => Selection::default(),
        });
    }

    /// Un menu ouvert sur un nœud de la sélection porte sur toute la sélection.
    pub(crate) fn select_for_menu(&mut self, item: Item) {
        match item {
            Item::Node(id) if self.selection.nodes.contains(&id) => self.current = Some(item),
            _ => self.select_item(item),
        }
    }

    fn toggle(&mut self, id: NodeId) {
        self.current = Some(Item::Node(id));
        self.pending = None;
        self.selection.dependency = None;
        self.picked = true;
        if !self.selection.nodes.remove(&id) {
            self.selection.nodes.insert(id);
        }
    }

    /// Nœuds visés par une action : la sélection, sinon l'élément courant s'il est bien visible.
    pub(crate) fn target_nodes(&self) -> Vec<NodeId> {
        match self.current {
            Some(Item::Node(id)) if self.selection_is_empty() && self.by_key => vec![id],
            _ => self.selection.nodes.iter().copied().collect(),
        }
    }

    pub(crate) fn targets(&self) -> Vec<EntityId> {
        match self.selection.dependency {
            Some(id) => vec![EntityId::Dependency(id)],
            None => self
                .target_nodes()
                .into_iter()
                .map(EntityId::from)
                .collect(),
        }
    }

    pub(crate) fn delete(&mut self, events: &mut Vec<CanvasEvent>) {
        let targets = self.targets();
        if !targets.is_empty() {
            events.push(CanvasEvent::Execute(Command::Delete(targets)));
        }
    }

    // --- Caméra ---

    pub(crate) fn fit_now(&mut self, view: Rect, scene: &Scene) {
        if !scene.rects.is_empty() {
            self.cameras.insert(scene.graph, framing(view, scene));
        }
    }

    fn zoom_around(&mut self, t: &Turn<'_, '_>, anchor: Pos2, zoom: f32) {
        let camera = self.cameras.entry(t.input.graph).or_default();
        camera.zoom_at(t.view, anchor, zoom);
    }

    /// Molette : zoom vers le curseur. Pavé tactile : deux doigts déplacent, pincer zoome. Le réglage
    /// [`crate::WheelMode`] corrige la supposition quand elle se trompe.
    fn handle_scroll(&mut self, t: &Turn<'_, '_>, pointer: Pos2) {
        let (wheel, scroll, pinch, shift) = t.ui.input(|i| {
            for event in &i.events {
                if let Event::MouseWheel {
                    unit,
                    delta,
                    source,
                    ..
                } = event
                {
                    self.wheel = is_wheel(*unit, *delta, *source);
                }
            }
            (
                self.wheel,
                i.smooth_scroll_delta(),
                i.zoom_delta(),
                i.modifiers.shift,
            )
        });
        let camera = self.cameras.entry(t.input.graph).or_default();
        if pinch != 1.0 {
            camera.zoom_at(t.view, pointer, camera.zoom * pinch);
        } else if scroll != Vec2::ZERO {
            if t.input.wheel.zooms(wheel, shift) {
                let factor = (scroll.y / 220.0).exp();
                camera.zoom_at(t.view, pointer, camera.zoom * factor);
            } else {
                camera.pan(scroll);
            }
        }
        if let Some(touch) = t.ui.ctx().multi_touch() {
            camera.pan(touch.translation_delta);
        }
    }

    // --- Souris ---

    pub(crate) fn handle_pointer(&mut self, t: &mut Turn<'_, '_>) {
        let (pointer, press_origin, pressed, modifiers, space) = t.ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.press_origin(),
                i.pointer.any_pressed(),
                i.modifiers,
                i.key_down(Key::Space),
            )
        });
        let space = space && !t.ui.ctx().text_edit_focused();
        let over = t.surface.contains_pointer() && self.menu.is_none();
        let Some(pointer) = pointer else {
            self.hovered = None;
            return;
        };
        if over {
            self.handle_scroll(t, pointer);
        }
        if t.surface.is_pointer_button_down_on() && pressed {
            self.by_key = false;
            self.wants_focus = true;
        }
        let camera = self.camera(t.input.graph);
        let at = camera.to_world(t.view, pointer);
        // Bouton tenu : ce qu'on survolait en appuyant reste la prise.
        if pressed || !t.surface.is_pointer_button_down_on() {
            self.update_hover(t, over, pointer);
        }

        let dragged = |b| t.surface.dragged_by(b);
        if dragged(PointerButton::Middle) || dragged(PointerButton::Secondary) {
            self.pan(t);
        }
        if t.surface.drag_started_by(PointerButton::Primary) {
            let origin = press_origin.unwrap_or(pointer);
            self.start_drag(t, origin, modifiers, space);
        }
        if dragged(PointerButton::Primary) {
            self.continue_drag(t, at);
        }
        if t.surface.drag_stopped() {
            self.finish_drag(t, at);
        }
        self.handle_clicks(t, at, modifiers);
        if over {
            self.show_cursor(t, space);
        }
    }

    fn update_hover(&mut self, t: &Turn<'_, '_>, over: bool, pointer: Pos2) {
        let camera = self.camera(t.input.graph);
        let at = camera.to_world(t.view, pointer);
        let on_top = |id| self.selection.nodes.contains(&id);
        let under = t
            .scene
            .node_at(at, on_top)
            .map(|i| t.scene.content.nodes[i].id);
        // Le survol tient jusqu'aux poignées, posées juste à l'extérieur du nœud.
        let reach = (HANDLE_OFFSET + 10.0) / camera.zoom;
        let still = self.hovered.filter(|id| {
            let rect = t.scene.rect_of(*id);
            rect.is_some_and(|r| r.expand(reach).contains(at))
        });
        self.hovered = if over { under.or(still) } else { None };
    }

    /// Système qui montre ses poignées : celui survolé, sinon le seul sélectionné.
    pub(crate) fn handle_owner(&self, scene: &Scene, zoom: f32) -> Option<usize> {
        if zoom < DETAIL_ZOOM * 0.6 {
            return None;
        }
        let mut selected = self.selection.nodes.iter();
        let only = selected.next().filter(|_| selected.next().is_none());
        let id = self.hovered.as_ref().or(only.filter(|_| !self.by_key))?;
        let i = scene.rank(*id)?;
        scene.content.nodes[i].system().map(|_| i)
    }

    fn pan(&mut self, t: &Turn<'_, '_>) {
        let camera = self.cameras.entry(t.input.graph).or_default();
        camera.pan(t.surface.drag_delta());
        t.ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }

    fn start_drag(
        &mut self,
        t: &mut Turn<'_, '_>,
        origin: Pos2,
        modifiers: egui::Modifiers,
        space: bool,
    ) {
        if space {
            self.gesture = Gesture::Pan;
            return;
        }
        let camera = self.camera(t.input.graph);
        let from = camera.to_world(t.view, origin);
        let pencil = Pencil {
            painter: t.ui.painter().clone(),
            view: t.view,
            camera,
            palette: t.input.palette,
            flagged: t.input.flagged,
        };
        if let Some(i) = self.handle_owner(t.scene, camera.zoom)
            && handle_under(&pencil, t.scene, i, origin).is_some()
            && let NodeId::System(id) = t.scene.content.nodes[i].id
        {
            self.gesture = Gesture::Link {
                from: id,
                by_key: false,
            };
            return;
        }
        let adding = modifiers.shift || modifiers.command;
        let on_top = |id| self.selection.nodes.contains(&id);
        let Some(i) = t.scene.node_at(from, on_top) else {
            let base = if adding {
                self.selection.nodes.clone()
            } else {
                BTreeSet::new()
            };
            self.gesture = Gesture::Marquee { from, base };
            return;
        };
        let held = t.scene.content.nodes[i].id;
        if !self.selection.nodes.contains(&held) {
            if adding {
                self.toggle(held);
            } else {
                self.select_item(Item::Node(held));
            }
        }
        self.current = Some(Item::Node(held));
        let mut origins = vec![(held, t.scene.rects[i].min)];
        let others = self.selection.nodes.iter().filter(|id| **id != held);
        origins.extend(others.filter_map(|id| Some((*id, t.scene.rect_of(*id)?.min))));
        let center = t.scene.rects[i].center();
        let nodes = origins.iter().map(|(id, _)| *id).collect();
        DragAndDrop::set_payload(t.ui.ctx(), DraggedNodes(nodes));
        self.gesture = Gesture::Move(MoveNodes {
            from,
            origins,
            delta: Vec2::ZERO,
            drift: Vec2::ZERO,
            into: None,
        });
        self.feel(t.input.graph, Feel::Lifted, center);
    }

    fn continue_drag(&mut self, t: &mut Turn<'_, '_>, at: Pos2) {
        let camera = self.camera(t.input.graph);
        let inside = t.view.contains(camera.to_screen(t.view, at));
        match &mut self.gesture {
            Gesture::Pan => self.pan(t),
            Gesture::Marquee { from, base } => {
                let area = Rect::from_two_pos(*from, at);
                let mut nodes = base.clone();
                let inside = t.scene.rects.iter().zip(&t.scene.content.nodes);
                nodes.extend(
                    inside
                        .filter(|(r, _)| area.intersects(**r))
                        .map(|(_, n)| n.id),
                );
                // Pas de signal à chaque image : il vient quand on relâche.
                self.selection = Selection {
                    nodes,
                    dependency: None,
                };
                self.pending = None;
            }
            Gesture::Move(drag) => {
                // egui reprend la charge sur Échap, avant que le graphe ne voie la touche.
                if !DragAndDrop::has_payload_of_type::<DraggedNodes>(t.ui.ctx()) {
                    let origins = std::mem::take(&mut drag.origins);
                    self.preview(t, origins);
                    self.gesture = Gesture::Cancelled;
                    return;
                }
                let (before, place) = (drag.delta, drag.place());
                drag.drag_to(at);
                drag.into = inside
                    .then(|| drop_target(t.scene, at, &drag.origins))
                    .flatten();
                if drag.delta != before {
                    let moves: Vec<_> = drag.positions().collect();
                    let now = drag.place();
                    self.preview(t, moves);
                    if let (Some(from), Some(to)) = (place, now) {
                        self.feel_crossing(t, from, to);
                    }
                }
            }
            _ => {}
        }
    }

    fn finish_drag(&mut self, t: &mut Turn<'_, '_>, at: Pos2) {
        // Un lien au clavier ne dépend pas du bouton de la souris.
        if matches!(self.gesture, Gesture::Link { by_key: true, .. }) {
            return;
        }
        let gesture = std::mem::take(&mut self.gesture);
        // Sans focus sur le graphe, c'est egui qui interrompt le glisser sur Échap.
        let escaped =
            t.ui.input(|i| i.key_down(Key::Escape) || i.key_pressed(Key::Escape));
        if let (Gesture::Move(drag), false) = (&gesture, escaped) {
            let at = drag.place().unwrap_or(at);
            self.feel(t.input.graph, Feel::Dropped, at);
        }
        match gesture {
            Gesture::Marquee { base, .. } => {
                self.picked |= self.selection.nodes != base;
            }
            Gesture::Move(drag)
                if !DragAndDrop::has_payload_of_type::<DraggedNodes>(t.ui.ctx()) =>
            {
                // Déposés ailleurs : c'est la cible qui les déplace.
                self.preview(t, drag.origins);
            }
            Gesture::Move(drag) if drag.into.is_some() => {
                DragAndDrop::clear_payload(t.ui.ctx());
                let nodes: Vec<_> = drag.origins.iter().map(|(id, _)| *id).collect();
                if let Some(into) = drag.into {
                    self.landing = Some(Landing::Into(into));
                    let command = move_into(t.input.project, &nodes, into);
                    t.events.push(CanvasEvent::Execute(command));
                }
                t.scene.expire();
                t.ui.ctx().request_repaint();
            }
            Gesture::Move(drag) => {
                DragAndDrop::clear_payload(t.ui.ctx());
                self.landing = Some(Landing::Here);
                if drag.delta == Vec2::ZERO {
                    return;
                }
                let moves: Vec<_> = drag.positions().collect();
                t.events.push(move_command(&moves));
                t.scene.expire();
                t.ui.ctx().request_repaint();
            }
            Gesture::Link { from, .. } => {
                if let Some(i) = t.scene.node_at(at, |_| false) {
                    self.finish_link(t, from, t.scene.content.nodes[i].id);
                }
            }
            _ => {}
        }
    }

    fn handle_clicks(&mut self, t: &mut Turn<'_, '_>, at: Pos2, modifiers: egui::Modifiers) {
        let primary = t.surface.clicked_by(PointerButton::Primary);
        let secondary = t.surface.secondary_clicked();
        if !primary && !secondary {
            return;
        }
        let on_top = |id| self.selection.nodes.contains(&id);
        let node = t
            .scene
            .node_at(at, on_top)
            .map(|i| t.scene.content.nodes[i].id);
        let zoom = self.camera(t.input.graph).zoom;
        let edge = match node {
            Some(_) => None,
            None => t.scene.edge_at(at, 6.0 / zoom),
        };
        let edge = edge.and_then(|i| Item::of_edge(t.scene, i));
        if let Gesture::Link { from, by_key: true } = self.gesture {
            match node {
                Some(to) if primary => self.finish_link(t, from, to),
                _ => self.gesture = Gesture::None,
            }
            return;
        }
        if secondary {
            let (item, target) = match (node, edge) {
                (Some(id), _) => (Some(Item::Node(id)), Target::Node(id)),
                (None, Some(Item::Edge(id))) => (Some(Item::Edge(id)), Target::Dependency(id)),
                _ => (None, Target::Background(at)),
            };
            match item {
                Some(item) => self.select_for_menu(item),
                None => self.select(Selection::default()),
            }
            self.open_menu(target, t.ui.ctx().pointer_interact_pos());
            return;
        }
        let double = t.surface.double_clicked_by(PointerButton::Primary);
        match (node, edge) {
            (Some(id), _) if double => self.open_or_rename(t, id, at),
            (Some(id), _) if modifiers.shift || modifiers.command => self.toggle(id),
            (Some(id), _) => self.select_item(Item::Node(id)),
            (None, Some(edge)) => {
                self.select_item(edge);
                self.edge_home = edge.ends(t.scene).map(|(from, _)| from);
            }
            (None, None) if double => {
                let new = NewNode::System(SystemKind::Standard);
                let events = self.create_node_at(t.input, new, corner_under(at, new));
                t.events.extend(events);
            }
            (None, None) if !modifiers.shift && !modifiers.command => {
                self.select(Selection::default());
                self.current = None;
            }
            (None, None) => {}
        }
    }

    /// Double-clic : ouvre un système, va à la cible d'une référence, renomme une classe, une
    /// feuille ou le membre visé.
    fn open_or_rename(&mut self, t: &mut Turn<'_, '_>, id: NodeId, at: Pos2) {
        self.select_item(Item::Node(id));
        match id {
            NodeId::System(_) => t.events.push(open_event(t.input, id)),
            NodeId::Class(_) => {
                let row = t.scene.rank(id).and_then(|i| {
                    let detailed = self.camera(t.input.graph).zoom >= DETAIL_ZOOM;
                    let y = at.y - t.scene.rects[i].top();
                    t.scene.layouts[i].row_at(y).filter(|_| detailed)
                });
                t.events.push(CanvasEvent::Rename(row.unwrap_or(id.into())));
            }
        }
    }

    fn show_cursor(&self, t: &Turn<'_, '_>, space: bool) {
        let reference = self
            .hovered
            .and_then(|id| t.scene.rank(id))
            .is_some_and(|i| {
                t.scene.content.nodes[i].kind()
                    == crate::content::Kind::System(SystemKind::Reference)
            });
        let icon = match &self.gesture {
            Gesture::Move(_) => Some(CursorIcon::Move),
            Gesture::Link { by_key: false, .. } => Some(CursorIcon::Crosshair),
            Gesture::None if space => Some(CursorIcon::Grab),
            // Une référence mène ailleurs, comme un lien.
            Gesture::None if reference => Some(CursorIcon::PointingHand),
            _ => None,
        };
        if let Some(icon) = icon {
            t.ui.ctx().set_cursor_icon(icon);
        }
    }

    // --- Liens ---

    /// Choix de la cible au clavier, en proposant d'abord le plus proche système possible.
    pub(crate) fn start_link(&mut self, input: &CanvasInput<'_>, scene: &Scene, from: SystemId) {
        let Some(origin) = scene.rect_of(NodeId::System(from)) else {
            return;
        };
        self.gesture = Gesture::Link { from, by_key: true };
        self.by_key = true;
        let nearest = scene
            .content
            .nodes
            .iter()
            .zip(&scene.rects)
            .filter(|(n, _)| link_problem(input.project, from, n.id).is_none())
            .min_by(|(_, a), (_, b)| {
                let distance = |r: &Rect| r.center().distance(origin.center());
                distance(a).total_cmp(&distance(b))
            });
        if let Some((node, _)) = nearest {
            let item = Item::Node(node.id);
            self.current = Some(item);
            self.bring_into_view(scene, item, false);
        }
    }

    fn finish_link(&mut self, t: &mut Turn<'_, '_>, from: SystemId, to: NodeId) {
        let NodeId::System(target) = to else { return };
        let created = self.create_dependency(t.input, from, target);
        // Cible refusée au clavier : on reste dans le choix, la raison est affichée.
        if !created.is_empty() {
            self.gesture = Gesture::None;
            t.events.extend(created);
        }
    }

    /// Cible du lien en cours : le nœud courant au clavier, celui sous le pointeur sinon.
    fn link_target(&self, ui: &egui::Ui, view: Rect, scene: &Scene) -> Option<usize> {
        match self.gesture {
            Gesture::Link { by_key: true, .. } => match self.current? {
                Item::Node(id) => scene.rank(id),
                _ => None,
            },
            Gesture::Link { .. } => {
                let pointer = ui.input(|i| i.pointer.interact_pos())?;
                let at = self.camera(scene.graph).to_world(view, pointer);
                scene.node_at(at, |_| false)
            }
            _ => None,
        }
    }

    pub(crate) fn paint_gesture(
        &self,
        ui: &egui::Ui,
        pencil: &Pencil<'_>,
        scene: &Scene,
        input: &CanvasInput<'_>,
    ) {
        let pointer = ui.input(|i| i.pointer.interact_pos());
        match &self.gesture {
            Gesture::Marquee { from, .. } => {
                if let Some(pointer) = pointer {
                    let start = pencil.camera.to_screen(pencil.view, *from);
                    pencil.marquee(Rect::from_two_pos(start, pointer));
                }
            }
            Gesture::Link { from, by_key } => {
                let Some(origin) = scene.rect_of(NodeId::System(*from)) else {
                    return;
                };
                let target = self.link_target(ui, pencil.view, scene);
                let problem = target
                    .and_then(|i| link_problem(input.project, *from, scene.content.nodes[i].id));
                let at_origin = target.is_some_and(|i| scene.rects[i] == origin);
                let kind = |i: usize| scene.content.nodes[i].kind();
                if let Some(i) = target.filter(|_| !at_origin) {
                    pencil.target(scene.rects[i], kind(i), problem.is_none());
                }
                let end = if *by_key {
                    target.map(|i| {
                        let rect = pencil.rect(scene.rects[i]).expand(6.0);
                        let start = pencil.rect(origin).center();
                        let mut end = entry_point(rect, start);
                        // Par la gauche d'un point de sortie : jusque dans l'encoche.
                        if end.x <= rect.left() && kind(i).is_exit_point() {
                            let depth = NOTCH_DEPTH * pencil.camera.zoom;
                            end.x += notch_depth(rect, depth, end.y);
                        }
                        end
                    })
                } else {
                    pointer
                };
                if let Some(end) = end.filter(|_| !at_origin) {
                    let kind = scene.rank(NodeId::System(*from)).map(kind);
                    let kind = kind.unwrap_or(Kind::System(SystemKind::Standard));
                    pencil.rubber_band(origin, kind, end, problem.is_none());
                }
                let text = match problem {
                    Some(key) if !at_origin || *by_key => input.lang.tr(key),
                    _ if *by_key => input.lang.tr("canvas.link_hint_keyboard"),
                    _ => input.lang.tr("canvas.link_hint_pointer"),
                };
                let rect = pencil.hint(text, problem.is_some() && !at_origin);
                crate::accessibility::announce(ui, "hint", rect, text);
            }
            Gesture::Move(MoveNodes {
                into: Some(into),
                origins,
                ..
            }) => {
                let node = NodeId::System(*into);
                let (Some(rect), Some(i)) = (scene.rect_of(node), scene.rank(node)) else {
                    return;
                };
                pencil.target(rect, scene.content.nodes[i].kind(), true);
                let lang = input.lang;
                let name = &scene.content.nodes[i].name;
                let held = origins.first().and_then(|(id, _)| scene.rank(*id));
                let text = match (origins.len(), held) {
                    (1, Some(held)) => {
                        let node = &scene.content.nodes[held].name;
                        lang.tr_with("canvas.drop_into_one", &[("node", node), ("name", name)])
                    }
                    (n, _) => {
                        let n = n.to_string();
                        lang.tr_with("canvas.drop_into_many", &[("n", &n), ("name", name)])
                    }
                };
                let rect = pencil.hint(&text, false);
                crate::accessibility::announce(ui, "hint", rect, &text);
            }
            Gesture::None => {
                let count = self.cut_count(input.project);
                if count > 0 {
                    let key = match count {
                        1 => "canvas.cut_hint_one",
                        _ => "canvas.cut_hint_many",
                    };
                    let n = count.to_string();
                    let text =
                        crate::command_key(ui.ctx().os(), input.lang.tr_with(key, &[("n", &n)]));
                    let rect = pencil.hint(&text, false);
                    crate::accessibility::announce(ui, "hint", rect, &text);
                }
            }
            _ => {}
        }
    }
}

/// Système sous `at` qui peut recevoir les nœuds tenus. Le nœud le plus haut décide : une classe
/// posée sur un système ne laisse pas déposer dans celui-ci. Un système dont le genre refuse
/// l'un des nœuds (une feuille, un externe pour autre chose qu'une action) n'en reçoit aucun.
fn drop_target(scene: &Scene, at: Pos2, held: &[(NodeId, Pos2)]) -> Option<SystemId> {
    let is_held = |id: NodeId| held.iter().any(|(h, _)| *h == id);
    let top = (0..scene.rects.len())
        .rev()
        .filter(|i| scene.rects[*i].contains(at))
        .find(|i| !is_held(scene.content.nodes[*i].id))?;
    let NodeId::System(id) = scene.content.nodes[top].id else {
        return None;
    };
    let Kind::System(kind) = scene.content.nodes[top].kind() else {
        return None;
    };
    let accepts =
        |(node, _): &(NodeId, Pos2)| match scene.rank(*node).map(|i| scene.content.nodes[i].kind())
        {
            Some(Kind::System(child)) => kind.accepts_child(child),
            Some(Kind::Class(_)) => kind.accepts_classes(),
            None => false,
        };
    held.iter().all(accepts).then_some(id)
}

/// Ce qu'« ouvrir » veut dire pour ce nœud : entrer dans un système, aller à la cible d'une
/// référence, ou nommer une feuille ou une classe dans l'inspecteur.
fn open_event(input: &CanvasInput<'_>, id: NodeId) -> CanvasEvent {
    let NodeId::System(system) = id else {
        return CanvasEvent::Rename(id.into());
    };
    match input.project.system(system).map(|s| s.kind) {
        Some(SystemKind::Reference) => CanvasEvent::OpenReferenceTarget(system),
        Some(kind) if kind.is_leaf() => CanvasEvent::Rename(id.into()),
        _ => CanvasEvent::OpenSystem(system),
    }
}

/// Poignée de liaison sous `pointer`, pour le nœud au rang `i`.
pub(crate) fn handle_under(
    pencil: &Pencil<'_>,
    scene: &Scene,
    i: usize,
    pointer: Pos2,
) -> Option<Side> {
    let (rect, kind) = (scene.rects[i], scene.content.nodes[i].kind());
    Side::ALL
        .into_iter()
        .find(|side| pencil.handle_at(rect, *side, kind).distance(pointer) <= 11.0)
}

/// Point du bord de `rect` par où entre une droite venant de `from`.
fn entry_point(rect: Rect, from: Pos2) -> Pos2 {
    let center = rect.center();
    let d = from - center;
    let scale = (rect.width() / 2.0 / d.x.abs().max(0.01))
        .min(rect.height() / 2.0 / d.y.abs().max(0.01))
        .min(1.0);
    pos2(center.x + d.x * scale, center.y + d.y * scale)
}

fn move_command(moves: &[(NodeId, Pos2)]) -> CanvasEvent {
    let moves = moves.iter().map(|(id, p)| (*id, Position::new(p.x, p.y)));
    CanvasEvent::Execute(Command::MoveNodes(moves.collect()))
}

/// Les plateformes qui ne disent pas la source (Windows) envoient des crans entiers pour une
/// molette, des fractions ou un mouvement latéral pour un pavé tactile.
fn is_wheel(unit: MouseWheelUnit, delta: Vec2, source: MouseWheelSource) -> bool {
    match source {
        MouseWheelSource::Wheel => true,
        MouseWheelSource::Trackpad | MouseWheelSource::Momentum => false,
        MouseWheelSource::Unknown => {
            unit != MouseWheelUnit::Point && delta.x == 0.0 && delta.y.fract() == 0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn the_held_node_lands_on_the_grid_and_the_others_follow() {
        let ids = [0, 1].map(|_| NodeId::System(SystemId::new()));
        let mut drag = MoveNodes {
            into: None,
            drift: Vec2::ZERO,
            from: pos2(50.0, 50.0),
            origins: vec![(ids[0], pos2(3.0, 0.0)), (ids[1], pos2(100.0, 5.0))],
            delta: Vec2::ZERO,
        };
        drag.drag_to(pos2(72.0, 61.0));
        let found: Vec<_> = drag.positions().map(|(_, p)| p).collect();
        assert_eq!(found, [pos2(24.0, 8.0), pos2(121.0, 13.0)]);
        // Ce qui manque pour être exactement sous le pointeur.
        assert_eq!(drag.drift, vec2(1.0, 3.0));
    }

    #[test]
    fn wheels_are_told_from_trackpads() {
        let guess = |unit, delta| is_wheel(unit, delta, MouseWheelSource::Unknown);
        assert!(guess(MouseWheelUnit::Line, vec2(0.0, 1.0)));
        assert!(!guess(MouseWheelUnit::Line, vec2(0.0, 0.2)));
        assert!(!guess(MouseWheelUnit::Line, vec2(1.0, 0.0)));
        assert!(!guess(MouseWheelUnit::Point, vec2(0.0, 12.0)));
    }

    #[test]
    fn a_link_enters_by_the_facing_border() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 50.0));
        assert_eq!(entry_point(rect, pos2(-200.0, 25.0)), pos2(0.0, 25.0));
        assert_eq!(entry_point(rect, pos2(50.0, 500.0)), pos2(50.0, 50.0));
    }
}

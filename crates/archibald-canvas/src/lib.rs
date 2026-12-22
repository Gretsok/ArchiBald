//! Identité visuelle et graphe nodal. Le graphe lit un [`Project`] et renvoie des
//! [`CanvasEvent`] : il ne modifie jamais le projet lui-même.
//!
//! La géométrie, la mise en page et le tracé des flèches sont purs et testés sans interface
//! (`geometry`, `camera`, `content`, `layout`, `routing`) ; `scene` les mémorise ; `paint`,
//! `interaction`, `menu`, `tips` et `accessibility` parlent à egui.

mod accessibility;
mod anim;
mod camera;
mod clipboard;
mod content;
mod create;
mod effects;
mod feel;
mod flourish;
mod geometry;
pub mod glyph;
mod interaction;
mod keyboard;
mod layout;
mod marks;
mod menu;
mod paint;
mod routing;
mod scene;
mod text;
pub mod theme;
mod tips;

use accessibility::Item;
use archibald_core::{Command, DependencyId, EntityId, Fragment, NodeId, Project, SystemId};
use archibald_i18n::Lang;
use camera::Camera;
use content::EdgeKind;
use effects::{Arrow, Card, EffectsFrame, GestureEffects, Landing};
use egui::{Painter, Pos2, Rect, Sense, UiBuilder};
use interaction::Gesture;
use layout::Measure;
use paint::{Highlight, Pencil};
use scene::Scene;
use std::collections::{BTreeSet, HashMap, HashSet};
use text::{Advances, AtlasWatch, FontMeasure, NodeText};
use theme::Palette;

pub use clipboard::{DraggedNodes, move_into};
pub use create::{NewNode, NewNodeGroup, creatable};
pub use feel::{Effects, Feel, Felt};
pub use menu::command_key;

/// Ce que l'utilisateur a demandé pendant cette image.
// Quelques événements par image tout au plus : mettre la commande en boîte compliquerait chaque
// émetteur sans rien gagner.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum CanvasEvent {
    Execute(Command),
    OpenSystem(SystemId),
    /// Remonter au système parent.
    OpenParent,
    /// Donner le focus au champ « nom » de cet élément dans l'inspecteur (après création, F2).
    Rename(EntityId),
    /// Aller à la cible de cette référence (double-clic sur un nœud référence). Porte la
    /// référence elle-même : l'application la résout (`Project::resolve`) et ouvre le graphe qui
    /// contient la cible.
    OpenReferenceTarget(SystemId),
    /// Montrer toutes les références qui visent ce système (menu contextuel du système
    /// référencé ; `Project::references_to`).
    ShowReferences(SystemId),
    /// Créer un renvoi à cet endroit (coin haut-gauche, coordonnées du graphe) : l'application
    /// fait choisir sa cible, puis le crée en une seule commande.
    NewReference(archibald_core::Position),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub nodes: BTreeSet<NodeId>,
    pub dependency: Option<DependencyId>,
}

impl Selection {
    fn node(id: NodeId) -> Self {
        Self::nodes([id])
    }

    fn nodes(ids: impl IntoIterator<Item = NodeId>) -> Self {
        Self {
            nodes: ids.into_iter().collect(),
            dependency: None,
        }
    }

    fn dependency(id: DependencyId) -> Self {
        Self {
            nodes: BTreeSet::new(),
            dependency: Some(id),
        }
    }

    fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.dependency.is_none()
    }
}

/// Caméra qui cadre tout le graphe, ou l'essentiel s'il est trop étendu pour tenir dans la vue.
fn framing(view: Rect, scene: &Scene) -> Camera {
    let Some(bounds) = scene.bounds() else {
        return Camera::default();
    };
    let mut camera = Camera::fit(view, bounds);
    if !camera.visible(view).contains_rect(bounds)
        && let Some(heart) = scene.heart()
    {
        camera.center = heart;
    }
    camera
}

/// État d'affichage conservé entre deux images : caméra de chaque graphe, sélection, geste en
/// cours.
#[derive(Default)]
pub struct CanvasState {
    pub selection: Selection,
    cameras: HashMap<SystemId, Camera>,
    /// Graphes à cadrer dès que la taille de leur contenu est connue.
    to_fit: HashSet<SystemId>,
    /// Cadrage automatique encore intact : la vue pour laquelle il a été calculé et la caméra
    /// obtenue. Tant que personne n'a bougé la caméra, un changement de place (bandeau, panneau,
    /// fenêtre) recadre, pour que la première vue ne dépende pas de l'ordre d'arrivée des images.
    framed: HashMap<SystemId, (Rect, Camera)>,
    pending: Option<Pending>,
    view: Option<Rect>,
    scene: Option<Scene>,
    palette: Option<Palette>,
    advances: Advances,
    atlas: AtlasWatch,
    gesture: Gesture,
    /// Élément courant au clavier, annoncé comme ayant le focus.
    current: Option<Item>,
    /// Identifiant egui de la surface du graphe, qui porte le focus pour tous ses éléments.
    focus: Option<egui::Id>,
    wants_focus: bool,
    had_focus: bool,
    /// Le dernier geste venait du clavier : l'anneau de focus est visible.
    by_key: bool,
    /// Nœud d'où l'on parcourt les dépendances au clavier.
    edge_home: Option<NodeId>,
    /// Sélection à la fin de l'image précédente : une différence vient de l'application.
    known: Selection,
    /// Le dernier défilement venait d'une molette, et non d'un pavé tactile.
    wheel: bool,
    hovered: Option<NodeId>,
    /// Dernier pas au clavier (départ, arrivée, direction) : la flèche opposée en revient.
    step: Option<(NodeId, NodeId, egui::Vec2)>,
    menu: Option<menu::OpenMenu>,
    tip: Option<tips::Tip>,
    anim: anim::CardTransitions,
    /// Ce que ce graphe a mis dans le presse-papiers, ou y a lu en dernier : le menu peut le
    /// coller, et des nœuds coupés s'affichent estompés.
    clipboard: Option<Fragment>,
    /// Nœuds coupés tout juste collés dans ce graphe : une fois déplacés, le presse-papiers n'en
    /// garde qu'une copie.
    moved: Option<(SystemId, Fragment)>,
    /// Gestes à faire entendre, depuis la dernière fois que l'application les a pris.
    felt: Vec<Felt>,
    /// Un geste vient de changer la sélection.
    picked: bool,
    /// Dernière cible visée par le lien ou les blocs tenus.
    aimed: Option<NodeId>,
    /// Instant du dernier cran signalé.
    crossed_at: f64,
    /// Des blocs viennent d'être posés, pendant cette image.
    landing: Option<Landing>,
    flourishes: GestureEffects,
    /// La relecture montrait des changements à l'image précédente.
    reviewing: bool,
    /// La prochaine différence du projet se pose sans effet.
    skip: bool,
    /// Nœuds que la vue doit suivre dès qu'ils sont là.
    followed: Option<(SystemId, Vec<NodeId>)>,
    glide: Option<Glide>,
    /// Partie de la vue que rien ne recouvre ; `None` : toute la vue.
    clear: Option<Rect>,
    /// L'utilisateur a déplacé la vue lui-même.
    steered: bool,
}

/// La vue glisse d'une caméra à l'autre.
struct Glide {
    graph: SystemId,
    from: Camera,
    to: Camera,
    start: f64,
}

/// Durée d'un glissement de la vue, en secondes : assez court pour finir avant l'arrivée suivante.
const GLIDE: f64 = 0.4;
/// En dessous, on ne lirait plus ce qui arrive : mieux vaut se déplacer que reculer encore.
const FOLLOW_ZOOM: f32 = 0.6;
/// En dessous, la partie dégagée du graphe est trop petite pour y amener quoi que ce soit.
const CLEAR: f32 = 120.0;

/// Sélection demandée avant que le projet ne contienne l'élément : l'application exécute la
/// création après nous l'avoir demandée.
struct Pending {
    graph: SystemId,
    selection: Selection,
    /// Images pendant lesquelles on attend encore l'élément.
    patience: u8,
    center: bool,
}

pub struct CanvasInput<'a> {
    pub project: &'a Project,
    /// Système dont on affiche le contenu.
    pub graph: SystemId,
    pub palette: &'a Palette,
    pub lang: Lang,
    /// Éléments signalés par un diagnostic, à marquer sur le graphe.
    pub flagged: &'a HashSet<EntityId>,
    /// Différences à montrer, pour relire une transaction. Vide : affichage normal. Un élément
    /// retiré n'apparaît que si `project` le contient encore.
    pub marks: &'a HashMap<EntityId, ChangeMark>,
    /// Animations décoratives (apparitions, ressorts, pointillés qui avancent). Faux : tout se
    /// pose directement à sa place, pour qui préfère moins de mouvement.
    pub motion: bool,
    /// Intensité des petits effets autour des gestes.
    pub effects: Effects,
    /// Ce que fait la molette de la souris.
    pub wheel: WheelMode,
}

/// Ce que fait un défilement sans touche (Maj déplace toujours, pincer zoome toujours).
///
/// La source d'un défilement se devine mal : sur macOS, une souris à défilement fluide (Magic
/// Mouse, souris Logitech) se présente comme un pavé tactile, et sous Windows rien ne la dit.
/// D'où le choix laissé à l'utilisateur quand la supposition se trompe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WheelMode {
    /// Une molette zoome, un pavé tactile déplace le graphe.
    #[default]
    Auto,
    /// Tout défilement zoome vers le curseur.
    Zoom,
    /// Tout défilement déplace le graphe.
    Pan,
}

impl WheelMode {
    /// Le défilement zoome-t-il, d'après la source devinée et la touche Maj ?
    pub fn zooms(self, wheel: bool, shift: bool) -> bool {
        !shift
            && match self {
                Self::Auto => wheel,
                Self::Zoom => true,
                Self::Pan => false,
            }
    }
}

/// Sort d'un élément dans la transaction relue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChangeMark {
    Added,
    Modified,
    Removed,
}

impl CanvasState {
    /// Dessine le graphe dans tout l'espace disponible.
    pub fn show(&mut self, ui: &mut egui::Ui, input: &CanvasInput<'_>) -> Vec<CanvasEvent> {
        let view = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(view);
        if input.project.system(input.graph).is_none() || !view.is_positive() {
            return Vec::new();
        }
        let builder = UiBuilder::new().id_salt("archibald-graph").max_rect(view);
        let shown = ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(view.intersect(ui.clip_rect()));
            self.show_in(ui, view, input)
        });
        shown.inner
    }

    fn show_in(
        &mut self,
        ui: &mut egui::Ui,
        view: Rect,
        input: &CanvasInput<'_>,
    ) -> Vec<CanvasEvent> {
        self.view = Some(view);
        self.settle_clipboard(ui.ctx(), input.project);
        let mut scene = self.take_scene(ui, input);
        scene.set_marks(input.marks);
        self.settle_camera(view, &scene);
        self.settle_selection(&scene);
        self.settle_glide(ui, view, input, &scene);
        let led = self.camera(input.graph);

        let id = ui.unique_id().with("surface");
        let surface = ui.interact(view, id, Sense::click_and_drag());
        self.focus = Some(id);
        let mut events = Vec::new();
        let mut turn = interaction::Turn {
            ui,
            input,
            view,
            surface: &surface,
            scene: &mut scene,
            events: &mut events,
        };
        self.handle_accessibility_requests(&mut turn);
        self.handle_keyboard(&mut turn);
        self.handle_pointer(&mut turn);
        self.follow_focus(&mut turn);
        if self.camera(input.graph) != led {
            self.steered = true;
            self.glide = None;
        }
        self.settle_feelings(&turn);
        self.register_items(&mut turn);

        let mut advances = std::mem::take(&mut self.advances);
        self.paint(ui, view, input, &mut scene, &mut advances);
        self.advances = advances;
        self.show_empty_invitation(ui, input, &scene, &mut events);
        self.show_tip(ui, input, &scene, &surface);
        self.show_menu(ui, input, &scene, &mut events);
        self.scene = Some(scene);
        self.known = self.selection.clone();
        events
    }

    /// Scène à jour. Les textes sont jetés si les couleurs ou l'atlas de polices ont changé.
    fn take_scene(&mut self, ui: &egui::Ui, input: &CanvasInput<'_>) -> Scene {
        let atlas_reset = self.atlas.was_reset(ui.ctx());
        let palette_changed = self.palette.as_ref() != Some(input.palette);
        if palette_changed {
            self.palette = Some(input.palette.clone());
        }
        let mut measure = FontMeasure {
            ctx: ui.ctx(),
            advances: &mut self.advances,
        };
        let m: &mut dyn Measure = &mut measure;
        let Some(mut scene) = self.scene.take() else {
            return Scene::new(input.project, input.graph, input.lang, m);
        };
        let left = scene.graph;
        let rebuilt = scene.refresh(input.project, input.graph, input.lang, m);
        if left != input.graph {
            self.gesture = Gesture::None;
            self.menu = None;
            self.hovered = None;
            // En remontant, on retrouve le système dont on sort.
            self.current = Some(Item::Node(NodeId::System(left)));
        } else if rebuilt {
            self.gesture.keep_only(|id| scene.rank(id).is_some());
            if let Gesture::Move(drag) = &self.gesture {
                scene.preview(drag.positions(), m);
            }
        }
        if atlas_reset || palette_changed {
            scene.texts.fill_with(NodeText::default);
            scene.departed = None;
            self.flourishes.forget_departed();
        }
        scene
    }

    fn settle_camera(&mut self, view: Rect, scene: &Scene) {
        let graph = scene.graph;
        let untouched_but_resized = self.framed.get(&graph).is_some_and(|(seen, camera)| {
            *seen != view && self.cameras.get(&graph) == Some(camera)
        });
        let fit = self.to_fit.remove(&graph)
            || !self.cameras.contains_key(&graph)
            || untouched_but_resized;
        if fit {
            let camera = framing(view, scene);
            self.cameras.insert(graph, camera);
            self.framed.insert(graph, (view, camera));
        }
    }

    /// Mène la vue vers ce qu'elle suit, sans secousse : rien ne bouge si tout se voit déjà.
    fn settle_glide(&mut self, ui: &egui::Ui, view: Rect, input: &CanvasInput<'_>, scene: &Scene) {
        let graph = scene.graph;
        let now = ui.input(|i| i.time);
        self.glide.take_if(|glide| glide.graph != graph);
        if let Some((_, nodes)) = self.followed.take_if(|(at, _)| *at == graph)
            && let Some(target) =
                (nodes.iter().filter_map(|id| scene.rect_of(*id))).reduce(|a, b| a.union(b))
        {
            let from = self.camera(graph);
            let aim = self.glide.as_ref().map_or(from, |glide| glide.to);
            let clear = (self.clear.map(|clear| clear.intersect(view)))
                .filter(|clear| clear.width() >= CLEAR && clear.height() >= CLEAR)
                .unwrap_or(view);
            let seen = aim.recentered(view, clear);
            let next = seen.following(clear, target, framing(clear, scene), FOLLOW_ZOOM);
            // Un aller-retour entre les deux centres ne rend pas toujours le même nombre.
            let to = if next == seen {
                aim
            } else {
                next.recentered(clear, view)
            };
            if aim != to {
                self.glide = Some(Glide {
                    graph,
                    from,
                    to,
                    start: now,
                });
            }
        }
        let Some(glide) = &self.glide else { return };
        let progress = if input.motion {
            ((now - glide.start) / GLIDE).clamp(0.0, 1.0) as f32
        } else {
            1.0
        };
        let camera = glide
            .from
            .toward(glide.to, theme::motion::ease_out(progress));
        self.cameras.insert(graph, camera);
        if progress < 1.0 {
            ui.ctx().request_repaint();
        } else {
            self.glide = None;
        }
    }

    /// Ne garde que ce qui existe encore dans ce graphe, sauf ce qui vient d'être demandé.
    fn settle_selection(&mut self, scene: &Scene) {
        if let Some(mut pending) = self.pending.take()
            && pending.graph == scene.graph
        {
            let nodes = &pending.selection.nodes;
            let found = nodes.iter().all(|id| scene.rank(*id).is_some())
                && pending
                    .selection
                    .dependency
                    .is_none_or(|id| scene.direct_edge(id).is_some());
            if found {
                self.selection = pending.selection;
                let item = match self.selection.dependency {
                    Some(id) => Some(Item::Edge(id)),
                    None => self.selection.nodes.first().copied().map(Item::Node),
                };
                self.current = item.or(self.current);
                if let Some(item) = item {
                    self.bring_into_view(scene, item, pending.center);
                }
            } else if pending.patience > 0 {
                pending.patience -= 1;
                self.pending = Some(pending);
                return;
            }
        }
        self.selection.nodes.retain(|id| scene.rank(*id).is_some());
        let gone = |id: DependencyId| scene.direct_edge(id).is_none();
        if self.selection.dependency.is_some_and(gone) {
            self.selection.dependency = None;
        }
        // La sélection est publique : l'élément courant la suit si l'application l'a changée.
        let selected = |item: Item| match item {
            Item::Node(id) => self.selection.nodes.contains(&id),
            Item::Edge(id) => self.selection.dependency == Some(id),
            Item::Group(..) => false,
        };
        if !self.selection.is_empty()
            && !self.current.is_some_and(selected)
            && self.selection != self.known
        {
            let edge = self.selection.dependency.map(Item::Edge);
            self.current = edge.or(self.selection.nodes.first().copied().map(Item::Node));
        }
        if self.current.is_some_and(|item| !item.exists(scene)) {
            self.current = None;
        }
    }

    /// Sélectionne cet élément dès qu'il apparaît dans le graphe.
    fn select_when_ready(&mut self, graph: SystemId, selection: Selection, center: bool) {
        self.stop_following();
        self.selection = selection.clone();
        self.pending = Some(Pending {
            graph,
            selection,
            patience: 3,
            center,
        });
    }

    fn bring_into_view(&mut self, scene: &Scene, item: Item, center: bool) {
        let (Some(view), Some(rect)) = (self.view, item.rect(scene)) else {
            return;
        };
        let camera = self.camera_mut(scene.graph);
        if center {
            camera.center = rect.center();
        } else {
            camera.bring_into_view(view, rect);
        }
    }

    fn paint(
        &mut self,
        ui: &egui::Ui,
        view: Rect,
        input: &CanvasInput<'_>,
        scene: &mut Scene,
        advances: &mut Advances,
    ) {
        let pencil = self.pencil(ui.painter_at(view), view, input);
        pencil.painter.rect_filled(view, 0, input.palette.table);
        pencil.grid();
        let mut light = self.highlight(ui, scene, &pencil);
        light.motion = input.motion;
        light.faded = self.cut_nodes(input.project);
        light.faded.extend(self.gesture.dropping());
        light.target = (self.gesture.drop_target()).and_then(|id| scene.rank(NodeId::System(id)));
        let frame = anim::TransitionFrame {
            now: ui.input(|i| i.time),
            motion: input.motion,
            graph: scene.graph,
            generation: scene.generation,
            gesture: !self.gesture.is_none(),
            selected: &self.selection.nodes,
            hovered: light.hovered.map(|i| scene.content.nodes[i].id),
        };
        let nodes = (scene.content.nodes.iter()).zip(&scene.rects);
        self.anim.update(&frame, nodes.map(|(n, r)| (n.id, r.min)));
        self.play(frame.now, input, scene);
        let traces = self.flourishes.traces();
        light.traced = traces
            .filter_map(|(id, part)| Some((scene.direct_edge(id)?, part)))
            .collect();
        let mut measure = FontMeasure {
            ctx: ui.ctx(),
            advances,
        };
        let effects = &mut self.flourishes;
        let flowing = pencil.scene(scene, &light, &self.anim, effects, &mut measure);
        if flowing || self.anim.is_running() || self.flourishes.is_running() {
            ui.ctx().request_repaint();
        }
        self.paint_gesture(ui, &pencil, scene, input);
    }

    /// Fait avancer ressorts et petits effets.
    fn play(&mut self, now: f64, input: &CanvasInput<'_>, scene: &mut Scene) {
        let reviewing = !input.marks.is_empty();
        let entered = std::mem::replace(&mut self.reviewing, reviewing) != reviewing;
        let changed = self.flourishes.revision() != scene.revision;
        // Entrer dans une relecture ou en sortir montre un autre projet : personne n'a rien créé.
        // Des marques qui arrivent seules ne coupent pas une animation en cours.
        let quiet = changed && (std::mem::take(&mut self.skip) || entered);
        if let Some(gone) = scene.departed.take()
            && !quiet
            && input.motion
        {
            let lives = |id: NodeId| input.project.get(id.into()).is_some();
            self.flourishes.add_departed(gone, now, lives);
        }
        let (held, drift) = self.gesture.held();
        let frame = EffectsFrame {
            now,
            motion: input.motion,
            effects: input.effects,
            graph: scene.graph,
            revision: scene.revision,
            near: self.camera(scene.graph).zoom >= flourish::EFFECT_ZOOM,
            gesture: !self.gesture.is_none(),
            held: &held,
            drift,
            landing: self.landing.take(),
            quiet,
        };
        let nodes = scene.content.nodes.iter().zip(&scene.rects);
        let cards = nodes.map(|(n, rect)| Card {
            id: n.id,
            rect: *rect,
            kind: n.kind(),
        });
        let edges = scene.content.edges.iter();
        let arrows = edges.filter_map(|e| match e.kind {
            EdgeKind::Direct { id, .. } => Some(Arrow {
                id,
                to: scene.content.nodes[e.to].id,
            }),
            EdgeKind::Grouped(_) => None,
        });
        self.flourishes.update(&frame, cards, arrows);
    }

    fn highlight(&self, ui: &egui::Ui, scene: &Scene, pencil: &Pencil<'_>) -> Highlight {
        let focused = self.has_focus(ui) && self.by_key;
        let current = self.current.filter(|_| focused);
        let mut light = Highlight {
            selected: self.selection.nodes.iter().copied().collect(),
            selected_edge: self
                .selection
                .dependency
                .and_then(|id| scene.direct_edge(id)),
            ..Highlight::default()
        };
        // Un groupe de dépendances n'existe que dans le graphe : la sélection publique l'ignore.
        if let Some(group @ Item::Group(..)) = self.current
            && self.selection.is_empty()
        {
            light.selected_edge = group.edge_rank(scene);
        }
        match current {
            Some(Item::Node(id)) => light.focused = scene.rank(id),
            Some(edge) => light.focused_edge = edge.edge_rank(scene),
            None => {}
        }
        if !self.gesture.is_none() {
            return light;
        }
        light.hovered = self.hovered.and_then(|id| scene.rank(id));
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let inside = pointer.filter(|p| pencil.view.contains(*p) && self.hovers(ui));
        if let (Some(p), None) = (inside, light.hovered) {
            let camera = pencil.camera;
            light.hovered_edge = scene.edge_at(camera.to_world(pencil.view, p), 6.0 / camera.zoom);
        }
        light.handles = self.handle_owner(scene, pencil.camera.zoom);
        if let (Some(i), Some(p)) = (light.handles, inside) {
            light.hovered_handle = interaction::handle_under(pencil, scene, i, p);
        }
        light
    }

    fn camera(&self, graph: SystemId) -> Camera {
        self.cameras.get(&graph).copied().unwrap_or_default()
    }

    fn camera_mut(&mut self, graph: SystemId) -> &mut Camera {
        self.cameras.entry(graph).or_default()
    }

    /// Le nœud sous ce point du graphe ; un nœud choisi passe devant ceux qui le recouvrent.
    fn node_at(&self, scene: &Scene, at: Pos2) -> Option<usize> {
        scene.node_at(at, |id| self.selection.nodes.contains(&id))
    }

    fn pencil<'a>(&self, painter: Painter, view: Rect, input: &CanvasInput<'a>) -> Pencil<'a> {
        Pencil {
            painter,
            view,
            camera: self.camera(input.graph),
            palette: input.palette,
            flagged: input.flagged,
        }
    }

    /// Gestes ressentis depuis le dernier appel, dans l'ordre.
    pub fn take_felt(&mut self) -> Vec<Felt> {
        std::mem::take(&mut self.felt)
    }

    /// Place d'un point du graphe dans la vue : -1 au bord gauche, 1 au bord droit. 0 tant que ce
    /// graphe n'a pas été montré.
    pub fn pan_of(&self, graph: SystemId, at: archibald_core::Position) -> f32 {
        let (Some(view), Some(camera)) = (self.view, self.cameras.get(&graph)) else {
            return 0.0;
        };
        let x = camera.to_screen(view, geometry::tame(at.x, at.y)).x;
        ((x - view.center().x) / (view.width() / 2.0).max(1.0)).clamp(-1.0, 1.0)
    }

    /// À appeler quand le projet montré change sans que personne n'y ait touché (autre
    /// transaction, version ancienne) : sa prochaine différence se pose d'emblée, sans effet.
    pub fn skip_effects(&mut self) {
        self.skip = true;
    }

    /// Cadre tout le contenu du graphe à la prochaine image.
    pub fn fit(&mut self, graph: SystemId) {
        self.stop_following();
        self.to_fit.insert(graph);
    }

    /// Garde ces nœuds sous les yeux quand ils arrivent dans ce graphe : la vue y glisse s'ils
    /// n'y sont pas, sans rien sélectionner.
    pub fn follow(&mut self, graph: SystemId, nodes: impl IntoIterator<Item = NodeId>) {
        self.followed = Some((graph, nodes.into_iter().collect()));
    }

    /// Partie de l'écran que les panneaux posés sur le graphe laissent libre : la vue qui suit
    /// y amène ce qui arrive.
    pub fn set_clear_area(&mut self, clear: Option<Rect>) {
        self.clear = clear;
    }

    fn stop_following(&mut self) {
        self.followed = None;
        self.glide = None;
    }

    /// Vrai si l'utilisateur a déplacé la vue depuis le dernier appel : la suivre contre lui
    /// serait pénible.
    pub fn take_steered(&mut self) -> bool {
        std::mem::take(&mut self.steered)
    }

    /// Centre ce nœud à la prochaine image et le sélectionne.
    pub fn reveal(&mut self, graph: SystemId, node: NodeId) {
        self.select_when_ready(graph, Selection::node(node), true);
    }

    /// Centre cette dépendance à la prochaine image et la sélectionne, si elle relie deux
    /// systèmes du graphe.
    pub fn reveal_dependency(&mut self, graph: SystemId, dependency: DependencyId) {
        self.select_when_ready(graph, Selection::dependency(dependency), true);
    }

    /// Facteur de zoom du graphe (1.0 = 100 %).
    pub fn zoom(&self, graph: SystemId) -> f32 {
        self.camera(graph).zoom
    }

    /// Change le zoom autour du centre de la vue.
    pub fn set_zoom(&mut self, graph: SystemId, zoom: f32) {
        self.stop_following();
        self.camera_mut(graph).zoom = camera::clamp_zoom(zoom);
        self.to_fit.remove(&graph);
    }

    /// Donne le focus clavier au graphe à la prochaine image.
    pub fn request_focus(&mut self) {
        self.wants_focus = true;
    }

    /// Centre de la vue, en unités du graphe.
    fn view_center(&self, graph: SystemId) -> Pos2 {
        self.camera(graph).center
    }
}

//! Le graphe vu par un lecteur d'écran : une liste dont chaque nœud et chaque dépendance est un
//! élément nommé. Le graphe porte le focus ; l'élément courant est son « descendant actif ».

use crate::{
    CanvasInput, CanvasState,
    content::{Body, EdgeKind},
    interaction::Turn,
    layout::count,
    paint::{bounds, longest_middle},
    scene::Scene,
};
use crate::{
    content::{Io, NodeContent, SystemBody},
    layout::{exit_ios, method_text, missing_place},
};
use archibald_core::{ClassKind, DependencyId, EntityId, NodeId, SystemId, SystemKind};
use archibald_i18n::Lang;
use egui::{
    Event, Id, Rect, Sense, UiBuilder, Vec2,
    accesskit::{Action, ActionRequest, Live, Role},
};

/// Élément qu'on peut atteindre dans le graphe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Item {
    Node(NodeId),
    Edge(DependencyId),
    /// Dépendances regroupées entre deux systèmes visibles.
    Group(SystemId, SystemId),
}

impl Item {
    pub fn of_edge(scene: &Scene, i: usize) -> Option<Self> {
        let edge = &scene.content.edges[i];
        match &edge.kind {
            EdgeKind::Direct { id, .. } => Some(Self::Edge(*id)),
            EdgeKind::Grouped(_) => {
                let id = |i: usize| match scene.content.nodes[i].id {
                    NodeId::System(id) => Some(id),
                    NodeId::Class(_) => None,
                };
                Some(Self::Group(id(edge.from)?, id(edge.to)?))
            }
        }
    }

    pub fn edge_rank(self, scene: &Scene) -> Option<usize> {
        match self {
            Self::Node(_) => None,
            Self::Edge(id) => scene.direct_edge(id),
            Self::Group(..) => {
                (0..scene.content.edges.len()).find(|i| Self::of_edge(scene, *i) == Some(self))
            }
        }
    }

    pub fn exists(self, scene: &Scene) -> bool {
        match self {
            Self::Node(id) => scene.rank(id).is_some(),
            edge => edge.edge_rank(scene).is_some(),
        }
    }

    /// Nœuds de départ et d'arrivée d'une dépendance.
    pub fn ends(self, scene: &Scene) -> Option<(NodeId, NodeId)> {
        let edge = &scene.content.edges[self.edge_rank(scene)?];
        let id = |i: usize| scene.content.nodes[i].id;
        Some((id(edge.from), id(edge.to)))
    }

    /// Emprise dans le graphe ; pour une dépendance, les alentours du milieu de son tracé.
    pub fn rect(self, scene: &Scene) -> Option<Rect> {
        match self {
            Self::Node(id) => scene.rect_of(id),
            edge => {
                let points = &scene.edge_route(edge.edge_rank(scene)?).points;
                Some(Rect::from_center_size(
                    longest_middle(points),
                    Vec2::splat(24.0),
                ))
            }
        }
    }

    fn id(self, graph: Id) -> Id {
        graph.with(self)
    }
}

impl CanvasState {
    /// Demandes d'un lecteur d'écran ou d'une commande vocale.
    pub(crate) fn handle_accessibility_requests(&mut self, t: &mut Turn<'_, '_>) {
        let requests: Vec<ActionRequest> = t.ui.input(|i| {
            let request = |e: &Event| match e {
                Event::AccessKitActionRequest(r) => Some(r.clone()),
                _ => None,
            };
            i.events.iter().filter_map(request).collect()
        });
        if requests.is_empty() {
            return;
        }
        let items = items(t.scene);
        for request in requests {
            let aimed = |item: &&Item| item.id(t.surface.id).accesskit_id() == request.target_node;
            let Some(&item) = items.iter().find(aimed) else {
                continue;
            };
            match request.action {
                Action::Click => self.select_item(item),
                Action::Focus => self.current = Some(item),
                Action::ScrollIntoView => {
                    self.bring_into_view(t.scene, item, false);
                    continue;
                }
                _ => continue,
            }
            self.by_key = true;
            self.wants_focus = true;
            self.bring_into_view(t.scene, item, false);
        }
    }

    /// Décrit le graphe et ses éléments visibles.
    pub(crate) fn register_items(&mut self, t: &mut Turn<'_, '_>) {
        let graph = t.surface.id;
        let name = t
            .input
            .project
            .system(t.input.graph)
            .map_or("", |s| &s.name);
        let key = if t.scene.rects.is_empty() {
            "canvas.graph_empty"
        } else {
            "canvas.graph"
        };
        let label = t.input.lang.tr_with(key, &[("name", name)]);
        let current = self.current.map(|item| item.id(graph).accesskit_id());
        let described = t.ui.ctx().accesskit_node_builder(graph, |node| {
            node.set_role(Role::ListBox);
            node.set_label(label);
            node.set_multiselectable();
            if let Some(current) = current {
                node.set_active_descendant(current);
            }
        });
        // Sans lecteur d'écran, rien d'autre à faire.
        if described.is_none() {
            return;
        }
        let camera = self.camera(t.input.graph);
        let visible = camera.visible(t.view);
        let inside = UiBuilder::new()
            .id_salt("items")
            .max_rect(t.view)
            .accessibility_parent(graph);
        let (scene, input) = (&*t.scene, t.input);
        let cut = self.cut_nodes(input.project);
        t.ui.scope_builder(inside, |ui| {
            let all = items(scene);
            let total = all.len();
            for (position, item) in all.into_iter().enumerate() {
                let extent = match item {
                    Item::Node(id) => scene.rect_of(id),
                    edge => edge
                        .edge_rank(scene)
                        .map(|i| bounds(&scene.edge_route(i).points)),
                };
                let shown = extent.is_some_and(|r| r.intersects(visible));
                let (true, Some(rect)) = (shown || self.current == Some(item), item.rect(scene))
                else {
                    continue;
                };
                let rect = camera.rect_to_screen(t.view, rect);
                let response = ui.interact(rect, item.id(graph), Sense::hover());
                let selected = match item {
                    Item::Node(id) => self.selection.nodes.contains(&id),
                    Item::Edge(id) => self.selection.dependency == Some(id),
                    Item::Group(..) => {
                        self.current == Some(item)
                            && self.selection.nodes.is_empty()
                            && self.selection.dependency.is_none()
                    }
                };
                let mut label = describe(item, scene, input);
                if matches!(item, Item::Node(id) if cut.contains(&id)) {
                    label = format!("{label}, {}", input.lang.tr("canvas.cut_state"));
                }
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_role(Role::ListBoxOption);
                    node.set_label(label);
                    node.set_selected(selected);
                    // Les éléments hors de la vue manquent à l'arbre : leur nombre se dit ici.
                    node.set_position_in_set(position + 1);
                    node.set_size_of_set(total);
                    node.add_action(Action::Click);
                    node.add_action(Action::Focus);
                    node.set_bounds(egui::accesskit::Rect {
                        x0: rect.min.x.into(),
                        y0: rect.min.y.into(),
                        x1: rect.max.x.into(),
                        y1: rect.max.y.into(),
                    });
                });
            }
        });
    }
}

fn items(scene: &Scene) -> Vec<Item> {
    const ROW: f32 = 120.0;
    // Dans l'ordre de lecture, pas de création : par rangées, de gauche à droite.
    let key = |i: usize| ((scene.rects[i].top() / ROW).floor(), scene.rects[i].left());
    let mut order: Vec<usize> = (0..scene.rects.len()).collect();
    order.sort_by(|a, b| {
        let (a, b) = (key(*a), key(*b));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    });
    let nodes = order
        .into_iter()
        .map(|i| Item::Node(scene.content.nodes[i].id));
    let edges = (0..scene.content.edges.len()).filter_map(|i| Item::of_edge(scene, i));
    nodes.chain(edges).collect()
}

/// Texte lu à chaque changement, sans prendre le focus.
pub(crate) fn announce(ui: &egui::Ui, salt: &str, rect: Rect, text: &str) {
    let response = ui.interact(rect, ui.unique_id().with(salt), Sense::hover());
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Status);
        node.set_label(text);
        node.set_live(Live::Polite);
    });
}

/// « nom : valeur », selon la typographie de la langue.
pub(crate) fn pair(lang: Lang, name: &str, value: &str) -> String {
    lang.tr_with("canvas.pair", &[("name", name), ("value", value)])
}

/// Noms sans répétition, dans l'ordre : une dépendance directe peut doubler un groupe.
fn distinct<'a>(names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut out = Vec::new();
    for name in names {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// Changements dans un nœud : membres d'une classe, contenu profond d'un système.
pub(crate) fn inner_changes(id: NodeId, scene: &Scene, lang: Lang) -> Vec<String> {
    let mut out = Vec::new();
    let inside = scene.marks.inside(id);
    if inside > 0 {
        let (one, many) = ("canvas.inner_change_one", "canvas.inner_change_many");
        out.push(count(lang, one, many, inside));
    }
    let body = scene.rank(id).map(|i| &scene.content.nodes[i].body);
    if let Some(Body::Class(class)) = body.filter(|_| !scene.marks.is_whole(id)) {
        let mut add = |member: EntityId, name: &str| {
            if let Some(mark) = scene.marks.of_member(member) {
                out.push(pair(lang, name, lang.tr(mark.key())));
            }
        };
        for attribute in &class.attributes {
            add(attribute.id, &attribute.name);
        }
        for method in &class.methods {
            add(method.id, &method.name);
            for parameter in &method.parameters {
                add(parameter.id, &format!("{}.{}", method.name, parameter.name));
            }
            if let Some(returned) = &method.returns {
                let name = format!("{} ({})", method.name, lang.tr("canvas.returned"));
                add(returned.id, &name);
            }
        }
    }
    out
}

/// Nom complet d'un élément.
fn describe(item: Item, scene: &Scene, input: &CanvasInput<'_>) -> String {
    let lang = input.lang;
    let name = |i: usize| scene.content.nodes[i].name.as_str();
    let list = |names: Vec<&str>| names.join(", ");
    let mut parts = Vec::new();
    let flagged;
    if let Item::Node(id) = item {
        let Some(rank) = scene.rank(id) else {
            return String::new();
        };
        let node = &scene.content.nodes[rank];
        flagged = input.flagged.contains(&id.into())
            || node.members().iter().any(|m| input.flagged.contains(m));
        match &node.body {
            Body::System(body) => {
                parts.extend(system_title(node, body, lang));
                if body.systems > 0 {
                    let (one, many) = ("canvas.subsystem_one", "canvas.subsystem_many");
                    parts.push(count(lang, one, many, body.systems));
                }
                if body.classes > 0 {
                    let (one, many) = ("canvas.class_one", "canvas.class_many");
                    parts.push(count(lang, one, many, body.classes));
                }
                if !body.actions.is_empty() {
                    let (one, many) = ("node.action_one", "node.action_many");
                    parts.push(count(lang, one, many, body.actions.len()));
                }
                if body.entry_points > 0 {
                    let (one, many) = ("node.entry_point_one", "node.entry_point_many");
                    parts.push(count(lang, one, many, body.entry_points));
                }
                if body.exit_points > 0 {
                    let (one, many) = ("node.exit_point_one", "node.exit_point_many");
                    parts.push(count(lang, one, many, body.exit_points));
                }
                if body.references > 0 {
                    let (one, many) = ("node.reference_one", "node.reference_many");
                    parts.push(count(lang, one, many, body.references));
                }
                parts.extend(details(body, lang));
                let edges = &scene.content.edges;
                let targets = edges.iter().filter(|e| e.from == rank);
                let targets = distinct(targets.map(|e| name(e.to)));
                if !targets.is_empty() {
                    let names = list(targets);
                    parts.push(lang.tr_with("canvas.depends_on", &[("names", &names)]));
                }
                let sources = edges.iter().filter(|e| e.to == rank);
                let sources = distinct(sources.map(|e| name(e.from)));
                if !sources.is_empty() {
                    let names = list(sources);
                    parts.push(lang.tr_with("canvas.used_by", &[("names", &names)]));
                }
                if !body.externals.is_empty() {
                    let (one, many) = ("canvas.external_dep_one", "canvas.external_dep_many");
                    parts.push(count(lang, one, many, body.externals.len()));
                }
                if body.strict {
                    parts.push(lang.tr("canvas.strict").to_owned());
                }
            }
            Body::Class(body) => {
                let kind = match body.kind {
                    ClassKind::Class => "common.class",
                    ClassKind::Struct => "node.kind_struct",
                    ClassKind::Enumeration => "node.long_enum",
                };
                parts.push(format!("{} {}", lang.tr(kind), node.name));
                let closed = |exhaustive| {
                    let key = if exhaustive {
                        "canvas.closed"
                    } else {
                        "canvas.open_ended"
                    };
                    lang.tr(key)
                };
                let (one, many) = match body.kind {
                    ClassKind::Enumeration => ("node.variant_one", "node.variant_many"),
                    _ => ("canvas.attribute_one", "canvas.attribute_many"),
                };
                let attributes = count(lang, one, many, body.attributes.len());
                parts.push(format!(
                    "{attributes} ({})",
                    closed(body.attributes_exhaustive)
                ));
                if body.kind == ClassKind::Class {
                    let (one, many) = ("canvas.method_one", "canvas.method_many");
                    let methods = count(lang, one, many, body.methods.len());
                    parts.push(format!("{methods} ({})", closed(body.methods_exhaustive)));
                }
            }
        }
        if node.notes.comment {
            parts.push(lang.tr("node.has_comment").to_owned());
        }
        if node.notes.links > 0 {
            let (one, many) = ("node.link_one", "node.link_many");
            parts.push(count(lang, one, many, node.notes.links));
        }
    } else {
        let Some(edge) = item.edge_rank(scene).map(|i| &scene.content.edges[i]) else {
            return String::new();
        };
        let ends = [("from", name(edge.from)), ("to", name(edge.to))];
        match &edge.kind {
            EdgeKind::Direct { id, description } => {
                flagged = input.flagged.contains(&EntityId::Dependency(*id));
                parts.push(lang.tr_with("canvas.dependency_label", &ends));
                if !description.is_empty() {
                    parts.push(description.clone());
                }
            }
            EdgeKind::Grouped(inner) => {
                flagged = false;
                parts.push(lang.tr_with("canvas.group_label", &ends));
                parts.extend(inner.iter().map(|d| format!("{} → {}", d.from, d.to)));
            }
        }
    }
    let mark = match item {
        Item::Node(id) => scene.marks.of_node(id),
        edge => edge.edge_rank(scene).and_then(|i| scene.marks.of_edge(i)),
    };
    parts.extend(mark.map(|m| lang.tr(m.key()).to_owned()));
    if let Item::Node(id) = item {
        parts.extend(inner_changes(id, scene, lang));
    }
    if flagged {
        parts.push(lang.tr("canvas.flagged").to_owned());
    }
    parts.join(", ")
}

/// Début du nom d'un système : son genre, puis ce qui le désigne le mieux. « Tâche Nettoyage
/// nocturne », « Endpoint HTTP POST /commandes, Passer une commande », « Fichier Facture,
/// factures/{mois}.pdf », « Renvoi vers Comptabilité, Back-office › Finances ».
fn system_title(node: &NodeContent, body: &SystemBody, lang: Lang) -> Vec<String> {
    let kind = |key: &'static str| format!("{} {}", lang.tr(key), node.name);
    match body.kind {
        SystemKind::Standard => vec![kind("common.system")],
        SystemKind::Application => vec![kind("node.kind_application")],
        SystemKind::External => vec![kind("node.long_external")],
        SystemKind::Action => vec![kind("node.kind_action")],
        SystemKind::Task => vec![kind("node.kind_task")],
        SystemKind::HttpCall => {
            let mut title = lang.tr("node.kind_http_call").to_owned();
            for part in [method_text(body.method), Some(body.place())] {
                if let Some(part) = part.filter(|p| !p.is_empty()) {
                    title = format!("{title} {part}");
                }
            }
            let missing = body.place().is_empty().then(|| missing_place(body));
            let missing = missing.map(|key| lang.tr(key).to_owned());
            let mut out = vec![title];
            out.extend(missing);
            out.push(node.name.clone());
            out
        }
        SystemKind::File => vec![kind("node.kind_file"), destination(body, lang)],
        SystemKind::Message => vec![kind("node.kind_message"), destination(body, lang)],
        SystemKind::Notification => {
            vec![kind("node.kind_notification"), destination(body, lang)]
        }
        SystemKind::HttpEndpoint => {
            let route = if body.route.is_empty() {
                "/"
            } else {
                &body.route
            };
            let place = match method_text(body.method) {
                Some(method) => format!("{method} {route}"),
                None => route.to_owned(),
            };
            vec![
                format!("{} {place}", lang.tr("node.kind_endpoint")),
                node.name.clone(),
            ]
        }
        SystemKind::Reference => {
            let aim = body.reference.as_ref().filter(|a| a.target.is_some());
            let Some(aim) = aim else {
                let missing = lang.tr("node.reference_missing");
                return vec![format!("{}, {missing}", lang.tr("node.kind_reference"))];
            };
            let mut out = vec![lang.tr_with("node.reference_to", &[("name", &aim.name)])];
            if !aim.path.is_empty() {
                out.push(aim.path.join(" › "));
            }
            out
        }
    }
}

fn destination(body: &SystemBody, lang: Lang) -> String {
    match body.place() {
        "" => lang.tr(missing_place(body)).to_owned(),
        place => place.to_owned(),
    }
}

/// Valeurs typées puis texte libre, en entier.
fn summary(io: &Io, lang: Lang) -> String {
    let values = io.values.iter().map(|v| match v.type_text() {
        ty if ty.is_empty() => v.name.clone(),
        ty => format!("{}: {ty}", v.name),
    });
    let mut all: Vec<String> = values.collect();
    if !io.text.is_empty() {
        all.push(io.text.clone());
    }
    if all.is_empty() {
        lang.tr("node.nothing").to_owned()
    } else {
        all.join(", ")
    }
}

/// Ce qu'un point de sortie envoie et reçoit ; rien s'il ne le décrit pas.
pub(crate) fn exchanges(body: &SystemBody, lang: Lang) -> Vec<String> {
    if !body.kind.is_exit_point() {
        return Vec::new();
    }
    exit_ios(body)
        .into_iter()
        .filter(|(.., io)| !io.is_empty())
        .map(|(_, _, key, io)| lang.tr_with(key, &[("value", &summary(io, lang))]))
        .collect()
}

/// Ce que dit la carte d'une action, d'une tâche ou d'un point de sortie.
fn details(body: &SystemBody, lang: Lang) -> Vec<String> {
    let mut out = exchanges(body, lang);
    if body.kind == SystemKind::Task {
        for (key, text) in [
            ("node.schedule_is", &body.schedule),
            ("node.recurrence_is", &body.recurrence),
        ] {
            if !text.is_empty() {
                out.push(lang.tr_with(key, &[("value", text)]));
            }
        }
    }
    if body.kind == SystemKind::Action {
        let summary = |io: &Io| summary(io, lang);
        out.push(lang.tr_with("node.input_is", &[("value", &summary(&body.input))]));
        out.push(lang.tr_with("node.output_is", &[("value", &summary(&body.output))]));
    }
    out
}

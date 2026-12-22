//! Fenêtre « Entrées et sorties » : là où le programme se met en marche (tâches, endpoints HTTP) et
//! là où il agit vers l'extérieur (appels HTTP, fichiers, messages, notifications), rangés sous
//! leur application, filtrables au clavier, et qui mènent au nœud.
//!
//! La liste est calculée une fois à l'ouverture : la fenêtre est modale, le projet ne change pas
//! pendant qu'elle est ouverte. Le filtre ne refait que l'arbre, sans relire le projet.

use crate::{
    dialog::{self, JustOpened, ListKeys},
    icons::Icon,
    kinds, motion,
    rank::{fold_case_and_accents, rank_folded},
    widgets,
};
use archibald_canvas::theme::{self, Palette};
use archibald_core::{HttpMethod, Project, SystemId, SystemKind};
use archibald_export::display_name;
use archibald_i18n::Lang;
use egui::{
    Color32, EventFilter, FontId, Id, Key, Modifiers, Rect, Response, Sense, Stroke, StrokeKind,
    TextFormat, Ui, UiBuilder,
    accesskit::{self, Role},
    pos2,
    text::LayoutJob,
    vec2,
};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

const ROW: f32 = 34.0;
const INDENT: f32 = 20.0;

/// Un point d'entrée ou de sortie, et de quoi le ranger et le retrouver.
struct BoundaryPoint {
    id: SystemId,
    kind: SystemKind,
    name: String,
    /// Où il se branche : « POST /commandes », « factures/{mois}.pdf » ; le moment et la répétition
    /// pour une tâche.
    connection: String,
    /// Systèmes entre le haut de son groupe et lui, du plus haut à son parent.
    path: Vec<SystemId>,
    /// Aucune application ne le contient.
    outside_application: bool,
    /// Son nom et ceux des systèmes du chemin, sans casse ni accent.
    searched_names: Vec<String>,
    /// `connection` et adresse entière, de même.
    searched_connection: String,
}

impl BoundaryPoint {
    /// Chaque mot de `query`, déjà passée par `fold_case_and_accents`, se trouve quelque part. Un nom accepte des
    /// lettres sautées ; pas une adresse, si longue que presque tout y répondrait.
    fn matches_query(&self, query: &str) -> bool {
        query.split_whitespace().all(|word| {
            let mut names = self.searched_names.iter();
            self.searched_connection.contains(word)
                || names.any(|name| rank_folded(word, name).is_some())
        })
    }
}

/// Les points que la fenêtre montre.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PointFilter {
    All,
    Entries,
    Exits,
}

impl PointFilter {
    const ALL: [Self; 3] = [Self::All, Self::Entries, Self::Exits];

    fn accepts(self, kind: SystemKind) -> bool {
        match self {
            Self::All => true,
            Self::Entries => kind.is_entry_point(),
            Self::Exits => kind.is_exit_point(),
        }
    }

    fn label_key(self) -> &'static str {
        match self {
            Self::All => "boundary.all",
            Self::Entries => "boundary.entries",
            Self::Exits => "boundary.exits",
        }
    }

    /// Le projet n'a rien de tel : comment en ajouter.
    fn empty_project_key(self) -> &'static str {
        match self {
            Self::All => "boundary.none",
            Self::Entries => "boundary.no_entries",
            Self::Exits => "boundary.no_exits",
        }
    }

    /// Il y en a, mais aucun ne répond à la recherche.
    fn no_match_key(self) -> &'static str {
        match self {
            Self::All => "boundary.no_result",
            Self::Entries => "boundary.no_entry_found",
            Self::Exits => "boundary.no_exit_found",
        }
    }
}

/// Ce qui regroupe des points d'entrée ou de sortie : un système, ou « Hors application ».
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Group {
    OutsideApplication,
    System(SystemId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RowSubject {
    Group(Group),
    /// Rang dans [`BoundaryIndex::points`].
    Point(usize),
}

#[derive(Clone, Copy)]
struct Row {
    depth: usize,
    subject: RowSubject,
}

/// Les points d'entrée et de sortie du projet, et les systèmes qui les contiennent.
struct BoundaryIndex {
    points: Vec<BoundaryPoint>,
    /// Nom et genre des systèmes qui servent de groupes.
    groups: HashMap<SystemId, (String, SystemKind)>,
}

impl BoundaryIndex {
    fn new(project: &Project, lang: Lang) -> Self {
        let mut groups = HashMap::new();
        let points = project
            .in_hierarchical_order(|kind| kind.is_entry_point() || kind.is_exit_point())
            .into_iter()
            .filter_map(|id| project.system(id))
            .map(|system| {
                // Du parent jusqu'au premier niveau sous la racine.
                let mut above: Vec<_> = project
                    .ancestors_or_self(system.id)
                    .skip(1)
                    .filter(|s| s.parent.is_some())
                    .collect();
                let top_application = above
                    .iter()
                    .rposition(|s| s.kind == SystemKind::Application);
                if let Some(top) = top_application {
                    above.truncate(top + 1);
                }
                above.reverse();
                let connection = connection_text(system);
                let mut searched_names = vec![fold_case_and_accents(&system.name)];
                for s in &above {
                    groups
                        .entry(s.id)
                        .or_insert_with(|| (display_name(lang, &s.name), s.kind));
                    searched_names.push(fold_case_and_accents(&s.name));
                }
                BoundaryPoint {
                    id: system.id,
                    kind: system.kind,
                    name: display_name(lang, &system.name),
                    // L'adresse entière : `connection` en tait le début.
                    searched_connection: fold_case_and_accents(&format!(
                        "{connection} {}",
                        system.route
                    )),
                    connection,
                    path: above.iter().map(|s| s.id).collect(),
                    outside_application: top_application.is_none(),
                    searched_names,
                }
            })
            .collect();
        Self { points, groups }
    }

    fn count(&self, filter: PointFilter) -> usize {
        let accepted = self.points.iter().filter(|p| filter.accepts(p.kind));
        accepted.count()
    }

    fn group_name(&self, group: Group, lang: Lang) -> &str {
        match group {
            Group::OutsideApplication => lang.tr("boundary.outside"),
            Group::System(id) => self.groups.get(&id).map_or("", |(name, _)| name),
        }
    }

    /// Genre du système qui sert de groupe ; « Hors application » n'en a pas.
    fn group_kind(&self, group: Group) -> Option<SystemKind> {
        match group {
            Group::OutsideApplication => None,
            Group::System(id) => self.groups.get(&id).map(|(_, kind)| *kind),
        }
    }

    /// L'arbre à montrer : les applications d'abord, dans l'ordre du projet, puis « Hors
    /// application ». Avec une recherche, seuls les points qui y répondent et leurs groupes, tous
    /// dépliés ; sans recherche, les groupes repliés cachent leur contenu.
    fn visible_rows(
        &self,
        filter: PointFilter,
        query: &str,
        collapsed: &HashSet<Group>,
    ) -> Vec<Row> {
        let query = fold_case_and_accents(query);
        let searching = !query.trim().is_empty();
        let mut rows = Vec::new();
        for outside in [false, true] {
            let mut points = (self.points.iter().enumerate())
                .filter(|(_, p)| p.outside_application == outside && filter.accepts(p.kind))
                .filter(|(_, p)| !searching || p.matches_query(&query))
                .peekable();
            if outside && points.peek().is_some() {
                rows.push(Row {
                    depth: 0,
                    subject: RowSubject::Group(Group::OutsideApplication),
                });
            }
            let top = usize::from(outside);
            // Le parcours en profondeur du projet garde les frères ensemble : un groupe n'est
            // ouvert qu'une fois.
            let mut previous: &[SystemId] = &[];
            for (index, BoundaryPoint { path, .. }) in points {
                let shared = previous
                    .iter()
                    .zip(path)
                    .take_while(|(a, b)| a == b)
                    .count();
                for (level, id) in path.iter().enumerate().skip(shared) {
                    rows.push(Row {
                        depth: level + top,
                        subject: RowSubject::Group(Group::System(*id)),
                    });
                }
                rows.push(Row {
                    depth: path.len() + top,
                    subject: RowSubject::Point(index),
                });
                previous = path;
            }
        }
        if !searching {
            hide_collapsed(&mut rows, collapsed);
        }
        rows
    }
}

/// Retire les lignes situées sous un groupe replié.
fn hide_collapsed(rows: &mut Vec<Row>, collapsed: &HashSet<Group>) {
    let mut hidden_below: Option<usize> = None;
    rows.retain(|row| {
        if hidden_below.is_some_and(|depth| row.depth > depth) {
            return false;
        }
        let folded = matches!(row.subject, RowSubject::Group(group) if collapsed.contains(&group));
        hidden_below = folded.then_some(row.depth);
        true
    });
}

/// « POST /commandes » ; « chaque nuit à 3 h · toutes les 5 min » ; « commandes.payees ».
fn connection_text(system: &archibald_core::System) -> String {
    let route = system.route.trim();
    match system.kind {
        SystemKind::HttpEndpoint => {
            let route = if route.is_empty() { "/" } else { route };
            method_and_address(system.http_method, route)
        }
        SystemKind::HttpCall => {
            // « https:// » n'apprend rien, et prendrait la place du nom.
            let address = route.strip_prefix("https://").unwrap_or(route);
            method_and_address(system.http_method, address)
        }
        kind if kind.has_destination() => system.destination.trim().to_owned(),
        _ => join_filled([system.schedule.trim(), system.recurrence.trim()], " · "),
    }
}

fn method_and_address(method: HttpMethod, address: &str) -> String {
    join_filled([method.verb().unwrap_or_default(), address], " ")
}

fn join_filled(parts: [&str; 2], separator: &str) -> String {
    let filled: Vec<_> = parts.into_iter().filter(|s| !s.is_empty()).collect();
    filled.join(separator)
}

/// Ces genres se reconnaissent d'abord à leur adresse, écrite comme du code ; les autres, à leur
/// nom.
fn leads_with_connection(kind: SystemKind) -> bool {
    kind.has_route() || matches!(kind, SystemKind::File | SystemKind::Message)
}

/// Parties de `text` (en octets) où se trouve un mot du filtre, pour les mettre en gras. Rien si
/// le repli des accents ne garde pas un caractère pour un caractère : mieux vaut ne rien
/// souligner que souligner à côté.
fn matched_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let folded: Vec<String> = chars
        .iter()
        .map(|(_, c)| fold_case_and_accents(&c.to_string()))
        .collect();
    if folded.iter().any(|f| f.chars().count() != 1) {
        return Vec::new();
    }
    let folded: Vec<char> = folded.iter().filter_map(|f| f.chars().next()).collect();
    let mut found = Vec::new();
    for word in fold_case_and_accents(query).split_whitespace() {
        let word: Vec<char> = word.chars().collect();
        if word.is_empty() || word.len() > folded.len() {
            continue;
        }
        for start in 0..=folded.len() - word.len() {
            if folded[start..start + word.len()] == word[..] {
                let end = start + word.len();
                let to = chars.get(end).map_or(text.len(), |(at, _)| *at);
                found.push(chars[start].0..to);
            }
        }
    }
    found.sort_by_key(|r| r.start);
    // Fusionne ce qui se chevauche.
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in found {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

pub type Outcome = dialog::Outcome<SystemId>;

pub struct BoundaryDialog {
    index: BoundaryIndex,
    filter: PointFilter,
    query: String,
    collapsed: HashSet<Group>,
    rows: Vec<Row>,
    highlighted: usize,
}

impl BoundaryDialog {
    pub fn new(project: &Project, lang: Lang) -> Self {
        let mut dialog = Self {
            index: BoundaryIndex::new(project, lang),
            filter: PointFilter::All,
            query: String::new(),
            collapsed: HashSet::new(),
            rows: Vec::new(),
            highlighted: 0,
        };
        dialog.rebuild_rows();
        dialog.highlight_first_point();
        dialog
    }

    /// La première ligne utile est le premier point, pas son application.
    fn highlight_first_point(&mut self) {
        let mut rows = self.rows.iter();
        let first = rows.position(|r| matches!(r.subject, RowSubject::Point(_)));
        self.highlighted = first.unwrap_or(0);
    }

    pub fn show(&mut self, ctx: &egui::Context, lang: Lang) -> Outcome {
        let title = lang.tr("boundary.title");
        let close = lang.tr("app.close");
        Outcome::new(dialog::show_dialog(
            ctx,
            "boundary",
            title,
            close,
            500.0,
            |ui, just_opened| self.show_content(ui, lang, just_opened),
        ))
    }

    /// Refait l'arbre d'après le filtre, la recherche et les groupes repliés.
    fn rebuild_rows(&mut self) {
        let current = self.rows.get(self.highlighted).copied();
        self.rows = self
            .index
            .visible_rows(self.filter, &self.query, &self.collapsed);
        // Garder la même ligne quand elle est toujours là (repli, dépli).
        let kept = current.and_then(|row| self.rows.iter().position(|r| r.subject == row.subject));
        self.highlighted = kept.unwrap_or(0);
    }

    /// Le groupe qui contient la ligne `at`.
    fn parent_row(&self, at: usize) -> Option<usize> {
        let depth = self.rows.get(at)?.depth;
        (0..at).rev().find(|i| self.rows[*i].depth < depth)
    }

    /// Le nœud où mène la ligne choisie. « Hors application » n'en est pas un : la ligne se plie ou
    /// se déplie.
    fn choose_row(&mut self, row: Row) -> Option<SystemId> {
        match row.subject {
            RowSubject::Point(index) => Some(self.index.points[index].id),
            RowSubject::Group(Group::System(id)) => Some(id),
            RowSubject::Group(outside) => {
                self.toggle_collapsed(outside);
                None
            }
        }
    }

    /// Flèches et Entrée ; renvoie le nœud où aller.
    fn apply_tree_keys(&mut self, ui: &mut Ui) -> Option<SystemId> {
        // Gauche et droite déplacent le curseur dans un filtre non vide : l'arbre est alors tout
        // déplié, il n'y a rien à replier.
        let tree_keys = self.query.is_empty();
        let keys = ListKeys::take(ui);
        let pressed = |key| tree_keys && consume_key(ui, key);
        let (left, right) = (pressed(Key::ArrowLeft), pressed(Key::ArrowRight));
        let count = self.rows.len();
        if count == 0 {
            return None;
        }
        self.highlighted = keys.next_index(self.highlighted, count);
        let row = self.rows[self.highlighted];
        if let RowSubject::Group(group) = row.subject {
            let collapsed = self.collapsed.contains(&group);
            if (left && !collapsed) || (right && collapsed) {
                self.toggle_collapsed(group);
                return None;
            }
            if right {
                self.highlighted = (self.highlighted + 1).min(count - 1);
            }
        }
        if left && let Some(parent) = self.parent_row(self.highlighted) {
            self.highlighted = parent;
        }
        if keys.enter {
            self.choose_row(row)
        } else {
            None
        }
    }

    fn toggle_collapsed(&mut self, group: Group) {
        if !self.collapsed.remove(&group) {
            self.collapsed.insert(group);
        }
        self.rebuild_rows();
    }

    /// Rang du segment qui a le focus.
    fn focused_segment(ui: &Ui, segments: Id) -> Option<usize> {
        let focused = ui.memory(|m| m.focused())?;
        (0..PointFilter::ALL.len()).find(|i| segments.with(*i) == focused)
    }

    /// Comme tout groupe de boutons radio : gauche et droite choisissent, bas passe à la recherche.
    fn apply_segment_keys(&mut self, ui: &Ui, segments: Id, at: usize, search: Id) {
        // Sans ce filtre, egui déplacerait aussi le focus de lui-même.
        let arrows = EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(segments.with(at), arrows));
        let left = consume_key(ui, Key::ArrowLeft);
        let right = consume_key(ui, Key::ArrowRight);
        if consume_key(ui, Key::ArrowDown) {
            ui.memory_mut(|m| m.request_focus(search));
        }
        let to = match (left, right) {
            (true, _) => at.saturating_sub(1),
            (_, true) => (at + 1).min(PointFilter::ALL.len() - 1),
            _ => return,
        };
        ui.memory_mut(|m| m.request_focus(segments.with(to)));
        self.set_filter(PointFilter::ALL[to]);
    }

    fn set_filter(&mut self, filter: PointFilter) {
        self.filter = filter;
        self.rebuild_rows();
        self.highlight_first_point();
    }

    /// « Tout · 5 », « Entrées · 2 », « Sorties · 3 ». Vrai si on vient de choisir à la souris.
    fn show_filter_choice(&mut self, ui: &mut Ui, lang: Lang, id: Id) -> bool {
        let labels = PointFilter::ALL.map(|filter| {
            let count = self.index.count(filter).to_string();
            (filter, lang.tr_with(filter.label_key(), &[("n", &count)]))
        });
        let options = labels
            .each_ref()
            .map(|(filter, text)| (*filter, text.as_str()));
        // Les boutons radio sont réunis dans un groupe nommé, sans quoi un lecteur d'écran lirait
        // « Tout » sans dire de quoi. Le groupe n'occupe aucune place : il précède sa ligne.
        let group = id.with("group");
        let place = ui.available_rect_before_wrap();
        ui.interact(place.with_max_y(place.top()), group, Sense::hover());
        ui.ctx().accesskit_node_builder(group, |node| {
            node.set_role(Role::RadioGroup);
            node.set_label(lang.tr("boundary.shown"));
        });
        let inside = UiBuilder::new()
            .id_salt("shown_group")
            .accessibility_parent(group);
        let mut chosen = self.filter;
        let choice = ui.scope_builder(inside, |ui| {
            widgets::segmented(ui, id, &mut chosen, &options).0
        });
        if !choice.inner {
            return false;
        }
        self.set_filter(chosen);
        ui.input(|i| i.pointer.any_click())
    }

    fn show_content(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        JustOpened(just_opened): JustOpened,
    ) -> Option<SystemId> {
        let search = ui.scope_id().with("filter");
        let segments = ui.scope_id().with("shown");
        // Sur le choix entrées/sorties, les flèches et Entrée ne parlent pas à l'arbre.
        let mut picked = match Self::focused_segment(ui, segments) {
            Some(at) => {
                self.apply_segment_keys(ui, segments, at, search);
                None
            }
            None => self.apply_tree_keys(ui),
        };
        let chosen = self.show_filter_choice(ui, lang, segments);
        ui.add_space(10.0);
        let hint = lang.tr("boundary.filter_hint");
        let name = lang.tr("boundary.filter");
        let field = widgets::search_field(ui, search, &mut self.query, hint, name);
        // À la souris, on reprend la recherche où on l'avait laissée. Après le champ : le clic, hors
        // de lui, vient de lui retirer le focus.
        if just_opened || chosen {
            field.request_focus();
        }
        if field.changed() {
            self.rebuild_rows();
            self.highlight_first_point();
        }
        ui.add_space(10.0);

        if self.rows.is_empty() {
            let empty = if self.index.count(self.filter) == 0 {
                self.filter.empty_project_key()
            } else {
                self.filter.no_match_key()
            };
            ui.add_space(8.0);
            widgets::hint(ui, lang.tr(empty));
            ui.add_space(8.0);
        } else {
            picked = picked.or_else(|| self.show_tree(ui, lang));
        }
        ui.add_space(10.0);
        widgets::hint(ui, lang.tr("boundary.help"));
        picked
    }

    fn show_tree(&mut self, ui: &mut Ui, lang: Lang) -> Option<SystemId> {
        let height = (ui.ctx().content_rect().height() - 310.0).clamp(ROW * 3.0, 420.0);
        let tree_id = ui.scope_id().with("tree");
        let highlighted = self.highlighted.min(self.rows.len() - 1);
        let row_id = |row: &Row| tree_id.with(row.subject);
        let active = row_id(&self.rows[highlighted]).accesskit_id();
        let mut clicked = None;
        dialog::scrolled_list("boundary_rows", height).show(ui, |ui| {
            let size = vec2(ui.available_width(), ROW * self.rows.len() as f32);
            let (whole, _) = ui.allocate_exact_size(size, Sense::hover());
            let tree = ui.interact(whole, tree_id, Sense::hover());
            ui.ctx().accesskit_node_builder(tree.id, |node| {
                node.set_role(Role::Tree);
                node.set_label(lang.tr("boundary.tree"));
                node.set_active_descendant(active);
            });
            let inside = UiBuilder::new()
                .id_salt("boundary_items")
                .max_rect(whole)
                .accessibility_parent(tree_id);
            ui.scope_builder(inside, |ui| {
                for (position, row) in self.rows.iter().enumerate() {
                    let rect = Rect::from_min_size(
                        whole.min + vec2(0.0, ROW * position as f32),
                        vec2(whole.width(), ROW),
                    );
                    let response = ui.interact(rect, row_id(row), Sense::click());
                    let designated = position == highlighted;
                    self.describe_row(&response, *row, designated, lang);
                    let arrows = |i: &egui::InputState| {
                        i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowUp)
                    };
                    if designated && ui.input(arrows) {
                        response.scroll_to_me(None);
                    }
                    if ui.is_rect_visible(rect) {
                        self.paint_row(ui, &response, *row, designated, lang);
                    }
                    if response.clicked() {
                        clicked = Some(*row);
                    }
                }
            });
        });
        self.choose_row(clicked?)
    }

    /// Ce qu'un lecteur d'écran dit de la ligne : genre, nom, branchement, niveau et état.
    fn describe_row(&self, response: &Response, row: Row, designated: bool, lang: Lang) {
        let kind_name = |kind| lang.tr(kinds::label_key(kind));
        let (label, expanded) = match row.subject {
            RowSubject::Group(group) => {
                let name = self.index.group_name(group, lang);
                let label = match self.index.group_kind(group) {
                    Some(kind) => format!("{} {name}", kind_name(kind)),
                    None => name.to_owned(),
                };
                (label, Some(!self.collapsed.contains(&group)))
            }
            RowSubject::Point(index) => {
                let point = &self.index.points[index];
                let (name, connection) = (&point.name, &point.connection);
                let text = if connection.is_empty() {
                    name.clone()
                } else if leads_with_connection(point.kind) {
                    format!("{connection}, {name}")
                } else {
                    format!("{name}, {connection}")
                };
                (format!("{} {text}", kind_name(point.kind)), None)
            }
        };
        response.ctx.accesskit_node_builder(response.id, |node| {
            node.set_role(Role::TreeItem);
            node.set_label(label);
            node.set_level(row.depth + 1);
            node.set_selected(designated);
            if let Some(expanded) = expanded {
                node.set_expanded(expanded);
            }
            node.add_action(accesskit::Action::Click);
        });
    }

    fn paint_row(&self, ui: &Ui, response: &Response, row: Row, designated: bool, lang: Lang) {
        let rect = response.rect;
        let palette = Palette::of(ui.ctx());
        let hover = motion::hover_progress(response);
        let painter = ui.painter();
        let radius = theme::RADIUS_CONTROL - 2;
        if designated {
            // Fond allégé et anneau : la ligne active se voit sans dépendre de la seule teinte.
            painter.rect_filled(rect, radius, palette.selection_halo());
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(2.0, palette.accent),
                StrokeKind::Inside,
            );
        } else if hover > 0.0 {
            painter.rect_filled(
                rect,
                radius,
                palette.alternate_card_background.gamma_multiply(hover),
            );
        }
        let mut x = rect.left() + 10.0 + INDENT * row.depth as f32;
        let y = rect.center().y;
        let square = |x: f32, side: f32| Rect::from_center_size(pos2(x, y), vec2(side, side));
        let body = FontId::proportional(13.5);
        let strong = FontId::new(13.5, theme::semibold_font());
        let mono = FontId::monospace(13.0);
        let mut job = LayoutJob::default();
        let append_soft = |job: &mut LayoutJob, text: &str| {
            job.append(
                text,
                0.0,
                TextFormat::simple(body.clone(), palette.secondary_text),
            );
        };
        match row.subject {
            RowSubject::Group(group) => {
                let chevron = if self.collapsed.contains(&group) && self.query.is_empty() {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                };
                chevron.paint(painter, square(x + 6.0, 12.0), palette.secondary_text);
                x += 18.0;
                let kind = self.index.group_kind(group);
                let icon = kind.map_or(Icon::Folder, Icon::of_kind);
                icon.paint(painter, square(x + 8.0, 16.0), palette.text);
                x += 24.0;
                let name = self.index.group_name(group, lang);
                self.append_marked(&mut job, name, &strong, &strong, palette.text);
                if kind == Some(SystemKind::Application) {
                    append_soft(&mut job, &format!(" · {}", lang.tr("nodes.application")));
                }
            }
            RowSubject::Point(index) => {
                let point = &self.index.points[index];
                // Les couleurs du graphe : la même pastille partout. L'icône et le nom lu disent le
                // genre, la couleur ne fait que le rappeler.
                let (fill, glyph) = if point.kind.is_exit_point() {
                    (palette.exit, palette.on_exit)
                } else {
                    (palette.entry, palette.on_entry)
                };
                painter.circle_filled(pos2(x + 9.0, y), 9.0, fill);
                Icon::of_kind(point.kind).paint(painter, square(x + 9.0, 12.0), glyph);
                x += 26.0;
                let (name, connection) = (&point.name, &point.connection);
                if connection.is_empty() {
                    self.append_marked(&mut job, name, &body, &strong, palette.text);
                } else if leads_with_connection(point.kind) {
                    self.append_marked(&mut job, connection, &mono, &mono, palette.text);
                    append_soft(&mut job, "  ");
                    self.append_marked(&mut job, name, &body, &strong, palette.secondary_text);
                } else {
                    self.append_marked(&mut job, name, &body, &strong, palette.text);
                    append_soft(&mut job, " · ");
                    self.append_marked(
                        &mut job,
                        connection,
                        &body,
                        &strong,
                        palette.secondary_text,
                    );
                }
            }
        }
        job.wrap.max_width = (rect.right() - 10.0 - x).max(20.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = painter.layout_job(job);
        let at = pos2(x, y - galley.size().y / 2.0);
        painter.galley(at, galley, palette.text);
    }

    /// Ajoute `text`, les parties trouvées par le filtre en gras.
    fn append_marked(
        &self,
        job: &mut LayoutJob,
        text: &str,
        font: &FontId,
        bold: &FontId,
        color: Color32,
    ) {
        let plain = TextFormat::simple(font.clone(), color);
        let marked = TextFormat {
            // Souligné en plus du gras : la police à chasse fixe n'a pas de graisse à elle.
            underline: Stroke::new(1.0, color),
            ..TextFormat::simple(bold.clone(), color)
        };
        let mut at = 0;
        for range in matched_ranges(text, &self.query) {
            job.append(&text[at..range.start], 0.0, plain.clone());
            job.append(&text[range.clone()], 0.0, marked.clone());
            at = range.end;
        }
        job.append(&text[at..], 0.0, plain);
    }
}

fn consume_key(ui: &Ui, key: Key) -> bool {
    ui.input_mut(|i| i.consume_key(Modifiers::NONE, key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Change, ChangeSet, Position, System};

    fn add(p: &mut Project, parent: SystemId, name: &str, kind: SystemKind) -> SystemId {
        let mut system = System::new(Some(parent), name, Position::default());
        system.kind = kind;
        if kind == SystemKind::HttpEndpoint {
            system.http_method = HttpMethod::Post;
            system.route = "/commandes".into();
        }
        if kind == SystemKind::Task {
            system.schedule = "chaque nuit à 3 h".into();
        }
        let id = system.id;
        p.apply(&ChangeSet(vec![Change::created(system)]));
        id
    }

    /// Boutique (application) › Commandes › Passer (endpoint) ; Boutique › Réindexer (tâche) ;
    /// Outils › Purger (tâche, hors application).
    fn shop() -> (Project, [SystemId; 6]) {
        let mut p = Project::new("P");
        let root = p.root();
        let shop = add(&mut p, root, "Boutique", SystemKind::Application);
        let orders = add(&mut p, shop, "Commandes", SystemKind::Standard);
        let pass = add(
            &mut p,
            orders,
            "Passer une commande",
            SystemKind::HttpEndpoint,
        );
        let index = add(&mut p, shop, "Réindexer", SystemKind::Task);
        let tools = add(&mut p, root, "Outils", SystemKind::Standard);
        let purge = add(&mut p, tools, "Purger", SystemKind::Task);
        (p, [shop, orders, pass, index, tools, purge])
    }

    fn shape(index: &BoundaryIndex, rows: &[Row]) -> Vec<(usize, String)> {
        rows.iter()
            .map(|row| {
                let name = match row.subject {
                    RowSubject::Group(Group::OutsideApplication) => "<hors>".to_owned(),
                    RowSubject::Group(Group::System(id)) => index.groups[&id].0.clone(),
                    RowSubject::Point(i) => index.points[i].name.clone(),
                };
                (row.depth, name)
            })
            .collect()
    }

    fn tree(rows: &[(usize, &str)]) -> Vec<(usize, String)> {
        rows.iter().map(|(d, n)| (*d, (*n).to_owned())).collect()
    }

    #[test]
    fn entry_points_are_grouped_under_their_application() {
        let (p, _) = shop();
        let index = BoundaryIndex::new(&p, Lang::Fr);
        let rows = index.visible_rows(PointFilter::All, "", &HashSet::new());
        assert_eq!(
            shape(&index, &rows),
            tree(&[
                (0, "Boutique"),
                (1, "Commandes"),
                (2, "Passer une commande"),
                (1, "Réindexer"),
                (0, "<hors>"),
                (1, "Outils"),
                (2, "Purger"),
            ])
        );
        let pass = &index.points[0];
        assert_eq!(pass.connection, "POST /commandes");
        assert_eq!(index.points[1].connection, "chaque nuit à 3 h");
    }

    #[test]
    fn the_filter_keeps_matches_and_their_groups() {
        let (p, _) = shop();
        let index = BoundaryIndex::new(&p, Lang::Fr);
        let collapsed = HashSet::from([Group::OutsideApplication]);
        // Par la route, sans tenir compte des accents ni de la casse, même replié.
        let rows = index.visible_rows(PointFilter::All, "COMMANDES", &collapsed);
        assert_eq!(
            shape(&index, &rows),
            tree(&[
                (0, "Boutique"),
                (1, "Commandes"),
                (2, "Passer une commande")
            ])
        );
        let rows = index.visible_rows(PointFilter::All, "purg", &collapsed);
        assert_eq!(
            shape(&index, &rows),
            tree(&[(0, "<hors>"), (1, "Outils"), (2, "Purger")])
        );
        // Par l'application : tout ce qu'elle contient.
        assert_eq!(
            index
                .visible_rows(PointFilter::All, "boutique", &collapsed)
                .len(),
            4
        );
        assert!(
            index
                .visible_rows(PointFilter::All, "zzz", &collapsed)
                .is_empty()
        );
    }

    #[test]
    fn a_collapsed_group_hides_its_content() {
        let (p, [_, orders, ..]) = shop();
        let index = BoundaryIndex::new(&p, Lang::Fr);
        let collapsed = HashSet::from([Group::System(orders), Group::OutsideApplication]);
        let rows = index.visible_rows(PointFilter::All, "", &collapsed);
        assert_eq!(
            shape(&index, &rows),
            tree(&[
                (0, "Boutique"),
                (1, "Commandes"),
                (1, "Réindexer"),
                (0, "<hors>")
            ])
        );
    }

    /// La boutique, et ce qui en sort.
    fn shop_with_exits() -> Project {
        let (mut p, [shop, orders, ..]) = shop();
        let root = p.root();
        let mut exit = |parent, name: &str, kind, fill: fn(&mut System)| {
            let mut system = System::new(Some(parent), name, Position::default());
            system.kind = kind;
            fill(&mut system);
            p.apply(&ChangeSet(vec![Change::created(system)]));
        };
        exit(orders, "Débiter la carte", SystemKind::HttpCall, |s| {
            s.http_method = HttpMethod::Post;
            s.route = "https://api.paiement.exemple/debits".into();
        });
        exit(shop, "Écrire la facture", SystemKind::File, |s| {
            s.destination = "factures/{mois}.pdf".into();
        });
        exit(shop, "Annoncer", SystemKind::Message, |s| {
            s.destination = "commandes.payees".into();
        });
        exit(root, "Prévenir", SystemKind::Notification, |s| {
            s.destination = "SMS au livreur".into();
        });
        p
    }

    #[test]
    fn exits_share_the_tree_and_can_be_shown_alone() {
        let p = shop_with_exits();
        let index = BoundaryIndex::new(&p, Lang::Fr);
        let none = HashSet::new();
        assert_eq!(
            PointFilter::ALL.map(|shown| index.count(shown)),
            [7, 3, 4],
            "all, entries, exits"
        );
        assert_eq!(
            shape(&index, &index.visible_rows(PointFilter::All, "", &none)),
            tree(&[
                (0, "Boutique"),
                (1, "Annoncer"),
                (1, "Commandes"),
                (2, "Débiter la carte"),
                (2, "Passer une commande"),
                (1, "Écrire la facture"),
                (1, "Réindexer"),
                (0, "<hors>"),
                (1, "Outils"),
                (2, "Purger"),
                (1, "Prévenir"),
            ])
        );
        assert_eq!(
            shape(&index, &index.visible_rows(PointFilter::Exits, "", &none)),
            tree(&[
                (0, "Boutique"),
                (1, "Annoncer"),
                (1, "Commandes"),
                (2, "Débiter la carte"),
                (1, "Écrire la facture"),
                (0, "<hors>"),
                (1, "Prévenir"),
            ])
        );
        assert_eq!(index.visible_rows(PointFilter::Entries, "", &none).len(), 7);
    }

    #[test]
    fn exits_are_found_by_address_destination_and_method() {
        let p = shop_with_exits();
        let index = BoundaryIndex::new(&p, Lang::Fr);
        let none = HashSet::new();
        let found = |shown, query: &str| {
            let rows = index.visible_rows(shown, query, &none);
            let names = rows.iter().filter_map(|row| match row.subject {
                RowSubject::Point(i) => Some(index.points[i].name.clone()),
                RowSubject::Group(_) => None,
            });
            names.collect::<Vec<_>>()
        };
        assert_eq!(
            found(PointFilter::All, "paiement.exemple"),
            ["Débiter la carte"]
        );
        assert_eq!(found(PointFilter::All, "https"), ["Débiter la carte"]);
        assert_eq!(found(PointFilter::All, "factures/"), ["Écrire la facture"]);
        assert_eq!(found(PointFilter::All, "payees"), ["Annoncer"]);
        assert_eq!(found(PointFilter::All, "sms"), ["Prévenir"]);
        // Le chemin compte aussi, et le choix entrées ou sorties s'ajoute à la recherche.
        assert_eq!(found(PointFilter::Exits, "post"), ["Débiter la carte"]);
        assert_eq!(found(PointFilter::Entries, "post"), ["Passer une commande"]);
        assert_eq!(found(PointFilter::Exits, "purger"), Vec::<String>::new());
    }

    #[test]
    fn details_say_where_it_goes() {
        let p = shop_with_exits();
        let index = BoundaryIndex::new(&p, Lang::Fr);
        let detail = |name| {
            let mut points = index.points.iter();
            points.find(|e| e.name == name).unwrap().connection.clone()
        };
        assert_eq!(
            detail("Débiter la carte"),
            "POST api.paiement.exemple/debits"
        );
        assert_eq!(detail("Écrire la facture"), "factures/{mois}.pdf");
        assert_eq!(detail("Prévenir"), "SMS au livreur");
        assert_eq!(method_and_address(HttpMethod::Unspecified, ""), "");
        assert_eq!(method_and_address(HttpMethod::Get, ""), "GET");
    }

    #[test]
    fn matches_are_found_without_accents() {
        assert_eq!(matched_ranges("Réindexer", "reind"), vec![0..6]);
        assert_eq!(matched_ranges("POST /commandes", "post cmd"), vec![0..4]);
        assert_eq!(matched_ranges("aaa", "a aa"), vec![0..3]);
        assert!(
            matched_ranges("Œuvre", "oeu").is_empty(),
            "not one char for one char"
        );
    }

    #[test]
    fn nested_applications_stay_in_one_tree() {
        let mut p = Project::new("P");
        let root = p.root();
        let outer = add(&mut p, root, "Extérieur", SystemKind::Application);
        let a = add(&mut p, outer, "A", SystemKind::Task);
        let inner = add(&mut p, outer, "Intérieur", SystemKind::Application);
        add(&mut p, inner, "B", SystemKind::Task);
        add(&mut p, outer, "C", SystemKind::Task);
        let index = BoundaryIndex::new(&p, Lang::Fr);
        let rows = index.visible_rows(PointFilter::All, "", &HashSet::new());
        assert_eq!(
            shape(&index, &rows),
            tree(&[
                (0, "Extérieur"),
                (1, "A"),
                (1, "C"),
                (1, "Intérieur"),
                (2, "B"),
            ])
        );
        assert_eq!(index.points[0].id, a);
    }
}

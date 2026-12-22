//! Fenêtre « Entrées et sorties » : là où le programme se met en marche (tâches, endpoints HTTP) et
//! là où il agit vers l'extérieur (appels HTTP, fichiers, messages, notifications), rangés sous
//! leur application, filtrables au clavier, et qui mènent au nœud.
//!
//! La liste est calculée une fois à l'ouverture : la fenêtre est modale, le projet ne change pas
//! pendant qu'elle est ouverte. Le filtre ne refait que l'arbre, sans relire le projet.

use crate::{
    dialog::{self, JustOpened},
    icons::Icon,
    kinds, motion,
    rank::{fold, rank_folded},
    widgets,
};
use archibald_canvas::theme::{self, Palette, motion::QUICK};
use archibald_core::{HttpMethod, Project, SystemId, SystemKind};
use archibald_export::display_name;
use archibald_i18n::Lang;
use egui::{
    Color32, EventFilter, FontId, Id, Key, Modifiers, Rect, ScrollArea, Sense, Stroke, StrokeKind,
    TextEdit, TextFormat, Ui, UiBuilder,
    accesskit::{self, Role},
    pos2,
    text::LayoutJob,
    vec2,
};
use std::{collections::HashSet, ops::Range};

const ROW: f32 = 34.0;
const INDENT: f32 = 20.0;

/// Un point d'entrée ou de sortie, et de quoi le ranger et le retrouver.
#[derive(Clone, Debug)]
pub struct BoundaryPoint {
    pub id: SystemId,
    pub kind: SystemKind,
    pub name: String,
    /// Où il se branche : « POST /commandes », « factures/{mois}.pdf » ; le moment et la répétition
    /// pour une tâche.
    pub detail: String,
    /// Systèmes entre le haut de son groupe et lui, du plus haut à son parent.
    chain: Vec<SystemId>,
    /// Aucune application ne le contient.
    outside: bool,
    /// Son nom et ceux des systèmes du chemin, sans casse ni accent.
    names: Vec<String>,
    /// Détail et adresse entière, de même.
    places: String,
}

impl BoundaryPoint {
    /// Chaque mot de `query`, déjà passée par `fold`, se trouve quelque part. Un nom accepte des
    /// lettres sautées ; pas une adresse, si longue que presque tout y répondrait.
    fn answers(&self, query: &str) -> bool {
        query.split_whitespace().all(|word| {
            let mut names = self.names.iter();
            self.places.contains(word) || names.any(|name| rank_folded(word, name).is_some())
        })
    }
}

/// Ce que la fenêtre montre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    All,
    Entries,
    Exits,
}

impl Shown {
    const ALL: [Self; 3] = [Self::All, Self::Entries, Self::Exits];

    fn keeps(self, kind: SystemKind) -> bool {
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
    fn none_key(self) -> &'static str {
        match self {
            Self::All => "boundary.none",
            Self::Entries => "boundary.no_entries",
            Self::Exits => "boundary.no_exits",
        }
    }

    /// Il y en a, mais aucun ne répond à la recherche.
    fn no_result_key(self) -> &'static str {
        match self {
            Self::All => "boundary.no_result",
            Self::Entries => "boundary.no_entry_found",
            Self::Exits => "boundary.no_exit_found",
        }
    }
}

/// Ce qui regroupe des points d'entrée ou de sortie : un système, ou « Hors application ».
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GroupKey {
    Outside,
    System(SystemId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowKind {
    Group(GroupKey),
    /// Rang dans [`BoundaryIndex::entries`].
    Point(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub depth: usize,
    pub kind: RowKind,
}

/// Les points d'entrée et de sortie du projet, et les systèmes qui les contiennent.
pub struct BoundaryIndex {
    pub points: Vec<BoundaryPoint>,
    /// Nom et genre des systèmes qui servent de groupes.
    groups: std::collections::HashMap<SystemId, (String, SystemKind)>,
}

impl BoundaryIndex {
    pub fn new(project: &Project, lang: Lang) -> Self {
        let mut groups = std::collections::HashMap::new();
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
                let top_app = above
                    .iter()
                    .rposition(|s| s.kind == SystemKind::Application);
                let outside = top_app.is_none();
                if let Some(top) = top_app {
                    above.truncate(top + 1);
                }
                above.reverse();
                let detail = detail(system);
                // L'adresse entière : `detail` en tait le début.
                let places = fold(&format!("{detail} {}", system.route));
                let mut names = vec![fold(&system.name)];
                for s in &above {
                    groups
                        .entry(s.id)
                        .or_insert_with(|| (display_name(lang, &s.name), s.kind));
                    names.push(fold(&s.name));
                }
                BoundaryPoint {
                    id: system.id,
                    kind: system.kind,
                    name: display_name(lang, &system.name),
                    detail,
                    chain: above.iter().map(|s| s.id).collect(),
                    outside,
                    names,
                    places,
                }
            })
            .collect();
        Self { points, groups }
    }

    pub fn count(&self, shown: Shown) -> usize {
        self.points.iter().filter(|p| shown.keeps(p.kind)).count()
    }

    pub fn group(&self, id: SystemId) -> Option<(&str, SystemKind)> {
        self.groups
            .get(&id)
            .map(|(name, kind)| (name.as_str(), *kind))
    }

    /// L'arbre à montrer : les applications d'abord, dans l'ordre du projet, puis « Hors
    /// application ». Avec une recherche, seuls les points qui y répondent et leurs groupes, tous
    /// dépliés ; sans recherche, les groupes repliés cachent leur contenu.
    pub fn rows(&self, shown: Shown, query: &str, collapsed: &HashSet<GroupKey>) -> Vec<Row> {
        let query = fold(query);
        let filtering = !query.trim().is_empty();
        let kept: Vec<usize> = (0..self.points.len())
            .filter(|i| shown.keeps(self.points[*i].kind))
            .filter(|i| !filtering || self.points[*i].answers(&query))
            .collect();
        let mut rows = Vec::new();
        for outside in [false, true] {
            let part: Vec<usize> = kept
                .iter()
                .copied()
                .filter(|i| self.points[*i].outside == outside)
                .collect();
            if part.is_empty() {
                continue;
            }
            let offset = usize::from(outside);
            if outside {
                rows.push(Row {
                    depth: 0,
                    kind: RowKind::Group(GroupKey::Outside),
                });
            }
            // Le parcours en profondeur du projet garde les frères ensemble : un groupe n'est
            // ouvert qu'une fois.
            let mut previous: &[SystemId] = &[];
            for index in part {
                let chain = &self.points[index].chain;
                let common = previous
                    .iter()
                    .zip(chain)
                    .take_while(|(a, b)| a == b)
                    .count();
                for (level, id) in chain.iter().enumerate().skip(common) {
                    rows.push(Row {
                        depth: level + offset,
                        kind: RowKind::Group(GroupKey::System(*id)),
                    });
                }
                rows.push(Row {
                    depth: chain.len() + offset,
                    kind: RowKind::Point(index),
                });
                previous = chain;
            }
        }
        if filtering {
            return rows;
        }
        let mut hidden_below: Option<usize> = None;
        rows.retain(|row| {
            if let Some(depth) = hidden_below {
                if row.depth > depth {
                    return false;
                }
                hidden_below = None;
            }
            if let RowKind::Group(key) = row.kind
                && collapsed.contains(&key)
            {
                hidden_below = Some(row.depth);
            }
            true
        });
        rows
    }
}

/// « POST /commandes » ; « chaque nuit à 3 h · toutes les 5 min » ; « commandes.payees ».
fn detail(system: &archibald_core::System) -> String {
    match system.kind {
        SystemKind::HttpEndpoint => {
            let route = if system.route.trim().is_empty() {
                "/"
            } else {
                system.route.trim()
            };
            with_method(system.http_method, route)
        }
        SystemKind::HttpCall => {
            // « https:// » n'apprend rien, et prendrait la place du nom.
            let address = system.route.trim();
            let address = address.strip_prefix("https://").unwrap_or(address);
            with_method(system.http_method, address)
        }
        kind if kind.has_destination() => system.destination.trim().to_owned(),
        _ => [system.schedule.trim(), system.recurrence.trim()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
    }
}

fn with_method(method: HttpMethod, address: &str) -> String {
    let parts = [kinds::method_text(method), address];
    let parts: Vec<_> = parts.into_iter().filter(|s| !s.is_empty()).collect();
    parts.join(" ")
}

/// Ces genres se reconnaissent d'abord à leur adresse, écrite comme du code ; les autres, à leur
/// nom.
fn leads_with_detail(kind: SystemKind) -> bool {
    kind.has_route() || matches!(kind, SystemKind::File | SystemKind::Message)
}

/// Parties de `text` (en octets) où se trouve un mot du filtre, pour les mettre en gras. Rien si
/// le repli des accents ne garde pas un caractère pour un caractère : mieux vaut ne rien
/// souligner que souligner à côté.
pub fn matches(text: &str, query: &str) -> Vec<Range<usize>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let folded: Vec<String> = chars.iter().map(|(_, c)| fold(&c.to_string())).collect();
    if folded.iter().any(|f| f.chars().count() != 1) {
        return Vec::new();
    }
    let folded: Vec<char> = folded.iter().filter_map(|f| f.chars().next()).collect();
    let mut found = Vec::new();
    for word in fold(query).split_whitespace() {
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

pub enum Outcome {
    Open,
    Closed,
    Picked(SystemId),
}

pub struct BoundaryDialog {
    index: BoundaryIndex,
    shown: Shown,
    query: String,
    collapsed: HashSet<GroupKey>,
    rows: Vec<Row>,
    highlighted: usize,
}

impl BoundaryDialog {
    pub fn new(project: &Project, lang: Lang) -> Self {
        let index = BoundaryIndex::new(project, lang);
        let collapsed = HashSet::new();
        let rows = index.rows(Shown::All, "", &collapsed);
        let mut dialog = Self {
            index,
            shown: Shown::All,
            query: String::new(),
            collapsed,
            rows,
            highlighted: 0,
        };
        dialog.highlight_first();
        dialog
    }

    /// La première ligne utile est le premier point, pas son application.
    fn highlight_first(&mut self) {
        let mut rows = self.rows.iter();
        let first = rows.position(|r| matches!(r.kind, RowKind::Point(_)));
        self.highlighted = first.unwrap_or(0);
    }

    pub fn show(&mut self, ctx: &egui::Context, lang: Lang) -> Outcome {
        let title = lang.tr("boundary.title");
        let close = lang.tr("app.close");
        let (picked, closed) = dialog::show(ctx, "boundary", title, close, 500.0, |ui, opened| {
            self.content(ui, lang, opened)
        });
        match picked {
            Some(id) => Outcome::Picked(id),
            None if closed => Outcome::Closed,
            None => Outcome::Open,
        }
    }

    fn refilter(&mut self) {
        let current = self.rows.get(self.highlighted).copied();
        self.rows = self.index.rows(self.shown, &self.query, &self.collapsed);
        // Garder la même ligne quand elle est toujours là (repli, dépli).
        let kept = current.and_then(|row| self.rows.iter().position(|r| r.kind == row.kind));
        self.highlighted = kept.unwrap_or(0);
    }

    /// Le groupe ou l'entrée qui contient la ligne `at`.
    fn parent_row(&self, at: usize) -> Option<usize> {
        let depth = self.rows.get(at)?.depth;
        (0..at).rev().find(|i| self.rows[*i].depth < depth)
    }

    fn target(&self, row: Row) -> Option<SystemId> {
        match row.kind {
            RowKind::Point(index) => Some(self.index.points[index].id),
            RowKind::Group(GroupKey::System(id)) => Some(id),
            RowKind::Group(GroupKey::Outside) => None,
        }
    }

    /// Flèches et Entrée ; renvoie le nœud où aller.
    fn keyboard(&mut self, ui: &mut Ui) -> Option<SystemId> {
        // Gauche et droite déplacent le curseur dans un filtre non vide : l'arbre est alors tout
        // déplié, il n'y a rien à replier.
        let tree_keys = self.query.is_empty();
        let (down, up, enter, left, right) = ui.input_mut(|i| {
            let mut key = |k| i.consume_key(Modifiers::NONE, k);
            (
                key(Key::ArrowDown),
                key(Key::ArrowUp),
                key(Key::Enter),
                tree_keys && key(Key::ArrowLeft),
                tree_keys && key(Key::ArrowRight),
            )
        });
        let count = self.rows.len();
        if count == 0 {
            return None;
        }
        if down {
            self.highlighted = (self.highlighted + 1) % count;
        }
        if up {
            self.highlighted = (self.highlighted + count - 1) % count;
        }
        let row = self.rows[self.highlighted.min(count - 1)];
        if let RowKind::Group(key) = row.kind {
            let collapsed = self.collapsed.contains(&key);
            if left && !collapsed {
                self.collapsed.insert(key);
                self.refilter();
                return None;
            }
            if right && collapsed {
                self.collapsed.remove(&key);
                self.refilter();
                return None;
            }
            if right {
                self.highlighted = (self.highlighted + 1).min(count - 1);
            }
        }
        if left && let Some(parent) = self.parent_row(self.highlighted) {
            self.highlighted = parent;
        }
        if enter {
            return match row.kind {
                RowKind::Group(GroupKey::Outside) => {
                    self.toggle(GroupKey::Outside);
                    None
                }
                _ => self.target(row),
            };
        }
        None
    }

    fn toggle(&mut self, key: GroupKey) {
        if !self.collapsed.remove(&key) {
            self.collapsed.insert(key);
        }
        self.refilter();
    }

    /// Rang du segment qui a le focus.
    fn focused_segment(&self, ui: &Ui, segments: Id) -> Option<usize> {
        let focused = ui.memory(|m| m.focused())?;
        (0..Shown::ALL.len()).find(|i| segments.with(*i) == focused)
    }

    /// Comme tout groupe de boutons radio : gauche et droite choisissent, bas passe à la recherche.
    fn segment_keys(&mut self, ui: &Ui, segments: Id, at: usize, field: Id) {
        // Sans ce filtre, egui déplacerait aussi le focus de lui-même.
        let arrows = EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(segments.with(at), arrows));
        let (left, right, down) = ui.input_mut(|i| {
            let mut key = |k| i.consume_key(Modifiers::NONE, k);
            (
                key(Key::ArrowLeft),
                key(Key::ArrowRight),
                key(Key::ArrowDown),
            )
        });
        if down {
            ui.memory_mut(|m| m.request_focus(field));
        }
        let to = match (left, right) {
            (true, _) => at.saturating_sub(1),
            (_, true) => (at + 1).min(Shown::ALL.len() - 1),
            _ => return,
        };
        ui.memory_mut(|m| m.request_focus(segments.with(to)));
        self.show_only(Shown::ALL[to]);
    }

    fn show_only(&mut self, shown: Shown) {
        self.shown = shown;
        self.refilter();
        self.highlight_first();
    }

    /// « Tout · 5 », « Entrées · 2 », « Sorties · 3 ». Vrai si on vient de choisir à la souris.
    fn segments(&mut self, ui: &mut Ui, lang: Lang, id: Id) -> bool {
        let labels = Shown::ALL.map(|shown| {
            let count = self.index.count(shown).to_string();
            (shown, lang.tr_with(shown.label_key(), &[("n", &count)]))
        });
        let options = labels
            .each_ref()
            .map(|(shown, text)| (*shown, text.as_str()));
        let group = id.with("group");
        let inside = UiBuilder::new()
            .id_salt("shown_group")
            .accessibility_parent(group);
        let mut chosen = self.shown;
        let place = ui.available_rect_before_wrap();
        ui.interact(place.with_max_y(place.top()), group, Sense::hover());
        ui.ctx().accesskit_node_builder(group, |node| {
            node.set_role(Role::RadioGroup);
            node.set_label(lang.tr("boundary.shown"));
        });
        let inner = ui.scope_builder(inside, |ui| {
            widgets::segmented(ui, id, &mut chosen, &options).0
        });
        if !inner.inner {
            return false;
        }
        self.show_only(chosen);
        ui.input(|i| i.pointer.any_click())
    }

    fn content(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        JustOpened(just_opened): JustOpened,
    ) -> Option<SystemId> {
        let id = ui.scope_id().with("filter");
        let segments = ui.scope_id().with("shown");
        // Sur le choix entrées/sorties, les flèches et Entrée ne parlent pas à l'arbre.
        let mut picked = match self.focused_segment(ui, segments) {
            Some(at) => {
                self.segment_keys(ui, segments, at, id);
                None
            }
            None => self.keyboard(ui),
        };
        let palette = Palette::of(ui.ctx());
        let chosen = self.segments(ui, lang, segments);
        ui.add_space(10.0);
        let margin = egui::Margin {
            left: 38,
            right: 12,
            top: 9,
            bottom: 9,
        };
        let edit = TextEdit::singleline(&mut self.query)
            .id(id)
            .hint_text(lang.tr("boundary.filter_hint"))
            .desired_width(f32::INFINITY)
            .font(FontId::new(15.0, egui::FontFamily::Proportional))
            .frame(widgets::field_frame(ui, id, margin))
            .event_filter(EventFilter {
                vertical_arrows: true,
                horizontal_arrows: true,
                ..Default::default()
            });
        let field = ui.add(edit).accessible_name(lang.tr("boundary.filter"));
        let lens = Rect::from_center_size(
            pos2(field.rect.left() + 20.0, field.rect.center().y),
            vec2(16.0, 16.0),
        );
        Icon::Search.paint(ui.painter(), lens, palette.ink_soft);
        // À la souris, on reprend la recherche où on l'avait laissée. Après le champ : le clic, hors
        // de lui, vient de lui retirer le focus.
        if just_opened || chosen {
            field.request_focus();
        }
        if field.changed() {
            self.refilter();
            self.highlight_first();
        }
        ui.add_space(10.0);

        if self.rows.is_empty() {
            let empty = if self.index.count(self.shown) == 0 {
                self.shown.none_key()
            } else {
                self.shown.no_result_key()
            };
            ui.add_space(8.0);
            widgets::hint(ui, lang.tr(empty));
            ui.add_space(8.0);
        } else {
            picked = picked.or_else(|| self.tree(ui, lang));
        }
        ui.add_space(10.0);
        widgets::hint(ui, lang.tr("boundary.help"));
        picked
    }

    fn tree(&mut self, ui: &mut Ui, lang: Lang) -> Option<SystemId> {
        let height = (ui.ctx().content_rect().height() - 310.0).clamp(ROW * 3.0, 420.0);
        let tree_id = ui.scope_id().with("tree");
        let highlighted = self.highlighted.min(self.rows.len() - 1);
        let row_id = |row: &Row| tree_id.with(row.kind);
        let active = row_id(&self.rows[highlighted]).accesskit_id();
        let mut picked = None;
        let mut toggled = None;
        ScrollArea::vertical()
            .id_salt("boundary_rows")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let (whole, _) = ui.allocate_exact_size(
                    vec2(ui.available_width(), ROW * self.rows.len() as f32),
                    Sense::hover(),
                );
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
                        let lit = position == highlighted;
                        let response = ui.interact(rect, row_id(row), Sense::click());
                        let label = self.describe(*row, lang);
                        let expanded = match row.kind {
                            RowKind::Group(key) => Some(!self.collapsed.contains(&key)),
                            RowKind::Point(_) => None,
                        };
                        ui.ctx().accesskit_node_builder(response.id, |node| {
                            node.set_role(Role::TreeItem);
                            node.set_label(label);
                            node.set_level(row.depth + 1);
                            node.set_selected(lit);
                            if let Some(expanded) = expanded {
                                node.set_expanded(expanded);
                            }
                            node.add_action(accesskit::Action::Click);
                        });
                        if lit
                            && ui.input(|i| {
                                i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowUp)
                            })
                        {
                            response.scroll_to_me(None);
                        }
                        if ui.is_rect_visible(rect) {
                            self.paint_row(ui, rect, *row, (lit, response.hovered()), lang);
                        }
                        if response.clicked() {
                            match row.kind {
                                RowKind::Group(GroupKey::Outside) => {
                                    toggled = Some(GroupKey::Outside);
                                }
                                _ => picked = self.target(*row),
                            }
                        }
                    }
                });
            });
        if let Some(key) = toggled {
            self.toggle(key);
        }
        picked
    }

    /// Nom lu par un lecteur d'écran : genre, nom, détail.
    fn describe(&self, row: Row, lang: Lang) -> String {
        match row.kind {
            RowKind::Group(GroupKey::Outside) => lang.tr("boundary.outside").to_owned(),
            RowKind::Group(GroupKey::System(id)) => {
                let (name, kind) = self.index.group(id).unwrap_or(("", SystemKind::Standard));
                format!("{} {name}", lang.tr(kinds::label_key(kind)))
            }
            RowKind::Point(index) => {
                let point = &self.index.points[index];
                let kind = lang.tr(kinds::label_key(point.kind));
                match (leads_with_detail(point.kind), point.detail.is_empty()) {
                    (_, true) => format!("{kind} {}", point.name),
                    (true, false) => format!("{kind} {}, {}", point.detail, point.name),
                    (false, false) => format!("{kind} {}, {}", point.name, point.detail),
                }
            }
        }
    }

    fn paint_row(&self, ui: &Ui, rect: Rect, row: Row, (lit, hovered): (bool, bool), lang: Lang) {
        let ctx = ui.ctx();
        let p = Palette::of(ctx);
        let id = ui.scope_id().with(("boundary_row", row.kind));
        let hover = motion::toggle(ctx, id.with("hover"), hovered, QUICK);
        let painter = ui.painter();
        let radius = theme::RADIUS_CONTROL - 2;
        if lit {
            // Fond allégé et anneau : la ligne active se voit sans dépendre de la seule teinte.
            painter.rect_filled(rect, radius, p.halo());
            painter.rect_stroke(rect, radius, Stroke::new(2.0, p.accent), StrokeKind::Inside);
        } else if hover > 0.0 {
            painter.rect_filled(rect, radius, p.sheet_alt.gamma_multiply(hover));
        }
        let mut x = rect.left() + 10.0 + INDENT * row.depth as f32;
        let y = rect.center().y;
        let body = FontId::new(13.5, egui::FontFamily::Proportional);
        let strong = FontId::new(13.5, theme::semibold());
        let mono = FontId::new(13.0, egui::FontFamily::Monospace);
        let mut job = LayoutJob::default();
        match row.kind {
            RowKind::Group(key) => {
                let chevron = if self.collapsed.contains(&key) && self.query.is_empty() {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                };
                let at = Rect::from_center_size(pos2(x + 6.0, y), vec2(12.0, 12.0));
                chevron.paint(painter, at, p.ink_soft);
                x += 18.0;
                let (name, kind, icon) = match key {
                    GroupKey::Outside => ("", SystemKind::Standard, Icon::Folder),
                    GroupKey::System(id) => {
                        let (name, kind) =
                            self.index.group(id).unwrap_or(("", SystemKind::Standard));
                        (name, kind, Icon::of_kind(kind))
                    }
                };
                let at = Rect::from_center_size(pos2(x + 8.0, y), vec2(16.0, 16.0));
                icon.paint(painter, at, p.ink);
                x += 24.0;
                let name = if key == GroupKey::Outside {
                    lang.tr("boundary.outside")
                } else {
                    name
                };
                self.push_marked(&mut job, name, &strong, &strong, p.ink);
                if kind == SystemKind::Application {
                    let suffix = format!(" · {}", lang.tr("nodes.application"));
                    job.append(&suffix, 0.0, TextFormat::simple(body.clone(), p.ink_soft));
                }
            }
            RowKind::Point(index) => {
                let point = &self.index.points[index];
                // Les couleurs du graphe : la même pastille partout. L'icône et le nom lu disent le
                // genre, la couleur ne fait que le rappeler.
                let (fill, glyph) = if point.kind.is_exit_point() {
                    (p.exit, p.on_exit)
                } else {
                    (p.entry, p.on_entry)
                };
                let center = pos2(x + 9.0, y);
                painter.circle_filled(center, 9.0, fill);
                let at = Rect::from_center_size(center, vec2(12.0, 12.0));
                Icon::of_kind(point.kind).paint(painter, at, glyph);
                x += 26.0;
                if leads_with_detail(point.kind) && !point.detail.is_empty() {
                    let bold = FontId::new(13.0, egui::FontFamily::Monospace);
                    self.push_marked(&mut job, &point.detail, &mono, &bold, p.ink);
                    job.append("  ", 0.0, TextFormat::simple(body.clone(), p.ink_soft));
                    self.push_marked(&mut job, &point.name, &body, &strong, p.ink_soft);
                } else {
                    self.push_marked(&mut job, &point.name, &body, &strong, p.ink);
                    if !point.detail.is_empty() {
                        job.append(" · ", 0.0, TextFormat::simple(body.clone(), p.ink_soft));
                        self.push_marked(&mut job, &point.detail, &body, &strong, p.ink_soft);
                    }
                }
            }
        }
        job.wrap.max_width = (rect.right() - 10.0 - x).max(20.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = painter.layout_job(job);
        let at = pos2(x, y - galley.size().y / 2.0);
        painter.galley(at, galley, p.ink);
    }

    /// Ajoute `text`, les parties trouvées par le filtre en gras.
    fn push_marked(
        &self,
        job: &mut LayoutJob,
        text: &str,
        font: &FontId,
        bold: &FontId,
        color: Color32,
    ) {
        let mut at = 0;
        for range in matches(text, &self.query) {
            job.append(
                &text[at..range.start],
                0.0,
                TextFormat::simple(font.clone(), color),
            );
            job.append(
                &text[range.clone()],
                0.0,
                // Souligné en plus du gras : la police à chasse fixe n'a pas de graisse à elle.
                TextFormat {
                    underline: Stroke::new(1.0, color),
                    ..TextFormat::simple(bold.clone(), color)
                },
            );
            at = range.end;
        }
        job.append(&text[at..], 0.0, TextFormat::simple(font.clone(), color));
    }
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
                let name = match row.kind {
                    RowKind::Group(GroupKey::Outside) => "<hors>".to_owned(),
                    RowKind::Group(GroupKey::System(id)) => index.group(id).unwrap().0.to_owned(),
                    RowKind::Point(i) => index.points[i].name.clone(),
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
        let rows = index.rows(Shown::All, "", &HashSet::new());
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
        assert_eq!(pass.detail, "POST /commandes");
        assert_eq!(index.points[1].detail, "chaque nuit à 3 h");
    }

    #[test]
    fn the_filter_keeps_matches_and_their_groups() {
        let (p, _) = shop();
        let index = BoundaryIndex::new(&p, Lang::Fr);
        let collapsed = HashSet::from([GroupKey::Outside]);
        // Par la route, sans tenir compte des accents ni de la casse, même replié.
        let rows = index.rows(Shown::All, "COMMANDES", &collapsed);
        assert_eq!(
            shape(&index, &rows),
            tree(&[
                (0, "Boutique"),
                (1, "Commandes"),
                (2, "Passer une commande")
            ])
        );
        let rows = index.rows(Shown::All, "purg", &collapsed);
        assert_eq!(
            shape(&index, &rows),
            tree(&[(0, "<hors>"), (1, "Outils"), (2, "Purger")])
        );
        // Par l'application : tout ce qu'elle contient.
        assert_eq!(index.rows(Shown::All, "boutique", &collapsed).len(), 4);
        assert!(index.rows(Shown::All, "zzz", &collapsed).is_empty());
    }

    #[test]
    fn a_collapsed_group_hides_its_content() {
        let (p, [_, orders, ..]) = shop();
        let index = BoundaryIndex::new(&p, Lang::Fr);
        let collapsed = HashSet::from([GroupKey::System(orders), GroupKey::Outside]);
        let rows = index.rows(Shown::All, "", &collapsed);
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
            Shown::ALL.map(|shown| index.count(shown)),
            [7, 3, 4],
            "all, entries, exits"
        );
        assert_eq!(
            shape(&index, &index.rows(Shown::All, "", &none)),
            tree(&[
                (0, "Boutique"),
                (1, "Annoncer"),
                (1, "Commandes"),
                (2, "Débiter la carte"),
                (2, "Passer une commande"),
                (1, "Réindexer"),
                (1, "Écrire la facture"),
                (0, "<hors>"),
                (1, "Outils"),
                (2, "Purger"),
                (1, "Prévenir"),
            ])
        );
        assert_eq!(
            shape(&index, &index.rows(Shown::Exits, "", &none)),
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
        assert_eq!(index.rows(Shown::Entries, "", &none).len(), 7);
    }

    #[test]
    fn exits_are_found_by_address_destination_and_method() {
        let p = shop_with_exits();
        let index = BoundaryIndex::new(&p, Lang::Fr);
        let none = HashSet::new();
        let found = |shown, query: &str| {
            let rows = index.rows(shown, query, &none);
            let names = rows.iter().filter_map(|row| match row.kind {
                RowKind::Point(i) => Some(index.points[i].name.clone()),
                RowKind::Group(_) => None,
            });
            names.collect::<Vec<_>>()
        };
        assert_eq!(found(Shown::All, "paiement.exemple"), ["Débiter la carte"]);
        assert_eq!(found(Shown::All, "https"), ["Débiter la carte"]);
        assert_eq!(found(Shown::All, "factures/"), ["Écrire la facture"]);
        assert_eq!(found(Shown::All, "payees"), ["Annoncer"]);
        assert_eq!(found(Shown::All, "sms"), ["Prévenir"]);
        // Le chemin compte aussi, et le choix entrées ou sorties s'ajoute à la recherche.
        assert_eq!(found(Shown::Exits, "post"), ["Débiter la carte"]);
        assert_eq!(found(Shown::Entries, "post"), ["Passer une commande"]);
        assert_eq!(found(Shown::Exits, "purger"), Vec::<String>::new());
    }

    #[test]
    fn details_say_where_it_goes() {
        let p = shop_with_exits();
        let index = BoundaryIndex::new(&p, Lang::Fr);
        let detail = |name| {
            let mut points = index.points.iter();
            points.find(|e| e.name == name).unwrap().detail.clone()
        };
        assert_eq!(
            detail("Débiter la carte"),
            "POST api.paiement.exemple/debits"
        );
        assert_eq!(detail("Écrire la facture"), "factures/{mois}.pdf");
        assert_eq!(detail("Prévenir"), "SMS au livreur");
        assert_eq!(with_method(HttpMethod::Unspecified, ""), "");
        assert_eq!(with_method(HttpMethod::Get, ""), "GET");
    }

    #[test]
    fn matches_are_found_without_accents() {
        assert_eq!(matches("Réindexer", "reind"), vec![0..6]);
        assert_eq!(matches("POST /commandes", "post cmd"), vec![0..4]);
        assert_eq!(matches("aaa", "a aa"), vec![0..3]);
        assert!(
            matches("Œuvre", "oeu").is_empty(),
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
        let rows = index.rows(Shown::All, "", &HashSet::new());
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

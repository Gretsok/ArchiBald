//! Fenêtre « Points d'entrée » : toutes les tâches et requêtes HTTP du projet, rangées sous leur
//! application, filtrables au clavier, et qui mènent au nœud.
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
use archibald_core::{Project, SystemId, SystemKind};
use archibald_export::display_name;
use archibald_i18n::Lang;
use egui::{
    Color32, FontId, Key, Modifiers, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextEdit,
    TextFormat, Ui, UiBuilder,
    accesskit::{self, Role},
    pos2,
    text::LayoutJob,
    vec2,
};
use std::{collections::HashSet, ops::Range};

const ROW: f32 = 34.0;
const INDENT: f32 = 20.0;

/// Un point d'entrée et de quoi le ranger et le retrouver.
#[derive(Clone, Debug)]
pub struct EntryPoint {
    pub id: SystemId,
    pub kind: SystemKind,
    pub name: String,
    /// « POST /commandes » pour un endpoint ; le moment et la répétition pour une tâche.
    pub detail: String,
    /// Systèmes entre le haut de son groupe et lui, du plus haut à son parent.
    chain: Vec<SystemId>,
    /// Aucune application ne le contient.
    outside: bool,
    /// Nom, détail et chemin, sans casse ni accent : ce que le filtre parcourt.
    haystack: String,
}

/// Ce qui regroupe des points d'entrée : un système, ou « Hors application ».
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GroupKey {
    Outside,
    System(SystemId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowKind {
    Group(GroupKey),
    /// Rang dans [`EntryIndex::entries`].
    Entry(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub depth: usize,
    pub kind: RowKind,
}

/// Les points d'entrée du projet, et les systèmes qui les contiennent.
pub struct EntryIndex {
    pub entries: Vec<EntryPoint>,
    /// Nom et genre des systèmes qui servent de groupes.
    groups: std::collections::HashMap<SystemId, (String, SystemKind)>,
}

impl EntryIndex {
    pub fn new(project: &Project, lang: Lang) -> Self {
        let mut groups = std::collections::HashMap::new();
        let entries = project
            .entry_points()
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
                let mut haystack = format!("{} {detail}", system.name);
                for s in &above {
                    groups
                        .entry(s.id)
                        .or_insert_with(|| (display_name(lang, &s.name), s.kind));
                    haystack.push(' ');
                    haystack.push_str(&s.name);
                }
                EntryPoint {
                    id: system.id,
                    kind: system.kind,
                    name: display_name(lang, &system.name),
                    detail,
                    chain: above.iter().map(|s| s.id).collect(),
                    outside,
                    haystack: fold(&haystack),
                }
            })
            .collect();
        Self { entries, groups }
    }

    pub fn group(&self, id: SystemId) -> Option<(&str, SystemKind)> {
        self.groups
            .get(&id)
            .map(|(name, kind)| (name.as_str(), *kind))
    }

    /// L'arbre à montrer : les applications d'abord, dans l'ordre du projet, puis « Hors
    /// application ». Avec un filtre, seuls les points d'entrée qui y répondent et leurs groupes,
    /// tous dépliés ; sans filtre, les groupes repliés cachent leur contenu.
    pub fn rows(&self, query: &str, collapsed: &HashSet<GroupKey>) -> Vec<Row> {
        let query = fold(query);
        let filtering = !query.trim().is_empty();
        let kept: Vec<usize> = (0..self.entries.len())
            .filter(|i| !filtering || rank_folded(&query, &self.entries[*i].haystack).is_some())
            .collect();
        let mut rows = Vec::new();
        for outside in [false, true] {
            let part: Vec<usize> = kept
                .iter()
                .copied()
                .filter(|i| self.entries[*i].outside == outside)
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
                let chain = &self.entries[index].chain;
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
                    kind: RowKind::Entry(index),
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

/// « POST /commandes » ; « chaque nuit à 3 h · toutes les 5 min ».
fn detail(system: &archibald_core::System) -> String {
    match system.kind {
        SystemKind::HttpEndpoint => {
            let route = if system.route.trim().is_empty() {
                "/"
            } else {
                system.route.trim()
            };
            match kinds::method_text(system.http_method) {
                "" => route.to_owned(),
                method => format!("{method} {route}"),
            }
        }
        _ => [system.schedule.trim(), system.recurrence.trim()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
    }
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

/// Couleurs des points d'entrée (pastille, puis glyphe posé dessus).
///
/// À l'intégration : `palette.entry` et `palette.on_entry`, ajoutées au thème par le canevas.
fn entry_colors(palette: &Palette) -> (Color32, Color32) {
    (palette.ink, palette.panel)
}

pub enum Outcome {
    Open,
    Closed,
    Picked(SystemId),
}

pub struct EntryPointsDialog {
    index: EntryIndex,
    query: String,
    collapsed: HashSet<GroupKey>,
    rows: Vec<Row>,
    highlighted: usize,
}

impl EntryPointsDialog {
    pub fn new(project: &Project, lang: Lang) -> Self {
        let index = EntryIndex::new(project, lang);
        let collapsed = HashSet::new();
        let rows = index.rows("", &collapsed);
        // La première ligne utile est le premier point d'entrée, pas son application.
        let highlighted = rows
            .iter()
            .position(|r| matches!(r.kind, RowKind::Entry(_)))
            .unwrap_or(0);
        Self {
            index,
            query: String::new(),
            collapsed,
            rows,
            highlighted,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, lang: Lang) -> Outcome {
        let title = lang.tr("entry_points.title");
        let close = lang.tr("app.close");
        let (picked, closed) =
            dialog::show(ctx, "entry_points", title, close, 500.0, |ui, opened| {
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
        self.rows = self.index.rows(&self.query, &self.collapsed);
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
            RowKind::Entry(index) => Some(self.index.entries[index].id),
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

    fn content(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        JustOpened(just_opened): JustOpened,
    ) -> Option<SystemId> {
        let mut picked = self.keyboard(ui);
        let palette = Palette::of(ui.ctx());
        let id = ui.scope_id().with("filter");
        let margin = egui::Margin {
            left: 38,
            right: 12,
            top: 9,
            bottom: 9,
        };
        let edit = TextEdit::singleline(&mut self.query)
            .id(id)
            .hint_text(lang.tr("entry_points.filter_hint"))
            .desired_width(f32::INFINITY)
            .font(FontId::new(15.0, egui::FontFamily::Proportional))
            .frame(widgets::field_frame(ui, id, margin))
            .event_filter(egui::EventFilter {
                vertical_arrows: true,
                horizontal_arrows: true,
                ..Default::default()
            });
        let field = ui.add(edit).accessible_name(lang.tr("entry_points.filter"));
        let lens = Rect::from_center_size(
            pos2(field.rect.left() + 20.0, field.rect.center().y),
            vec2(16.0, 16.0),
        );
        Icon::Search.paint(ui.painter(), lens, palette.ink_soft);
        if just_opened {
            field.request_focus();
        }
        if field.changed() {
            self.refilter();
            self.highlighted = self
                .rows
                .iter()
                .position(|r| matches!(r.kind, RowKind::Entry(_)))
                .unwrap_or(0);
        }
        ui.add_space(10.0);

        if self.rows.is_empty() {
            let empty = if self.index.entries.is_empty() {
                "entry_points.none"
            } else {
                "entry_points.no_result"
            };
            ui.add_space(8.0);
            widgets::hint(ui, lang.tr(empty));
            ui.add_space(8.0);
        } else {
            picked = picked.or_else(|| self.tree(ui, lang));
        }
        ui.add_space(10.0);
        widgets::hint(ui, lang.tr("entry_points.help"));
        picked
    }

    fn tree(&mut self, ui: &mut Ui, lang: Lang) -> Option<SystemId> {
        let height = (ui.ctx().content_rect().height() - 260.0).clamp(ROW * 3.0, 420.0);
        let tree_id = ui.scope_id().with("tree");
        let highlighted = self.highlighted.min(self.rows.len() - 1);
        let row_id = |row: &Row| tree_id.with(row.kind);
        let active = row_id(&self.rows[highlighted]).accesskit_id();
        let mut picked = None;
        let mut toggled = None;
        ScrollArea::vertical()
            .id_salt("entry_rows")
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
                    node.set_label(lang.tr("entry_points.tree"));
                    node.set_active_descendant(active);
                });
                let inside = UiBuilder::new()
                    .id_salt("entry_items")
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
                            RowKind::Entry(_) => None,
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
            RowKind::Group(GroupKey::Outside) => lang.tr("entry_points.outside").to_owned(),
            RowKind::Group(GroupKey::System(id)) => {
                let (name, kind) = self.index.group(id).unwrap_or(("", SystemKind::Standard));
                format!("{} {name}", lang.tr(kinds::label_key(kind)))
            }
            RowKind::Entry(index) => {
                let entry = &self.index.entries[index];
                let kind = lang.tr(kinds::label_key(entry.kind));
                match (entry.kind, entry.detail.is_empty()) {
                    (SystemKind::HttpEndpoint, _) => {
                        format!("{kind} {}, {}", entry.detail, entry.name)
                    }
                    (_, true) => format!("{kind} {}", entry.name),
                    (_, false) => format!("{kind} {}, {}", entry.name, entry.detail),
                }
            }
        }
    }

    fn paint_row(&self, ui: &Ui, rect: Rect, row: Row, (lit, hovered): (bool, bool), lang: Lang) {
        let ctx = ui.ctx();
        let p = Palette::of(ctx);
        let id = ui.scope_id().with(("entry_row", row.kind));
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
                    lang.tr("entry_points.outside")
                } else {
                    name
                };
                self.push_marked(&mut job, name, &strong, &strong, p.ink);
                if kind == SystemKind::Application {
                    let suffix = format!(" · {}", lang.tr("nodes.application"));
                    job.append(&suffix, 0.0, TextFormat::simple(body.clone(), p.ink_soft));
                }
            }
            RowKind::Entry(index) => {
                let entry = &self.index.entries[index];
                let (fill, glyph) = entry_colors(p);
                let center = pos2(x + 9.0, y);
                painter.circle_filled(center, 9.0, fill);
                let at = Rect::from_center_size(center, vec2(12.0, 12.0));
                Icon::of_kind(entry.kind).paint(painter, at, glyph);
                x += 26.0;
                if entry.kind == SystemKind::HttpEndpoint {
                    let bold = FontId::new(13.0, egui::FontFamily::Monospace);
                    self.push_marked(&mut job, &entry.detail, &mono, &bold, p.ink);
                    job.append("  ", 0.0, TextFormat::simple(body.clone(), p.ink_soft));
                    self.push_marked(&mut job, &entry.name, &body, &strong, p.ink_soft);
                } else {
                    self.push_marked(&mut job, &entry.name, &body, &strong, p.ink);
                    if !entry.detail.is_empty() {
                        job.append(" · ", 0.0, TextFormat::simple(body.clone(), p.ink_soft));
                        self.push_marked(&mut job, &entry.detail, &body, &strong, p.ink_soft);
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
    use archibald_core::{Change, ChangeSet, HttpMethod, Position, System};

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

    fn shape(index: &EntryIndex, rows: &[Row]) -> Vec<(usize, String)> {
        rows.iter()
            .map(|row| {
                let name = match row.kind {
                    RowKind::Group(GroupKey::Outside) => "<hors>".to_owned(),
                    RowKind::Group(GroupKey::System(id)) => index.group(id).unwrap().0.to_owned(),
                    RowKind::Entry(i) => index.entries[i].name.clone(),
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
        let index = EntryIndex::new(&p, Lang::Fr);
        let rows = index.rows("", &HashSet::new());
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
        let pass = &index.entries[0];
        assert_eq!(pass.detail, "POST /commandes");
        assert_eq!(index.entries[1].detail, "chaque nuit à 3 h");
    }

    #[test]
    fn the_filter_keeps_matches_and_their_groups() {
        let (p, _) = shop();
        let index = EntryIndex::new(&p, Lang::Fr);
        let collapsed = HashSet::from([GroupKey::Outside]);
        // Par la route, sans tenir compte des accents ni de la casse, même replié.
        let rows = index.rows("COMMANDES", &collapsed);
        assert_eq!(
            shape(&index, &rows),
            tree(&[
                (0, "Boutique"),
                (1, "Commandes"),
                (2, "Passer une commande")
            ])
        );
        let rows = index.rows("purg", &collapsed);
        assert_eq!(
            shape(&index, &rows),
            tree(&[(0, "<hors>"), (1, "Outils"), (2, "Purger")])
        );
        // Par l'application : tout ce qu'elle contient.
        assert_eq!(index.rows("boutique", &collapsed).len(), 4);
        assert!(index.rows("zzz", &collapsed).is_empty());
    }

    #[test]
    fn a_collapsed_group_hides_its_content() {
        let (p, [_, orders, ..]) = shop();
        let index = EntryIndex::new(&p, Lang::Fr);
        let collapsed = HashSet::from([GroupKey::System(orders), GroupKey::Outside]);
        let rows = index.rows("", &collapsed);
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
        let index = EntryIndex::new(&p, Lang::Fr);
        let rows = index.rows("", &HashSet::new());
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
        assert_eq!(index.entries[0].id, a);
    }
}

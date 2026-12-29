//! Palette : un champ et une liste filtrée. Sert à chercher dans le projet, à choisir la cible
//! d'une dépendance et la destination d'un déplacement.

use crate::{
    action::PickerPurpose,
    dialog::{self, JustOpened, ListKeys},
    icons::Icon,
    kinds::{CLASS_KINDS, class_kind_key},
    motion,
    search::{self, SearchEntry},
    widgets,
};
use archibald_canvas::theme::{self, Palette, motion::QUICK_DURATION};
use archibald_core::{ClassKind, EntityId, Project};
use archibald_i18n::Lang;
use egui::{Align2, Context, Rect, Role, Sense, TextStyle, Ui, WidgetInfo, pos2, vec2};

const MAX_RESULTS: usize = 60;
const ROW: f32 = 50.0;

pub struct Picker {
    pub purpose: PickerPurpose,
    entries: Vec<SearchEntry>,
    /// Rangs, dans `entries`, de ce qui correspond à `query`. Refait seulement quand elle change :
    /// sur un grand projet, ce tri prend plus d'une image.
    found: Vec<usize>,
    query: String,
    highlighted: usize,
}

pub type Outcome = dialog::Outcome<EntityId>;

impl Picker {
    pub fn new(purpose: PickerPurpose, project: &Project, lang: Lang) -> Self {
        let mut entries = match &purpose {
            PickerPurpose::Search => search::all_entries(project, lang),
            PickerPurpose::AddDependency { from } => {
                search::dependency_targets(project, *from, lang)
            }
            PickerPurpose::Move { nodes } => search::move_targets(project, nodes, lang),
            PickerPurpose::LinkToDependency(id) => search::linkable_elements(project, *id, lang),
        };
        entries.sort_by_cached_key(|e| {
            (
                kind_rank(e.kind),
                crate::rank::fold_case_and_accents(&e.name),
            )
        });
        Self {
            purpose,
            found: search::matching_entries(&entries, "", MAX_RESULTS),
            entries,
            query: String::new(),
            highlighted: 0,
        }
    }

    pub fn show(&mut self, ctx: &Context, lang: Lang) -> Outcome {
        let (title, hint) = match self.purpose {
            PickerPurpose::Search => ("picker.search_title", "picker.search_hint"),
            PickerPurpose::AddDependency { .. } => {
                ("picker.dependency_title", "picker.system_hint")
            }
            PickerPurpose::Move { .. } => ("picker.move_title", "picker.system_hint"),
            PickerPurpose::LinkToDependency(_) => ("picker.link_title", "picker.link_hint"),
        };
        let close = lang.tr("app.close");
        let title = lang.tr(title);
        Outcome::new(dialog::show_dialog(
            ctx,
            "picker",
            title,
            close,
            560.0,
            |ui, just_opened| self.show_search(ui, lang, (title, lang.tr(hint)), just_opened),
        ))
    }

    fn show_search(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        (title, hint): (&str, &str),
        JustOpened(just_opened): JustOpened,
    ) -> Option<EntityId> {
        let keys = ListKeys::take(ui);
        let id = ui.scope_id().with("query");
        let field = widgets::search_field(ui, id, &mut self.query, hint, title);
        if just_opened {
            field.request_focus();
        }
        if field.changed() {
            self.highlighted = 0;
            self.found = search::matching_entries(&self.entries, &self.query, MAX_RESULTS);
        }
        ui.add_space(10.0);

        let found: Vec<_> = self.found.iter().map(|i| &self.entries[*i]).collect();
        if found.is_empty() {
            let empty = match (self.entries.is_empty(), &self.purpose) {
                (true, PickerPurpose::AddDependency { .. }) => "picker.no_dependency_left",
                (true, PickerPurpose::LinkToDependency(_)) => "picker.nothing_to_link",
                (true, _) => "picker.nothing",
                (false, _) => "picker.no_result",
            };
            ui.add_space(8.0);
            widgets::hint(ui, lang.tr(empty));
            ui.add_space(8.0);
            return None;
        }
        self.highlighted = keys.next_index(self.highlighted, found.len());
        let mut picked = keys.enter.then(|| found[self.highlighted].target);
        let height = (ui.ctx().content_rect().height() - 230.0).clamp(ROW * 2.0, 400.0);
        dialog::scrolled_list("results", height).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (index, entry) in found.iter().enumerate() {
                let highlighted = index == self.highlighted;
                let response = entry_row(ui, lang, entry, highlighted);
                if highlighted && keys.moves() {
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    picked = Some(entry.target);
                }
            }
        });
        picked
    }
}

/// Icône du genre désigné par sa clé de traduction : un nœud a la sienne, un membre une flèche.
fn kind_icon(kind: &str) -> Icon {
    if kind == "common.system" {
        return Icon::System;
    }
    if let Some(class) = class_kind(kind) {
        return Icon::of_class(class);
    }
    let mut kinds = crate::kinds::ALL_SYSTEM_KINDS.into_iter();
    let found = kinds.find(|k| crate::kinds::label_key(*k) == kind);
    found.map_or(Icon::ArrowRight, Icon::of_kind)
}

fn class_kind(kind: &str) -> Option<ClassKind> {
    let mut kinds = CLASS_KINDS.into_iter();
    kinds.find(|k| class_kind_key(*k) == kind)
}

/// Ordre des entrées sans recherche : les systèmes, les classes, puis leurs membres.
fn kind_rank(kind: &str) -> u8 {
    match (class_kind(kind), kind_icon(kind)) {
        (Some(_), _) => 1,
        (None, Icon::ArrowRight) => 2,
        _ => 0,
    }
}

/// Nom et genre sur la première ligne, emplacement sur la seconde, après une tuile qui dit
/// d'un coup d'œil de quoi il s'agit.
fn entry_row(ui: &mut Ui, lang: Lang, entry: &SearchEntry, highlighted: bool) -> egui::Response {
    let palette = Palette::of(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let kind = lang.tr(entry.kind);
    response.widget_info(|| {
        let label = format!("{}, {kind}, {}", entry.name, entry.place);
        WidgetInfo::selected(Role::ListBoxOption, true, highlighted, label)
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let lit = motion::toggle_progress(
        ui.ctx(),
        response.id.with("lit"),
        highlighted,
        QUICK_DURATION,
    );
    widgets::row_background(ui, &response, rect, theme::RADIUS_CONTROL, lit);
    if lit > 0.0 {
        // Repère d'accent en marge : la ligne choisie se voit sans dépendre du seul fond.
        let mark = Rect::from_min_size(
            pos2(rect.left() + 3.0, rect.center().y - 10.0 * lit),
            vec2(3.0, 20.0 * lit),
        );
        ui.painter().rect_filled(mark, 2, palette.accent);
    }
    let tile = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.center().y - 15.0),
        vec2(30.0, 30.0),
    );
    let tint = palette
        .canvas_background
        .lerp_to_gamma(palette.selection_halo(), lit);
    ui.painter().rect_filled(tile, 9, tint);
    kind_icon(entry.kind).paint(ui.painter(), tile.shrink(7.0), palette.text);

    let inner = Rect::from_min_max(
        pos2(tile.right() + 12.0, rect.top() + 7.0),
        pos2(rect.right() - 12.0, rect.bottom() - 7.0),
    );
    let small = TextStyle::Small.resolve(ui.style());
    let kind_rect = ui.painter().text(
        inner.right_top() + vec2(0.0, 1.0),
        Align2::RIGHT_TOP,
        kind,
        small.clone(),
        palette.secondary_text,
    );
    let name_width = inner.width() - kind_rect.width() - 12.0;
    let name_font = egui::FontId::new(14.0, theme::semibold_font());
    let name = widgets::elided_line(ui, &entry.name, name_width, name_font);
    ui.painter().galley(inner.min, name, palette.text);
    let place = widgets::elided_line(ui, &entry.place, inner.width(), small);
    let at = inner.left_bottom() - vec2(0.0, place.size().y);
    ui.painter().galley(at, place, palette.secondary_text);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_system_shows_its_own_icon() {
        for kind in crate::kinds::ALL_SYSTEM_KINDS {
            let key = crate::kinds::label_key(kind);
            assert_eq!(kind_icon(key), Icon::of_kind(kind), "{kind:?}");
        }
        assert_eq!(kind_icon("common.system"), Icon::System);
        for kind in CLASS_KINDS {
            let key = class_kind_key(kind);
            assert_eq!(kind_icon(key), Icon::of_class(kind), "{kind:?}");
            assert_eq!(kind_rank(key), 1);
        }
    }
}

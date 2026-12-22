//! Palette : un champ et une liste filtrée. Sert à chercher dans le projet, à choisir la cible
//! d'une dépendance et la destination d'un déplacement.

use crate::{
    action::PickerPurpose,
    dialog::{self, JustOpened},
    icons::Icon,
    motion,
    search::{self, Entry},
    widgets,
};
use archibald_canvas::theme::{self, Palette, motion::QUICK};
use archibald_core::{EntityId, Project};
use archibald_i18n::Lang;
use egui::{
    Align2, Context, Key, Modifiers, Rect, Role, ScrollArea, Sense, TextEdit, TextStyle,
    TextWrapMode, Ui, WidgetInfo, WidgetText, vec2,
};

const MAX_RESULTS: usize = 60;
const ROW: f32 = 50.0;

pub struct Picker {
    pub purpose: PickerPurpose,
    entries: Vec<Entry>,
    /// Rangs, dans `entries`, de ce qui correspond à `query`. Refait seulement quand elle change :
    /// sur un grand projet, ce tri prend plus d'une image.
    found: Vec<usize>,
    query: String,
    highlighted: usize,
}

pub enum Outcome {
    Open,
    Closed,
    Picked(EntityId),
}

impl Picker {
    pub fn new(purpose: PickerPurpose, project: &Project, lang: Lang) -> Self {
        let mut entries = match &purpose {
            PickerPurpose::Search => search::all_entries(project, lang),
            PickerPurpose::AddDependency { from } => {
                search::dependency_targets(project, *from, lang)
            }
            PickerPurpose::Move { nodes } => search::move_targets(project, nodes, lang),
            PickerPurpose::Reference { graph } => search::reference_targets(project, *graph, lang),
        };
        entries.sort_by_cached_key(|e| (kind_rank(e.kind), crate::rank::fold(&e.name)));
        Self {
            purpose,
            found: search::filter(&entries, "", MAX_RESULTS),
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
            PickerPurpose::Reference { .. } => ("nodes.reference_title", "picker.system_hint"),
        };
        let close = lang.tr("app.close");
        let title = lang.tr(title);
        let (picked, closed) =
            dialog::show(ctx, "picker", title, close, 560.0, |ui, just_opened| {
                self.content(ui, lang, (title, lang.tr(hint)), just_opened)
            });
        match picked {
            Some(target) => Outcome::Picked(target),
            None if closed => Outcome::Closed,
            None => Outcome::Open,
        }
    }

    fn content(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        (title, hint): (&str, &str),
        JustOpened(just_opened): JustOpened,
    ) -> Option<EntityId> {
        let (down, up, enter) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Enter),
            )
        });
        let id = ui.scope_id().with("query");
        // Place à gauche pour la loupe, peinte par-dessus le cadre.
        let margin = egui::Margin {
            left: 38,
            right: 12,
            top: 9,
            bottom: 9,
        };
        let edit = TextEdit::singleline(&mut self.query)
            .id(id)
            .hint_text(hint)
            .desired_width(f32::INFINITY)
            .font(egui::FontId::new(15.0, egui::FontFamily::Proportional))
            .frame(widgets::field_frame(ui, id, margin))
            .event_filter(egui::EventFilter {
                vertical_arrows: true,
                horizontal_arrows: true,
                ..Default::default()
            });
        let field = ui.add(edit).accessible_name(title);
        let palette = Palette::of(ui.ctx());
        let lens = Rect::from_center_size(
            egui::pos2(field.rect.left() + 20.0, field.rect.center().y),
            vec2(16.0, 16.0),
        );
        Icon::Search.paint(ui.painter(), lens, palette.ink_soft);
        if just_opened {
            field.request_focus();
        }
        if field.changed() {
            self.highlighted = 0;
            self.found = search::filter(&self.entries, &self.query, MAX_RESULTS);
        }
        ui.add_space(10.0);

        let found: Vec<_> = self.found.iter().map(|i| &self.entries[*i]).collect();
        if found.is_empty() {
            let empty = match (self.entries.is_empty(), &self.purpose) {
                (true, PickerPurpose::AddDependency { .. }) => "picker.no_dependency_left",
                (true, _) => "picker.nothing",
                (false, _) => "picker.no_result",
            };
            ui.add_space(8.0);
            widgets::hint(ui, lang.tr(empty));
            ui.add_space(8.0);
            return None;
        }
        self.highlighted = self.highlighted.min(found.len() - 1);
        if down {
            self.highlighted = (self.highlighted + 1) % found.len();
        }
        if up {
            self.highlighted = (self.highlighted + found.len() - 1) % found.len();
        }
        let mut picked = enter.then(|| found[self.highlighted].target);
        let height = (ui.ctx().content_rect().height() - 230.0).clamp(ROW * 2.0, 400.0);
        ScrollArea::vertical()
            .id_salt("results")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (index, entry) in found.iter().enumerate() {
                    let highlighted = index == self.highlighted;
                    let response = entry_row(ui, lang, entry, highlighted);
                    if highlighted && (up || down) {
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

/// Un système, de quelque genre qu'il soit.
fn is_system(kind: &str) -> bool {
    kind == "common.system" || kind.starts_with("nodes.")
}

fn system_icon(kind: &str) -> Icon {
    use archibald_core::SystemKind;
    let all = [
        SystemKind::Application,
        SystemKind::External,
        SystemKind::Action,
        SystemKind::Task,
        SystemKind::HttpEndpoint,
        SystemKind::Reference,
    ];
    let found = all
        .into_iter()
        .find(|k| crate::kinds::label_key(*k) == kind);
    found.map_or(Icon::System, Icon::of_kind)
}

fn kind_rank(kind: &str) -> u8 {
    match kind {
        "common.class" => 1,
        kind if is_system(kind) => 0,
        _ => 2,
    }
}

/// Nom et genre sur la première ligne, emplacement sur la seconde, après une tuile qui dit
/// d'un coup d'œil de quoi il s'agit.
fn entry_row(ui: &mut Ui, lang: Lang, entry: &Entry, highlighted: bool) -> egui::Response {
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
    let ctx = ui.ctx().clone();
    let hover = motion::toggle(&ctx, response.id.with("hover"), response.hovered(), QUICK);
    let lit = motion::toggle(&ctx, response.id.with("lit"), highlighted, QUICK);
    let strength = hover.max(lit);
    if strength > 0.0 {
        let fill = palette.sheet_alt.gamma_multiply(strength);
        ui.painter().rect_filled(rect, theme::RADIUS_CONTROL, fill);
    }
    if lit > 0.0 {
        // Repère d'accent en marge : la ligne choisie se voit sans dépendre du seul fond.
        let mark = Rect::from_min_size(
            egui::pos2(rect.left() + 3.0, rect.center().y - 10.0 * lit),
            vec2(3.0, 20.0 * lit),
        );
        ui.painter().rect_filled(mark, 2, palette.accent);
    }
    if response.has_focus() {
        widgets::focus_ring_inside(ui, rect, theme::RADIUS_CONTROL);
    }
    let tile = Rect::from_min_size(
        egui::pos2(rect.left() + 12.0, rect.center().y - 15.0),
        vec2(30.0, 30.0),
    );
    let tint = palette.table.lerp_to_gamma(palette.halo(), lit);
    ui.painter().rect_filled(tile, 9, tint);
    let icon = match entry.kind {
        "common.class" => Icon::Class,
        kind if is_system(kind) => system_icon(kind),
        _ => Icon::ArrowRight,
    };
    icon.paint(ui.painter(), tile.shrink(7.0), palette.ink);

    let inner = Rect::from_min_max(
        egui::pos2(tile.right() + 12.0, rect.top() + 7.0),
        egui::pos2(rect.right() - 12.0, rect.bottom() - 7.0),
    );
    let small = TextStyle::Small.resolve(ui.style());
    let kind_rect = ui.painter().text(
        inner.right_top() + vec2(0.0, 1.0),
        Align2::RIGHT_TOP,
        kind,
        small.clone(),
        palette.ink_soft,
    );
    let line = |text: &str, width: f32, font| {
        let text = WidgetText::from(text);
        text.into_galley(ui, Some(TextWrapMode::Truncate), width, font)
    };
    let name_width = inner.width() - kind_rect.width() - 12.0;
    let name = line(
        &entry.name,
        name_width,
        egui::FontId::new(14.0, theme::semibold()),
    );
    ui.painter().galley(inner.min, name, palette.ink);
    let place = line(&entry.place, inner.width(), small);
    let at = inner.left_bottom() - vec2(0.0, place.size().y);
    ui.painter().galley(at, place, palette.ink_soft);
    response
}

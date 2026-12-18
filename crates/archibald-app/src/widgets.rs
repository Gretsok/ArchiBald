//! Contrôles communs à tous les écrans.

use crate::icons::Icon;
use archibald_canvas::theme::{self, Palette};
use egui::{
    Align, Button, FontId, Id, Label, Layout, Popup, PopupCloseBehavior, Response, RichText, Role,
    Sense, Stroke, StrokeKind, TextStyle, TextWrapMode, Ui, WidgetInfo, WidgetText, vec2,
};

/// Côté des boutons réduits à une icône, et hauteur de tous les contrôles.
pub const CONTROL: f32 = 28.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Action principale de l'écran : une seule à la fois.
    Accent,
    /// Action courante, au contour fin.
    Outline,
    /// Sans contour au repos.
    Quiet,
}

/// Bouton de texte, avec ou sans icône.
pub fn button(ui: &mut Ui, look: Look, icon: Option<Icon>, text: &str) -> Response {
    button_with(ui, look, icon, text, false)
}

/// Comme [`button`] ; `compact` ne garde que l'icône, le texte passe en infobulle.
pub fn button_with(
    ui: &mut Ui,
    look: Look,
    icon: Option<Icon>,
    text: &str,
    compact: bool,
) -> Response {
    let compact = compact && icon.is_some();
    let padding = if icon.is_some() { 9.0 } else { 12.0 };
    let gap = 7.0;
    let icon_width = if icon.is_some() { 16.0 } else { 0.0 };
    let font = TextStyle::Button.resolve(ui.style());
    let galley = (!compact).then(|| {
        let room = (ui.available_width() - 2.0 * padding - icon_width - gap).max(24.0);
        let text = WidgetText::from(text);
        text.into_galley(ui, Some(TextWrapMode::Truncate), room, font)
    });
    let size = match &galley {
        None => vec2(CONTROL, CONTROL),
        Some(galley) => {
            let gap = if icon.is_some() { gap } else { 0.0 };
            let width = galley.size().x + icon_width + gap + 2.0 * padding;
            vec2(width, (galley.size().y + 8.0).max(CONTROL))
        }
    };
    let (rect, response) = ui.allocate_exact_size(size.ceil(), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    if ui.is_rect_visible(rect) {
        let palette = Palette::of(ui.ctx());
        let hot = response.hovered() && enabled;
        let (fill, border, ink) = match look {
            Look::Accent if hot => (palette.accent_hover, palette.ink, palette.on_accent),
            Look::Accent => (palette.accent, palette.accent, palette.on_accent),
            Look::Outline if hot => (palette.sheet_alt, palette.ink, palette.ink),
            Look::Outline => (palette.sheet, palette.control, palette.ink),
            Look::Quiet if hot => (palette.sheet_alt, palette.sheet_alt, palette.ink),
            Look::Quiet => (palette.panel, egui::Color32::TRANSPARENT, palette.ink),
        };
        let painter = ui.painter();
        let fill = if look == Look::Quiet && !hot {
            egui::Color32::TRANSPARENT
        } else {
            fill
        };
        painter.rect(rect, 2, fill, Stroke::new(1.0, border), StrokeKind::Inside);
        if response.has_focus() {
            focus_ring(ui, rect);
        }
        let mut x = rect.left() + padding;
        if let Some(icon) = icon {
            let center = if compact {
                rect.center()
            } else {
                egui::pos2(x + 8.0, rect.center().y)
            };
            let area = egui::Rect::from_center_size(center, vec2(16.0, 16.0));
            icon.paint(painter, area, ink);
            x += icon_width + gap;
        }
        if let Some(galley) = &galley {
            let y = rect.center().y - galley.size().y / 2.0;
            painter.galley(egui::pos2(x, y), galley.clone(), ink);
        }
    }
    let elided = galley.as_ref().is_some_and(|g| g.elided);
    if compact || elided {
        response.on_hover_text(text)
    } else {
        response
    }
}

/// Anneau de focus clavier, identique pour tous les contrôles dessinés ici.
pub fn focus_ring(ui: &Ui, rect: egui::Rect) {
    let palette = Palette::of(ui.ctx());
    let ring = Stroke::new(2.0, palette.pencil);
    ui.painter()
        .rect_stroke(rect.expand(1.0), 2, ring, StrokeKind::Inside);
}

/// Bouton réduit à une icône. `name` est lu par les lecteurs d'écran et affiché en infobulle.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str) -> Response {
    button_with(ui, Look::Quiet, Some(icon), name, true)
}

/// Bouton « ⋯ » qui ouvre un menu d'actions secondaires.
pub fn more_menu(ui: &mut Ui, name: &str, content: impl FnOnce(&mut Ui)) -> Response {
    menu_below(ui, Icon::More, name, content)
}

pub fn menu_below(ui: &mut Ui, icon: Icon, name: &str, content: impl FnOnce(&mut Ui)) -> Response {
    let response = icon_button(ui, icon, name);
    show_menu(&response, content);
    response
}

pub fn show_menu(response: &Response, content: impl FnOnce(&mut Ui)) {
    Popup::menu(response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            // Sinon un menu ouvert dans une colonne étroite coupe ses libellés.
            ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
            ui.set_min_width(190.0);
            content(ui);
        });
}

/// Entrée de menu ; ferme le menu quand on la choisit.
pub fn menu_item(ui: &mut Ui, text: &str, shortcut: Option<&str>, enabled: bool) -> bool {
    let mut item = Button::new(text);
    if let Some(shortcut) = shortcut {
        item = item.shortcut_text(shortcut);
    }
    let clicked = ui.add_enabled(enabled, item).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// Entrée à cocher parmi plusieurs.
pub fn menu_choice(ui: &mut Ui, text: &str, selected: bool) -> bool {
    // Les menus effacent le contour des contrôles, sans lequel le rond est invisible.
    let ring = Stroke::new(1.0, Palette::of(ui.ctx()).ink_soft);
    let radio = |ui: &mut Ui| {
        ui.visuals_mut().widgets.inactive.bg_stroke = ring;
        ui.radio(selected, text).clicked()
    };
    let clicked = ui.scope(radio).inner;
    if clicked {
        ui.close();
    }
    clicked
}

/// Petite étiquette au-dessus d'un champ. L'identifiant renvoyé sert à `labelled_by`.
pub fn field_label(ui: &mut Ui, text: &str) -> Id {
    ui.add(Label::new(small(ui, text)).truncate()).id
}

pub fn small(ui: &Ui, text: impl Into<String>) -> RichText {
    RichText::new(text)
        .small()
        .color(Palette::of(ui.ctx()).ink_soft)
}

/// Ligne de petits textes, à la hauteur des textes et non à celle des boutons.
pub fn small_row<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 0.0;
        ui.horizontal(content).inner
    })
    .inner
}

/// Titre de section, posé sur un filet qui traverse tout le panneau.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(12.0);
    rule(ui);
    ui.add_space(6.0);
    heading(ui, title);
}

pub fn heading(ui: &mut Ui, title: &str) {
    let text = RichText::new(title).font(FontId::new(14.0, theme::semibold()));
    let response = ui.add(Label::new(text).truncate());
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));
}

/// Filet horizontal pleine largeur.
pub fn rule(ui: &mut Ui) {
    let stroke = Stroke::new(1.0, Palette::of(ui.ctx()).rule);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, stroke);
}

/// Texte explicatif, en petit et sur plusieurs lignes.
pub fn hint(ui: &mut Ui, text: &str) {
    ui.add(Label::new(small(ui, text)).wrap());
}

/// Calcul en cours, dit par un texte que lit le lecteur d'écran. Sans animation : elle
/// redessinerait l'interface à chaque image pour un calcul qui dure à peine.
pub fn busy(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).weak());
}

/// Ligne dont la droite est réservée à de petits boutons : `right` est dessiné à droite après
/// `left`, qui occupe tout le reste. `state` est prêté tour à tour aux deux.
pub fn row<S: ?Sized, R>(
    ui: &mut Ui,
    state: &mut S,
    right_width: f32,
    left: impl FnOnce(&mut S, &mut Ui) -> R,
    right: impl FnOnce(&mut S, &mut Ui),
) -> R {
    ui.horizontal(|ui| {
        let spacing = ui.spacing().item_spacing.x;
        let left_width = (ui.available_width() - right_width - spacing).max(40.0);
        let layout = Layout::left_to_right(Align::Center);
        let inner = ui
            .allocate_ui_with_layout(vec2(left_width, CONTROL), layout, |ui| {
                ui.set_width(left_width);
                left(state, ui)
            })
            .inner;
        ui.allocate_ui_with_layout(vec2(right_width, CONTROL), layout, |ui| {
            right(state, ui);
        });
        inner
    })
    .inner
}

/// Message qui demande attention, avec son icône : jamais la couleur seule.
pub fn alert(ui: &mut Ui, text: &str) {
    let palette = Palette::of(ui.ctx());
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
        Icon::Warning.paint(ui.painter(), rect, palette.error);
        let response = ui.add(Label::new(RichText::new(text).color(palette.error)).wrap());
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_live(egui::accesskit::Live::Assertive);
        });
    });
}

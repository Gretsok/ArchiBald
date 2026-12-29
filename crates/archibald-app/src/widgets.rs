//! Contrôles communs à tous les écrans, dans l'identité « Atelier clair » : coins arrondis, ombres
//! douces, un seul accent vif pour l'action principale, et de petits mouvements au survol et à
//! l'appui. Chaque écran les emploie plutôt que de dessiner ses propres variantes.

use crate::{icons::Icon, motion};
use archibald_canvas::theme::{self, Palette, RADIUS_CARD, RADIUS_CONTROL, motion::QUICK_DURATION};
use archibald_i18n::Lang;
use egui::{
    Align, Color32, CornerRadius, EventFilter, FontId, FontSelection, Frame, Galley, Id, Label,
    Layout, Margin, Popup, PopupCloseBehavior, Rect, Response, RichText, Role, Sense, Shadow,
    Stroke, StrokeKind, TextStyle, TextWrapMode, Ui, WidgetInfo, WidgetText, emath::TSTransform,
    pos2, vec2,
};
use std::sync::Arc;

/// Hauteur des contrôles, et côté des boutons réduits à une icône.
pub const CONTROL_HEIGHT: f32 = 32.0;
/// Hauteur d'un champ de recherche ([`search_field`]).
pub const SEARCH_HEIGHT: f32 = 36.0;
/// Hauteur d'une entrée de menu.
const MENU_ROW: f32 = 30.0;
/// Côté d'une case ou d'un rond à cocher, et l'écart avec son libellé.
const MARK: f32 = 18.0;
const MARK_GAP: f32 = 10.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    /// Action principale de l'écran, en vermillon : une seule à la fois.
    Accent,
    /// Action courante, posée sur un fond blanc au contour fin.
    Outline,
    /// Sans fond au repos.
    Quiet,
    /// Action forte mais pas principale (« Exporter pour l'IA ») : encre pleine.
    Ink,
}

/// `text` sur une ligne d'au plus `width`, terminée par « … » s'il est plus long.
pub fn elided_line(
    ui: &Ui,
    text: impl Into<WidgetText>,
    width: f32,
    font: impl Into<FontSelection>,
) -> Arc<Galley> {
    text.into()
        .into_galley(ui, Some(TextWrapMode::Truncate), width, font)
}

/// Un compte en toutes lettres : le singulier a sa propre phrase.
pub fn count_text(lang: Lang, count: usize, one: &'static str, many: &'static str) -> String {
    match count {
        1 => lang.tr(one).to_owned(),
        n => lang.tr_with(many, &[("n", &n.to_string())]),
    }
}

/// Fond et anneau de focus d'une ligne qu'on peut choisir ; renvoie l'avancement du survol.
/// `highlight` : intensité du fond sans survol, pour une ligne désignée ou qui a le focus.
pub fn row_background(ui: &Ui, response: &Response, rect: Rect, radius: u8, highlight: f32) -> f32 {
    let hover = motion::hover_progress(response);
    let strength = hover.max(highlight);
    if strength > 0.0 {
        let fill = Palette::of(ui.ctx())
            .alternate_card_background
            .gamma_multiply(strength);
        ui.painter().rect_filled(rect, radius, fill);
    }
    if response.has_focus() {
        focus_ring_inside(ui, rect, radius);
    }
    hover
}

/// Bouton de texte, avec ou sans icône.
pub fn button(ui: &mut Ui, look: ButtonStyle, icon: Option<Icon>, text: &str) -> Response {
    button_with(ui, look, icon, text, false)
}

/// Comme [`button`] ; `compact` ne garde que l'icône, le texte passe en infobulle.
pub fn button_with(
    ui: &mut Ui,
    look: ButtonStyle,
    icon: Option<Icon>,
    text: &str,
    compact: bool,
) -> Response {
    shaped_button(ui, look, icon, text, compact, RADIUS_CONTROL)
}

/// Bouton principal aux coins entièrement ronds, pour une pilule (message, pastille).
pub fn pill_button(ui: &mut Ui, text: &str) -> Response {
    shaped_button(
        ui,
        ButtonStyle::Accent,
        None,
        text,
        false,
        (CONTROL_HEIGHT / 2.0) as u8,
    )
}

fn shaped_button(
    ui: &mut Ui,
    look: ButtonStyle,
    icon: Option<Icon>,
    text: &str,
    compact: bool,
    radius: u8,
) -> Response {
    let compact = compact && icon.is_some();
    let padding = if icon.is_some() { 12.0 } else { 15.0 };
    let gap = 8.0;
    let icon_width = if icon.is_some() { 16.0 } else { 0.0 };
    let font = TextStyle::Button.resolve(ui.style());
    let galley = (!compact).then(|| {
        let room = (ui.available_width() - 2.0 * padding - icon_width - gap).max(24.0);
        elided_line(ui, text, room, font)
    });
    let size = match &galley {
        None => vec2(CONTROL_HEIGHT, CONTROL_HEIGHT),
        Some(galley) => {
            let gap = if icon.is_some() { gap } else { 0.0 };
            let width = galley.size().x + icon_width + gap + 2.0 * padding;
            vec2(width, (galley.size().y + 10.0).max(CONTROL_HEIGHT))
        }
    };
    let (rect, response) = ui.allocate_exact_size(size.ceil(), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx().clone();
        let palette = Palette::of(&ctx);
        let hover = motion::hover_progress(&response);
        let scale = motion::press_scale(&ctx, response.id, response.is_pointer_button_down_on());
        // Les boutons pleins se soulèvent d'un point au survol, comme une carte qu'on effleure.
        let lift = if look == ButtonStyle::Quiet {
            0.0
        } else {
            -hover
        };
        let transform = TSTransform::from_translation(vec2(0.0, lift))
            * motion::scaled_about(rect.center(), scale);
        if response.has_focus() {
            focus_ring(ui, rect, radius);
        }
        motion::paint_transformed(ui, transform, |ui| {
            let ink = paint_button_background(ui, rect, look, hover, compact, palette, radius);
            let mut x = rect.left() + padding;
            if let Some(icon) = icon {
                let center = if compact {
                    rect.center()
                } else {
                    pos2(x + 8.0, rect.center().y)
                };
                let area = Rect::from_center_size(center, vec2(16.0, 16.0));
                icon.paint(ui.painter(), area, ink);
                x += icon_width + gap;
            }
            if let Some(galley) = &galley {
                let y = rect.center().y - galley.size().y / 2.0;
                ui.painter().galley(pos2(x, y), galley.clone(), ink);
            }
        });
    }
    let elided = galley.is_some_and(|g| g.elided);
    tooltip_if(response, compact || elided, text)
}

/// Le texte entier en infobulle, quand il n'est pas déjà tout affiché.
fn tooltip_if(response: Response, hidden: bool, text: &str) -> Response {
    if hidden {
        response.on_hover_text(text)
    } else {
        response
    }
}

/// Fond d'un bouton selon son genre ; renvoie la couleur de ce qui est posé dessus.
fn paint_button_background(
    ui: &Ui,
    rect: Rect,
    look: ButtonStyle,
    hover: f32,
    compact: bool,
    palette: &Palette,
    radius: u8,
) -> Color32 {
    let painter = ui.painter();
    let radius = CornerRadius::same(radius);
    match look {
        ButtonStyle::Accent => {
            // Ombre de la couleur du bouton : il semble éclairer la barre.
            let glow = if palette.dark { 0.22 } else { 0.3 };
            let shadow = Shadow {
                offset: [0, (4.0 + 2.0 * hover).round() as i8],
                blur: (12.0 + 6.0 * hover).round() as u8,
                spread: 0,
                color: palette.accent.gamma_multiply(glow * (0.8 + 0.2 * hover)),
            };
            painter.add(shadow.as_shape(rect, radius));
            let fill = palette.accent.lerp_to_gamma(palette.accent_hover, hover);
            painter.rect_filled(rect, radius, fill);
            palette.on_accent
        }
        ButtonStyle::Ink => {
            painter.add(
                palette
                    .soft_shadow(0.5 + 0.5 * hover)
                    .as_shape(rect, radius),
            );
            let fill = palette
                .text
                .lerp_to_gamma(palette.secondary_text, 0.2 * hover);
            painter.rect_filled(rect, radius, fill);
            palette.panel
        }
        ButtonStyle::Outline => {
            if hover > 0.0 {
                painter.add(palette.soft_shadow(0.45 * hover).as_shape(rect, radius));
            }
            let fill = palette
                .card_background
                .lerp_to_gamma(palette.alternate_card_background, hover);
            let border = palette
                .separator
                .lerp_to_gamma(palette.control_outline, hover);
            painter.rect(
                rect,
                radius,
                fill,
                Stroke::new(1.0, border),
                StrokeKind::Inside,
            );
            palette.text
        }
        ButtonStyle::Quiet => {
            if hover > 0.0 {
                painter.rect_filled(
                    rect,
                    radius,
                    palette.alternate_card_background.gamma_multiply(hover),
                );
            }
            // Une icône seule reste discrète jusqu'au survol.
            if compact {
                palette.secondary_text.lerp_to_gamma(palette.text, hover)
            } else {
                palette.text
            }
        }
    }
}

/// Anneau de focus clavier, identique pour tous les contrôles : un trait bleu détaché du bord.
pub fn focus_ring(ui: &Ui, rect: Rect, radius: u8) {
    let palette = Palette::of(ui.ctx());
    let ring = Stroke::new(2.0, palette.project_type);
    let corner = radius.saturating_add(3);
    ui.painter()
        .rect_stroke(rect.expand(3.0), corner, ring, StrokeKind::Inside);
}

/// Anneau de focus tracé à l'intérieur, pour une ligne qui touche le bord de sa liste.
pub fn focus_ring_inside(ui: &Ui, rect: Rect, radius: u8) {
    let palette = Palette::of(ui.ctx());
    let ring = Stroke::new(2.0, palette.project_type);
    ui.painter()
        .rect_stroke(rect, radius, ring, StrokeKind::Inside);
}

/// Bouton réduit à une icône. `name` est lu par les lecteurs d'écran et affiché en infobulle.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str) -> Response {
    button_with(ui, ButtonStyle::Quiet, Some(icon), name, true)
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

/// Menu attaché à `response` : il sort du bouton en grandissant un peu, puis se pose.
pub fn show_menu(response: &Response, content: impl FnOnce(&mut Ui)) {
    let origin = response.rect.center();
    let id = Popup::default_response_id(response);
    Popup::menu(response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .gap(6.0)
        .frame(Frame::NONE)
        .show(|ui| {
            let t = motion::appearance_progress(ui.ctx(), id, motion::OPEN);
            let eased = theme::motion::ease_out(t);
            let transform = motion::scaled_about(origin, 0.94 + 0.06 * eased);
            motion::paint_transformed(ui, transform, |ui| {
                menu_frame(ui.ctx()).show(ui, |ui| {
                    // Sinon un menu ouvert dans une colonne étroite coupe ses libellés.
                    ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.set_min_width(200.0);
                    content(ui);
                });
            });
        });
}

/// Cadre des menus et des listes flottantes.
pub fn menu_frame(ctx: &egui::Context) -> Frame {
    let palette = Palette::of(ctx);
    Frame::new()
        .fill(palette.panel)
        .stroke(Stroke::new(1.0, palette.separator))
        .corner_radius(RADIUS_CARD)
        .shadow(palette.soft_shadow(1.4))
        .inner_margin(Margin::same(6))
}

/// Ligne d'un menu, à toute sa largeur : `text` à `left` du bord, `right` réservé après lui.
/// La choisir ferme le menu.
fn menu_row(
    ui: &mut Ui,
    text: Arc<Galley>,
    (left, right): (f32, f32),
    describe: impl Fn() -> WidgetInfo,
) -> Response {
    let width = text.size().x + left + right;
    let response = ui.allocate_response(vec2(width, MENU_ROW), Sense::click());
    response.widget_info(describe);
    let rect = response.rect;
    row_background(ui, &response, rect, 8, f32::from(response.has_focus()));
    // Au clavier, une ligne cachée plus bas dans une liste qui défile vient à l'écran.
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    let at = pos2(rect.left() + left, rect.center().y - text.size().y / 2.0);
    let ink = Palette::of(ui.ctx()).text;
    ui.painter().galley(at, text, ink);
    if response.clicked() {
        ui.close();
    }
    response
}

/// Entrée de menu ; ferme le menu quand on la choisit.
pub fn menu_item(ui: &mut Ui, text: &str, shortcut: Option<&str>, enabled: bool) -> bool {
    let palette = Palette::of(ui.ctx());
    let layout = |text: &str, size: f32, color| {
        let font = FontId::proportional(size);
        ui.painter().layout_no_wrap(text.to_owned(), font, color)
    };
    let label = layout(text, 14.0, palette.text);
    let keys = shortcut.map(|keys| layout(keys, 12.0, palette.secondary_text));
    let keys_width = keys.as_ref().map_or(0.0, |k| k.size().x + 24.0);
    ui.add_enabled_ui(enabled, |ui| {
        let row = menu_row(ui, label, (10.0, 14.0 + keys_width), || {
            WidgetInfo::labeled(Role::Button, enabled, text)
        });
        if let Some(keys) = keys {
            let at = row.rect.right_center() - vec2(10.0 + keys.size().x, keys.size().y / 2.0);
            ui.painter().galley(at, keys, palette.secondary_text);
        }
        row.clicked()
    })
    .inner
}

/// Ligne d'une liste de suggestions : toute la largeur, coupée si trop longue. `designated` : celle
/// que le clavier désigne, marquée d'un trait d'accent en plus du fond.
pub fn list_row(ui: &mut Ui, text: &str, designated: bool) -> Response {
    let palette = Palette::of(ui.ctx());
    let width = ui.available_width();
    let galley = elided_line(ui, text, width - 24.0, FontId::proportional(14.0));
    let (rect, response) = ui.allocate_exact_size(vec2(width, MENU_ROW), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, designated, text));
    let strength = motion::hover_progress(&response).max(f32::from(designated));
    if strength > 0.0 {
        let fill = palette.alternate_card_background.gamma_multiply(strength);
        ui.painter().rect_filled(rect, 8, fill);
    }
    if designated {
        let mark = Rect::from_min_size(
            pos2(rect.left() + 3.0, rect.center().y - 7.0),
            vec2(3.0, 14.0),
        );
        ui.painter().rect_filled(mark, 2, palette.accent);
    }
    let at = pos2(rect.left() + 12.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley.clone(), palette.text);
    tooltip_if(response, galley.elided, text)
}

/// Laisse une liste flottante aussi haute que la fenêtre : au-delà de 400 points, egui la ferait
/// défiler sans que rien ne dise qu'elle continue.
pub fn install_menu_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| style.spacing.default_area_size.y = f32::INFINITY);
}

/// Liste déroulante aux couleurs des champs, avec un chevron plutôt que le triangle d'egui.
pub fn combo(id_salt: impl egui::AsIdSalt) -> egui::ComboBox<'static> {
    egui::ComboBox::from_id_salt(id_salt).icon(|ui, rect, _, open| {
        let palette = Palette::of(ui.ctx());
        let icon = if open {
            Icon::ChevronRight
        } else {
            Icon::ChevronDown
        };
        let rect = Rect::from_center_size(rect.center(), vec2(12.0, 12.0));
        icon.paint(ui.painter(), rect, palette.secondary_text);
    })
}

/// Remplit la liste déroulante `combo` de choix et la montre. Renvoie sa réponse, que l'appelant doit
/// nommer, et le nouveau choix s'il change.
pub fn combo_choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    combo: egui::ComboBox<'_>,
    current: T,
    options: &[(T, &str)],
) -> (Response, Option<T>) {
    let mut chosen = current;
    let shown = combo.show_ui(ui, |ui| {
        for (value, text) in options {
            if menu_choice(ui, text, chosen == *value) {
                chosen = *value;
            }
        }
    });
    (shown.response, (chosen != current).then_some(chosen))
}

/// Titre d'un groupe dans un menu ou une liste : se lit, ne se choisit pas.
pub fn menu_heading(ui: &mut Ui, text: &str) {
    let color = Palette::of(ui.ctx()).secondary_text;
    let font = FontId::new(12.0, theme::semibold_font());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    // Une hauteur fixe : egui mesure la liste avant de l'ouvrir, et une rangée `horizontal` y
    // serait plus basse qu'une fois affichée ; la dernière ligne serait alors coupée.
    let size = vec2(galley.size().x + 24.0, MENU_ROW - 2.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let at = pos2(rect.left() + 12.0, rect.bottom() - galley.size().y - 4.0);
    ui.painter().galley(at, galley, color);
}

/// Entrée à choisir parmi plusieurs ; la choisie porte une coche.
pub fn menu_choice(ui: &mut Ui, text: &str, selected: bool) -> bool {
    let family = if selected {
        theme::medium_font()
    } else {
        egui::FontFamily::Proportional
    };
    let ink = Palette::of(ui.ctx()).text;
    let font = FontId::new(14.0, family);
    let label = ui.painter().layout_no_wrap(text.to_owned(), font, ink);
    let enabled = ui.is_enabled();
    let row = menu_row(ui, label, (34.0, 10.0), || {
        WidgetInfo::selected(Role::RadioButton, enabled, selected, text)
    });
    if selected {
        let center = row.rect.left_center() + vec2(17.0, 0.0);
        let mark = Rect::from_center_size(center, vec2(14.0, 14.0));
        Icon::Check.paint(ui.painter(), mark, ink);
    }
    row.clicked()
}

/// Petite étiquette au-dessus d'un champ. L'identifiant renvoyé sert à `labelled_by`.
pub fn field_label(ui: &mut Ui, text: &str) -> Id {
    let palette = Palette::of(ui.ctx());
    let text = RichText::new(text)
        .font(FontId::new(12.0, theme::medium_font()))
        .color(palette.secondary_text);
    ui.add(Label::new(text).truncate()).id
}

pub fn small_text(ui: &Ui, text: impl Into<String>) -> RichText {
    RichText::new(text)
        .small()
        .color(Palette::of(ui.ctx()).secondary_text)
}

/// Ligne de petits textes, à la hauteur des textes et non à celle des boutons.
pub fn small_row<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 0.0;
        ui.horizontal(content).inner
    })
    .inner
}

/// Titre de section : de l'air au-dessus plutôt qu'un filet.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(18.0);
    heading(ui, title);
    ui.add_space(2.0);
}

pub fn heading(ui: &mut Ui, title: &str) {
    title_text(ui, title, 14.5);
}

/// Titre en demi-gras, de la taille voulue.
pub fn title_text(ui: &mut Ui, title: &str, size: f32) -> Response {
    let text = RichText::new(title).font(FontId::new(size, theme::title_font()));
    let response = ui.add(Label::new(text).truncate());
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));
    response
}

/// Texte explicatif, en petit et sur plusieurs lignes.
pub fn hint(ui: &mut Ui, text: &str) {
    ui.add(Label::new(small_text(ui, text)).wrap());
}

/// Calcul en cours, dit par un texte que lit le lecteur d'écran. Sans animation : elle
/// redessinerait l'interface à chaque image pour un calcul qui dure à peine.
pub fn busy(ui: &mut Ui, text: &str) {
    ui.label(small_text(ui, text));
}

/// Ligne dont la droite est réservée à de petits boutons : `right` est dessiné à droite après
/// `left`, qui occupe tout le reste. `state` est prêté tour à tour aux deux.
pub fn row_with_trailing_control<S: ?Sized, R>(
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
            .allocate_ui_with_layout(vec2(left_width, CONTROL_HEIGHT), layout, |ui| {
                ui.set_width(left_width);
                left(state, ui)
            })
            .inner;
        ui.allocate_ui_with_layout(vec2(right_width, CONTROL_HEIGHT), layout, |ui| {
            right(state, ui);
        });
        inner
    })
    .inner
}

/// Surface à peine teintée de `tone`, pour ce qui demande l'attention sans crier.
pub fn tinted_frame(palette: &Palette, tone: Color32) -> Frame {
    Frame::new()
        .fill(palette.panel.lerp_to_gamma(tone, 0.07))
        .stroke(Stroke::new(1.0, palette.panel.lerp_to_gamma(tone, 0.3)))
        .corner_radius(RADIUS_CONTROL)
        .inner_margin(Margin::symmetric(12, 9))
}

/// Encadré teinté : une icône et un texte, jamais la couleur seule. `live` : lu dès qu'il apparaît.
fn callout(ui: &mut Ui, icon: Icon, tone: Color32, text: &str, live: bool) {
    let palette = Palette::of(ui.ctx());
    tinted_frame(palette, tone).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let (rect, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
            icon.paint(ui.painter(), rect, tone);
            let response = ui.add(Label::new(RichText::new(text).color(palette.text)).wrap());
            if live {
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_live(egui::accesskit::Live::Assertive);
                });
            }
        });
    });
}

/// Message qui demande attention : une erreur ou un risque.
pub fn alert(ui: &mut Ui, text: &str) {
    let tone = Palette::of(ui.ctx()).error;
    callout(ui, Icon::Warning, tone, text, true);
}

/// Ce qui empêche d'avancer, sans être une erreur.
pub fn caution(ui: &mut Ui, text: &str) {
    let tone = Palette::of(ui.ctx()).warning;
    callout(ui, Icon::Warning, tone, text, false);
}

/// Cadre d'un champ de saisie : fond un ton sous le panneau, contour lisible, et au focus un
/// contour bleu entouré d'un halo qui s'allume en douceur. Même place dans tous les états : le
/// texte ne bouge pas quand le contour s'épaissit.
pub fn field_frame(ui: &Ui, id: Id, margin: Margin) -> Frame {
    let palette = Palette::of(ui.ctx());
    let focused = ui.memory(|m| m.has_focus(id));
    let hovered = ui.is_enabled() && ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let glow = motion::toggle_progress(ui.ctx(), id.with("glow"), focused, QUICK_DURATION);
    let (fill, stroke) = if focused {
        (
            palette.card_background,
            Stroke::new(2.0, palette.project_type),
        )
    } else if hovered {
        (palette.field, Stroke::new(1.0, palette.secondary_text))
    } else {
        (palette.field, Stroke::new(1.0, palette.control_outline))
    };
    let halo = Shadow {
        offset: [0, 0],
        blur: 0,
        spread: (4.0 * glow).round() as u8,
        color: palette.project_type.gamma_multiply(0.2 * glow),
    };
    Frame::new()
        .fill(fill)
        .corner_radius(RADIUS_CONTROL)
        .inner_margin(margin)
        .shadow(halo)
        .apply_stroke_and_expansion_without_layout_shift(stroke, 0.0)
}

/// Marges des champs d'une ligne.
pub fn field_margin() -> Margin {
    Margin::symmetric(10, 7)
}

/// Champ de saisie d'une fenêtre, sur une ligne, au cadre commun.
pub fn text_input(ui: &mut Ui, id: Id, edit: egui::TextEdit<'_>) -> Response {
    let frame = field_frame(ui, id, field_margin());
    ui.add(edit.id(id).frame(frame).desired_width(f32::INFINITY))
}

/// Champ de recherche au-dessus d'une liste, avec sa loupe. Les flèches n'y déplacent pas le focus :
/// elles sont à la liste.
pub fn search_field(ui: &mut Ui, id: Id, query: &mut String, hint: &str, name: &str) -> Response {
    // Place à gauche pour la loupe, peinte par-dessus le cadre.
    let margin = Margin {
        left: 38,
        right: 12,
        top: 9,
        bottom: 9,
    };
    let edit = egui::TextEdit::singleline(query)
        .id(id)
        .hint_text(hint)
        .desired_width(f32::INFINITY)
        .font(FontId::proportional(15.0))
        .frame(field_frame(ui, id, margin))
        .event_filter(EventFilter {
            vertical_arrows: true,
            horizontal_arrows: true,
            ..Default::default()
        });
    let field = ui.add(edit).accessible_name(name);
    let center = field.rect.left_center() + vec2(20.0, 0.0);
    let lens = Rect::from_center_size(center, vec2(16.0, 16.0));
    let color = Palette::of(ui.ctx()).secondary_text;
    Icon::Search.paint(ui.painter(), lens, color);
    field
}

/// Place d'une case ou d'un rond à cocher et de son libellé, sur plusieurs lignes au besoin. Renvoie
/// aussi le carré de la marque, centré sur la première ligne, et le libellé à peindre.
fn allocate_marked_label(ui: &mut Ui, text: &str) -> (Response, Rect, Arc<Galley>) {
    let font = TextStyle::Body.resolve(ui.style());
    let room = (ui.available_width() - MARK - MARK_GAP).max(40.0);
    let label = WidgetText::from(text).into_galley(ui, Some(TextWrapMode::Wrap), room, font);
    let height = label.size().y.max(MARK).max(24.0);
    let size = vec2(MARK + MARK_GAP + label.size().x, height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let first_line = label.rows.first().map_or(MARK, |row| row.height());
    let top = rect.top() + (first_line - MARK).max(0.0) / 2.0;
    let mark = Rect::from_min_size(pos2(rect.left(), top), vec2(MARK, MARK));
    (response, mark, label)
}

/// Fond et contour d'une marque, d'autant plus colorés que `on` approche de 1.
fn mark_colors(palette: &Palette, response: &Response, on: f32) -> (Color32, Stroke) {
    let border = if response.hovered() {
        palette.secondary_text
    } else {
        palette.control_outline
    };
    let border = border.lerp_to_gamma(palette.accent, on);
    let fill = palette.field.lerp_to_gamma(palette.accent, on);
    (fill, Stroke::new(1.5, border))
}

fn paint_mark_label(ui: &Ui, response: &Response, mark: Rect, label: Arc<Galley>) {
    let at = pos2(mark.right() + MARK_GAP, response.rect.top());
    let ink = Palette::of(ui.ctx()).text;
    ui.painter().galley(at, label, ink);
}

/// Case à cocher : un carré arrondi qui se remplit d'accent, et une coche qui se trace.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, text: &str) -> Response {
    let (mut response, square, label) = allocate_marked_label(ui, text);
    if response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    let (enabled, value) = (ui.is_enabled(), *checked);
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, value, text));
    if !ui.is_rect_visible(response.rect) {
        return response;
    }
    let palette = Palette::of(ui.ctx());
    let on = motion::toggle_progress(ui.ctx(), response.id.with("check"), value, QUICK_DURATION);
    let (fill, stroke) = mark_colors(palette, &response, on);
    let painter = ui.painter();
    painter.rect(square, 6, fill, stroke, StrokeKind::Inside);
    if on > 0.0 {
        // La coche se trace de gauche à droite.
        let at = |x: f32, y: f32| square.min + vec2(x, y) * (MARK / 16.0);
        let points = [at(4.0, 8.4), at(6.9, 11.2), at(12.2, 5.2)];
        let first = points[0].distance(points[1]);
        let total = first + points[1].distance(points[2]);
        let drawn = total * on;
        let mut line = vec![points[0]];
        if drawn <= first {
            line.push(points[0].lerp(points[1], drawn / first));
        } else {
            line.push(points[1]);
            let rest = (drawn - first) / (total - first);
            line.push(points[1].lerp(points[2], rest));
        }
        painter.line(line, Stroke::new(2.0, palette.on_accent));
    }
    if response.has_focus() {
        focus_ring(ui, square, 6);
    }
    paint_mark_label(ui, &response, square, label);
    response
}

/// Rond à choisir parmi plusieurs.
pub fn radio(ui: &mut Ui, selected: bool, text: &str) -> Response {
    let (response, square, label) = allocate_marked_label(ui, text);
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, selected, text));
    if !ui.is_rect_visible(response.rect) {
        return response;
    }
    let palette = Palette::of(ui.ctx());
    let on = motion::toggle_progress(ui.ctx(), response.id.with("on"), selected, QUICK_DURATION);
    let (fill, stroke) = mark_colors(palette, &response, on);
    let (painter, center) = (ui.painter(), square.center());
    painter.circle(center, MARK / 2.0 - 0.75, fill, stroke);
    if on > 0.0 {
        painter.circle_filled(center, 3.5 * theme::motion::spring(on), palette.on_accent);
    }
    if response.has_focus() {
        focus_ring(ui, square, 9);
    }
    paint_mark_label(ui, &response, square, label);
    response
}

/// Choix exclusif en pastille segmentée : le segment choisi est une carte blanche qui glisse
/// d'un choix à l'autre. Chaque segment est un bouton radio pour les lecteurs d'écran.
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: Id,
    value: &mut T,
    options: &[(T, &str)],
) -> (bool, Response) {
    let palette = Palette::of(ui.ctx());
    let font = FontId::new(13.5, theme::medium_font());
    // Un nom très long est coupé : les autres options restent visibles.
    let galleys: Vec<_> = options
        .iter()
        .map(|(_, text)| elided_line(ui, *text, 220.0, font.clone()))
        .collect();
    let pad = 3.0;
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 24.0).collect();
    let height = CONTROL_HEIGHT;
    let total = widths.iter().sum::<f32>() + 2.0 * pad;
    let (track, _) = ui.allocate_exact_size(vec2(total, height), Sense::hover());
    ui.painter()
        .rect_filled(track, RADIUS_CONTROL, palette.canvas_background);

    let mut x = track.left() + pad;
    let mut rects = Vec::with_capacity(options.len());
    for width in &widths {
        rects.push(Rect::from_min_size(
            pos2(x, track.top() + pad),
            vec2(*width, height - 2.0 * pad),
        ));
        x += width;
    }
    let chosen = options.iter().position(|(v, _)| v == value).unwrap_or(0);
    // Le fond du choix glisse jusqu'à sa nouvelle place.
    let duration = if motion::are_animations_enabled(ui.ctx()) {
        QUICK_DURATION * 1.6
    } else {
        0.0
    };
    let left = ui
        .ctx()
        .animate_value_with_time(id.with("slide"), rects[chosen].left(), duration);
    let slide = Rect::from_min_size(pos2(left, rects[chosen].top()), rects[chosen].size());
    let card = CornerRadius::same(RADIUS_CONTROL - 2);
    ui.painter()
        .add(palette.soft_shadow(0.3).as_shape(slide, card));
    ui.painter()
        .rect_filled(slide, card, palette.card_background);

    let mut changed = false;
    let enabled = ui.is_enabled();
    let mut shown = None;
    for (index, ((option, text), galley)) in options.iter().zip(galleys).enumerate() {
        let rect = rects[index];
        let response = ui.interact(rect, id.with(index), Sense::click());
        let selected = index == chosen;
        if selected {
            shown = Some(response.clone());
        }
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, selected, *text));
        if response.clicked() && !selected {
            *value = *option;
            changed = true;
        }
        let color = if selected || response.hovered() {
            palette.text
        } else {
            palette.secondary_text
        };
        if response.has_focus() {
            focus_ring_inside(ui, rect, RADIUS_CONTROL - 2);
        }
        let at = rect.center() - galley.size() / 2.0;
        ui.painter().galley(at, galley, color);
    }
    // Sans option, la piste seule répond.
    let response = shown.unwrap_or_else(|| ui.interact(track, id, Sense::hover()));
    (changed, response)
}

/// Logo et nom de l'application. `side` : côté du logo.
pub fn show_brand(ui: &mut Ui, side: f32, wordmark: bool) -> Response {
    let palette = Palette::of(ui.ctx());
    let font = FontId::new((side * 0.58).round(), theme::semibold_font());
    let word = wordmark.then(|| {
        ui.painter()
            .layout_no_wrap("ArchiBald".to_owned(), font, palette.text)
    });
    let gap = (side * 0.34).round();
    let width = side + word.as_ref().map_or(0.0, |w| gap + w.size().x);
    let (rect, response) = ui.allocate_exact_size(vec2(width, side), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, "ArchiBald"));
    let mark = Rect::from_min_size(rect.min, vec2(side, side));
    crate::icons::paint_mark(ui.painter(), mark, palette);
    if let Some(word) = word {
        let at = pos2(mark.right() + gap, rect.center().y - word.size().y / 2.0);
        ui.painter().galley(at, word, palette.text);
    }
    response
}

/// Genre d'un élément, au-dessus de son nom : une petite tuile teintée d'accent et un mot.
pub fn eyebrow(ui: &mut Ui, icon: Icon, text: &str, palette: &Palette) {
    ui.spacing_mut().item_spacing.x = 8.0;
    let (tile, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
    ui.painter().rect_filled(tile, 7, palette.selection_halo());
    icon.paint(ui.painter(), tile.shrink(5.0), palette.text);
    let text = RichText::new(text)
        .font(FontId::new(12.5, theme::semibold_font()))
        .color(palette.secondary_text);
    ui.add(Label::new(text).truncate());
}

/// Chevron qui pivote d'un quart de tour quand la ligne se déplie.
pub fn disclosure(ui: &mut Ui, open: bool, name: &str) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(CONTROL_HEIGHT - 6.0, CONTROL_HEIGHT), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let ctx = ui.ctx().clone();
    let palette = Palette::of(&ctx);
    let hover = row_background(ui, &response, rect, 8, 0.0);
    let turn = motion::toggle_progress(&ctx, response.id.with("turn"), open, QUICK_DURATION * 1.4);
    let center = rect.center();
    let angle = turn * std::f32::consts::FRAC_PI_2;
    let rot = egui::emath::Rot2::from_angle(angle);
    let points = [(-2.0, -4.5), (2.5, 0.0), (-2.0, 4.5)].map(|(x, y)| center + rot * vec2(x, y));
    let color = palette.secondary_text.lerp_to_gamma(palette.text, hover);
    ui.painter().line(points.to_vec(), Stroke::new(1.6, color));
    response.on_hover_text(name)
}

/// Lien vers un autre élément : une tuile d'icône teintée, puis son nom. Prend toute la largeur.
pub fn tile_button(ui: &mut Ui, icon: Icon, text: &str, detail: Option<&str>) -> Response {
    let palette = Palette::of(ui.ctx());
    let height = if detail.is_some() { 44.0 } else { 36.0 };
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let hover = motion::hover_progress(&response);
    let pressed = response.is_pointer_button_down_on();
    let scale = motion::press_scale(ui.ctx(), response.id, pressed);
    let shrink = 1.0 - (1.0 - scale) * 0.5;
    if response.has_focus() {
        focus_ring_inside(ui, rect, RADIUS_CONTROL);
    }
    let mut elided = false;
    motion::paint_transformed(ui, motion::scaled_about(rect.center(), shrink), |ui| {
        if hover > 0.0 {
            ui.painter().rect_filled(
                rect,
                RADIUS_CONTROL,
                palette.alternate_card_background.gamma_multiply(hover),
            );
        }
        let tile = Rect::from_min_size(
            pos2(rect.left() + 5.0, rect.center().y - 13.0),
            vec2(26.0, 26.0),
        );
        ui.painter().rect_filled(tile, 8, palette.selection_halo());
        icon.paint(ui.painter(), tile.shrink(6.0), palette.text);
        let left = tile.right() + 10.0;
        let room = (rect.right() - left - 8.0).max(16.0);
        let name = elided_line(ui, text, room, FontId::new(14.0, theme::semibold_font()));
        elided = name.elided;
        let name_top = match detail {
            Some(detail) => {
                let detail = elided_line(ui, detail, room, TextStyle::Small);
                let top = rect.center().y - (name.size().y + detail.size().y) / 2.0;
                let below = pos2(left, top + name.size().y);
                ui.painter().galley(below, detail, palette.secondary_text);
                top
            }
            None => rect.center().y - name.size().y / 2.0,
        };
        ui.painter()
            .galley(pos2(left, name_top), name, palette.text);
    });
    tooltip_if(response, elided, text)
}

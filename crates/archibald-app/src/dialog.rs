//! Fenêtres modales : même cadre partout, focus gardé à l'intérieur, Échap ferme.

use crate::{icons::Icon, widgets};
use archibald_canvas::theme::Palette;
use egui::{Context, Frame, Id, Layout, Margin, Modal, ScrollArea, Stroke, Ui, vec2};

/// Vrai à la première image d'une fenêtre : le moment de donner le focus à son premier champ.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct JustOpened(pub bool);

/// Affiche la fenêtre ; renvoie le résultat du contenu, et vrai si elle doit se fermer.
pub fn show<R>(
    ctx: &Context,
    salt: &str,
    title: &str,
    close_name: &str,
    width: f32,
    content: impl FnOnce(&mut Ui, JustOpened) -> R,
) -> (R, bool) {
    let palette = Palette::of(ctx);
    let id = Id::unique(("dialog", salt));
    let pass = ctx.cumulative_pass_nr();
    let last = ctx.data_mut(|d| {
        let last = d.get_temp::<u64>(id);
        d.insert_temp(id, pass);
        last
    });
    let just_opened = JustOpened(last.is_none_or(|last| last + 2 < pass));

    let room = ctx.content_rect().size() - vec2(32.0, 32.0);
    let frame = Frame::new()
        .fill(palette.panel)
        .stroke(Stroke::new(1.0, palette.ink))
        .shadow(ctx.global_style().visuals.window_shadow)
        .inner_margin(Margin::ZERO);
    let response = Modal::new(id)
        .frame(frame)
        .backdrop_color(palette.table.gamma_multiply(0.72))
        .show(ctx, |ui| {
            ui.set_width(width.min(room.x));
            ui.set_max_height(room.y);
            let mut close = false;
            Frame::new()
                .inner_margin(Margin {
                    left: 20,
                    right: 10,
                    top: 10,
                    bottom: 8,
                })
                .show(ui, |ui| {
                    widgets::row(
                        ui,
                        &mut close,
                        widgets::CONTROL,
                        |_, ui| widgets::heading(ui, title),
                        |close, ui| {
                            *close = widgets::icon_button(ui, Icon::Close, close_name).clicked();
                        },
                    );
                });
            widgets::rule(ui);
            let body = Frame::new().inner_margin(Margin::symmetric(20, 16));
            let inner = body
                .show(ui, |ui| {
                    // En petite fenêtre ou à 200 %, le contenu défile au lieu de déborder.
                    ScrollArea::vertical()
                        .max_height((room.y - 90.0).max(120.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| content(ui, just_opened))
                        .inner
                })
                .inner;
            (inner, close)
        });
    ctx.accesskit_node_builder(response.response.id, |node| {
        node.set_role(egui::accesskit::Role::Dialog);
        node.set_label(title);
        node.set_modal();
    });
    // egui place la fenêtre d'après sa taille précédente. Quand son contenu vient de changer, elle
    // serait décalée le temps d'une image, et un clic pourrait tomber à côté et la fermer.
    let offset = response.response.rect.center() - ctx.content_rect().center();
    if offset.length() > 2.0 {
        ctx.request_discard("dialog resized");
    }
    let close = response.inner.1 || response.should_close();
    (response.inner.0, close)
}

/// Rangée de boutons au bas d'une fenêtre, alignée à droite : l'action principale est la première
/// ajoutée, donc la plus à droite.
pub fn buttons<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(14.0);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), widgets::CONTROL),
        Layout::right_to_left(egui::Align::Center),
        content,
    )
    .inner
}

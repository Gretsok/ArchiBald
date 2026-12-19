//! La fenêtre « Versions d'ArchiBald » et la ligne discrète qui annonce une nouvelle version.
//! Elles ne font que montrer l'état d'[`Updates`] et émettre des actions.

use crate::{
    action::Action,
    dialog,
    versions::{CURRENT, Outcome, Updates},
    widgets::{self, Look},
};
use archibald_i18n::Lang;
use archibald_versions::Version;
use egui::{Context, Label, Ui};

/// La fenêtre des versions. Rend vrai une fois fermée.
pub fn show(ctx: &Context, updates: &Updates, lang: Lang, out: &mut Vec<Action>) -> bool {
    let title = lang.tr("versions.title");
    let close = lang.tr("app.close");
    let ((), closed) = dialog::show(ctx, "versions", title, close, 520.0, |ui, _| {
        content(ui, updates, lang, out);
    });
    closed
}

fn content(ui: &mut Ui, updates: &Updates, lang: Lang, out: &mut Vec<Action>) {
    if !updates.loaded {
        widgets::busy(ui, lang.tr("versions.loading"));
        return;
    }
    let busy = updates.busy.is_some();
    let mut check = updates.settings.check_updates;
    if widgets::checkbox(ui, &mut check, lang.tr("versions.check_daily")).changed() {
        out.push(Action::SetCheckUpdates(check));
    }
    let mut newest = updates.settings.default.is_none();
    if widgets::checkbox(ui, &mut newest, lang.tr("versions.newest_default")).changed() {
        out.push(Action::SetDefaultVersion((!newest).then(current).flatten()));
    }

    widgets::section(ui, lang.tr("versions.installed"));
    let mut installed: Vec<&Version> = updates.installed.iter().map(|i| &i.version).collect();
    installed.sort_by(|a, b| b.cmp(a));
    if installed.is_empty() {
        widgets::hint(ui, lang.tr("versions.none_installed"));
    }
    let newest_installed = installed.first().copied();
    for version in installed {
        let text = version.to_string();
        let default = match &updates.settings.default {
            Some(default) => default == version,
            None => Some(version) == newest_installed,
        };
        row(
            ui,
            |ui| {
                ui.label(&text);
                if text == CURRENT {
                    ui.label(widgets::small(ui, lang.tr("versions.this_one")));
                }
                if default {
                    ui.label(widgets::small(ui, lang.tr("versions.is_default")));
                }
            },
            |ui| {
                ui.add_enabled_ui(!busy && text != CURRENT, |ui| {
                    let label = lang.tr_with("versions.uninstall", &[("version", &text)]);
                    if widgets::button(ui, Look::Quiet, None, &label).clicked() {
                        out.push(Action::UninstallVersion(version.clone()));
                    }
                });
                if !default {
                    let label = lang.tr_with("versions.make_default", &[("version", &text)]);
                    if widgets::button(ui, Look::Outline, None, &label).clicked() {
                        out.push(Action::SetDefaultVersion(Some(version.clone())));
                    }
                }
            },
        );
    }

    widgets::section(ui, lang.tr("versions.published"));
    match &updates.published {
        None if updates.fetching => widgets::busy(ui, lang.tr("versions.fetching")),
        None => {
            if widgets::button(ui, Look::Outline, None, lang.tr("versions.fetch")).clicked() {
                out.push(Action::FetchVersions);
            }
        }
        Some(_) => {
            let installable = updates.installable();
            if installable.is_empty() {
                widgets::hint(ui, lang.tr("versions.up_to_date"));
            }
            for release in installable {
                let text = release.version.to_string();
                row(
                    ui,
                    |ui| {
                        ui.label(&text);
                        if !release.is_stable() {
                            ui.label(widgets::small(ui, lang.tr("versions.prerelease")));
                        }
                        if !release.page.is_empty() {
                            let notes = lang.tr_with("versions.notes", &[("version", &text)]);
                            ui.hyperlink_to(notes, &release.page);
                        }
                    },
                    |ui| {
                        ui.add_enabled_ui(!busy, |ui| {
                            let label = lang.tr_with("versions.install", &[("version", &text)]);
                            if widgets::button(ui, Look::Outline, None, &label).clicked() {
                                out.push(Action::InstallVersion(release.version.clone()));
                            }
                        });
                    },
                );
            }
        }
    }

    ui.add_space(12.0);
    status(ui, updates, lang);
    widgets::hint(ui, lang.tr("versions.help"));
}

/// Une ligne : à gauche le numéro et ses marques, à droite les boutons.
fn row(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), widgets::CONTROL + 6.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            left(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
        },
    );
}

/// Ce qui se passe, ou vient de se passer : installation en cours, faite, ou échouée.
pub fn status(ui: &mut Ui, updates: &Updates, lang: Lang) {
    if let Some(version) = &updates.busy {
        let text = lang.tr_with("versions.working", &[("version", &version.to_string())]);
        widgets::busy(ui, &text);
        return;
    }
    match &updates.outcome {
        Some(Outcome::Installed(version)) => {
            let text = lang.tr_with(
                "versions.installed_done",
                &[("version", &version.to_string())],
            );
            ui.add(Label::new(text).wrap());
        }
        Some(Outcome::Uninstalled(version)) => {
            let text = lang.tr_with(
                "versions.uninstalled_done",
                &[("version", &version.to_string())],
            );
            ui.add(Label::new(text).wrap());
        }
        Some(Outcome::Failed(error)) => widgets::alert(ui, &error.describe(lang)),
        None => {}
    }
}

/// La ligne du pied de l'accueil : une nouvelle version, son installation, ou rien.
pub fn footer_line(ui: &mut Ui, updates: &Updates, lang: Lang, out: &mut Vec<Action>) {
    let shown = updates.busy.is_some()
        || updates.offer.is_some()
        || matches!(
            updates.outcome,
            Some(Outcome::Installed(_) | Outcome::Failed(_))
        );
    if shown {
        // Distinct du numéro de la version qui tourne, juste à sa gauche.
        ui.separator();
    }
    if let Some(version) = &updates.busy {
        let text = lang.tr_with("versions.working", &[("version", &version.to_string())]);
        ui.label(widgets::small(ui, text));
        return;
    }
    if let Some(offer) = &updates.offer {
        let version = offer.version.to_string();
        let text = lang.tr_with("versions.available", &[("version", &version)]);
        ui.label(widgets::small(ui, text));
        let install = lang.tr_with("versions.install", &[("version", &version)]);
        if widgets::button(ui, Look::Outline, None, &install).clicked() {
            out.push(Action::InstallVersion(offer.version.clone()));
        }
        if widgets::button(ui, Look::Quiet, None, lang.tr("versions.later")).clicked() {
            out.push(Action::DismissUpdate);
        }
        return;
    }
    match &updates.outcome {
        Some(Outcome::Installed(version)) => {
            let text = lang.tr_with(
                "versions.installed_done",
                &[("version", &version.to_string())],
            );
            ui.label(widgets::small(ui, text));
        }
        Some(Outcome::Failed(error)) => {
            let text = lang.tr_with("versions.failed", &[("reason", &error.describe(lang))]);
            ui.label(widgets::small(ui, text));
        }
        _ => {}
    }
}

fn current() -> Option<Version> {
    Version::parse(CURRENT).ok()
}

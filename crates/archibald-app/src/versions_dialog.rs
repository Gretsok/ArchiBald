//! La fenêtre « Versions d'ArchiBald » et la ligne discrète qui annonce une nouvelle version.
//! Elles ne font que montrer l'état d'[`VersionManager`] et émettre des actions.

use crate::{
    action::Action,
    dialog,
    versions::{CURRENT_VERSION, VersionManager, VersionOutcome},
    widgets::{self, ButtonStyle},
};
use archibald_i18n::Lang;
use archibald_versions::Version;
use egui::{Context, Label, Ui};

/// La fenêtre des versions. Rend vrai une fois fermée.
pub fn show_versions_dialog(
    ctx: &Context,
    updates: &VersionManager,
    lang: Lang,
    out: &mut Vec<Action>,
) -> bool {
    let title = lang.tr("versions.title");
    let close = lang.tr("app.close");
    let ((), closed) = dialog::show_dialog(ctx, "versions", title, close, 520.0, |ui, _| {
        show_content(ui, updates, lang, out);
    });
    closed
}

fn show_content(ui: &mut Ui, updates: &VersionManager, lang: Lang, out: &mut Vec<Action>) {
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
        out.push(Action::SetDefaultVersion(
            (!newest).then(current_version).flatten(),
        ));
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
        version_row(
            ui,
            |ui| {
                ui.label(&text);
                if text == CURRENT_VERSION {
                    ui.label(widgets::small_text(ui, lang.tr("versions.this_one")));
                }
                if default {
                    ui.label(widgets::small_text(ui, lang.tr("versions.is_default")));
                }
            },
            |ui| {
                ui.add_enabled_ui(!busy && text != CURRENT_VERSION, |ui| {
                    let label = lang.tr_with("versions.uninstall", &[("version", &text)]);
                    if widgets::button(ui, ButtonStyle::Quiet, None, &label).clicked() {
                        out.push(Action::UninstallVersion(version.clone()));
                    }
                });
                if !default {
                    let label = lang.tr_with("versions.make_default", &[("version", &text)]);
                    if widgets::button(ui, ButtonStyle::Outline, None, &label).clicked() {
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
            if widgets::button(ui, ButtonStyle::Outline, None, lang.tr("versions.fetch")).clicked()
            {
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
                version_row(
                    ui,
                    |ui| {
                        ui.label(&text);
                        if !release.is_stable() {
                            ui.label(widgets::small_text(ui, lang.tr("versions.prerelease")));
                        }
                        if !release.page.is_empty() {
                            let notes = lang.tr_with("versions.notes", &[("version", &text)]);
                            ui.hyperlink_to(notes, &release.page);
                        }
                    },
                    |ui| {
                        ui.add_enabled_ui(!busy, |ui| {
                            let label = lang.tr_with("versions.install", &[("version", &text)]);
                            if widgets::button(ui, ButtonStyle::Outline, None, &label).clicked() {
                                out.push(Action::InstallVersion(release.version.clone()));
                            }
                        });
                    },
                );
            }
        }
    }

    ui.add_space(12.0);
    show_status(ui, updates, lang);
    widgets::hint(ui, lang.tr("versions.help"));
}

/// Une ligne : à gauche le numéro et ses marques, à droite les boutons.
fn version_row(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), widgets::CONTROL_HEIGHT + 6.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            left(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
        },
    );
}

/// Ce qui se passe, ou vient de se passer : installation en cours, faite, ou échouée.
fn show_status(ui: &mut Ui, updates: &VersionManager, lang: Lang) {
    if let Some(version) = &updates.busy {
        widgets::busy(ui, &version_text(lang, "versions.working", version));
        return;
    }
    let text = match &updates.outcome {
        Some(VersionOutcome::Installed(version)) => {
            version_text(lang, "versions.installed_done", version)
        }
        Some(VersionOutcome::Uninstalled(version)) => {
            version_text(lang, "versions.uninstalled_done", version)
        }
        Some(VersionOutcome::Failed(error)) => {
            widgets::alert(ui, &error.describe(lang));
            return;
        }
        None => return,
    };
    ui.add(Label::new(text).wrap());
}

fn version_text(lang: Lang, key: &'static str, version: &Version) -> String {
    lang.tr_with(key, &[("version", &version.to_string())])
}

/// La ligne du pied de l'accueil : une nouvelle version, son installation, ou rien.
pub fn show_update_line(ui: &mut Ui, updates: &VersionManager, lang: Lang, out: &mut Vec<Action>) {
    let shown = updates.busy.is_some()
        || updates.offer.is_some()
        || matches!(
            updates.outcome,
            Some(VersionOutcome::Installed(_) | VersionOutcome::Failed(_))
        );
    if shown {
        // Distinct du numéro de la version qui tourne, juste à sa gauche.
        ui.separator();
    }
    if let Some(version) = &updates.busy {
        let text = version_text(lang, "versions.working", version);
        ui.label(widgets::small_text(ui, text));
        return;
    }
    if let Some(offer) = &updates.offer {
        let text = version_text(lang, "versions.available", &offer.version);
        ui.label(widgets::small_text(ui, text));
        let install = version_text(lang, "versions.install", &offer.version);
        if widgets::button(ui, ButtonStyle::Outline, None, &install).clicked() {
            out.push(Action::InstallVersion(offer.version.clone()));
        }
        if widgets::button(ui, ButtonStyle::Quiet, None, lang.tr("versions.later")).clicked() {
            out.push(Action::DismissUpdate);
        }
        return;
    }
    match &updates.outcome {
        Some(VersionOutcome::Installed(version)) => {
            let text = version_text(lang, "versions.installed_done", version);
            ui.label(widgets::small_text(ui, text));
        }
        Some(VersionOutcome::Failed(error)) => {
            let text = lang.tr_with("versions.failed", &[("reason", &error.describe(lang))]);
            ui.label(widgets::small_text(ui, text));
        }
        _ => {}
    }
}

fn current_version() -> Option<Version> {
    Version::parse(CURRENT_VERSION).ok()
}

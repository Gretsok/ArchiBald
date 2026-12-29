//! Au lancement qui suit un plantage : le dire, montrer le journal, proposer de le signaler.

use crate::{
    action::Action,
    dialog, files,
    journal::Crash,
    widgets::{self, ButtonStyle},
};
use archibald_i18n::Lang;
use egui::Context;

const REPORT_PAGE: &str = "https://github.com/Gretsok/ArchiBald/issues/new";

pub fn show_crash_dialog(ctx: &Context, lang: Lang, crash: &Crash, out: &mut Vec<Action>) {
    let title = lang.tr("crash.title");
    let close = lang.tr("app.close");
    let ((), closed) = dialog::show_dialog(ctx, "crash", title, close, 480.0, |ui, opened| {
        ui.label(lang.tr_with("crash.text", &[("version", &crash.version)]));
        widgets::hint(ui, lang.tr("crash.report_hint"));
        dialog::button_row(ui, |ui| {
            let keep_on = lang.tr("crash.continue");
            let keep_on = widgets::button(ui, ButtonStyle::Accent, None, keep_on);
            if opened.0 {
                keep_on.request_focus();
            }
            if keep_on.clicked() {
                out.push(Action::CloseCrashNotice);
            }
            let report = lang.tr("crash.report");
            if widgets::button(ui, ButtonStyle::Outline, None, report).clicked() {
                ui.ctx()
                    .open_url(egui::OpenUrl::new_tab(report_url(lang, crash)));
            }
            let journal = lang.tr("crash.open_journal");
            if widgets::button(ui, ButtonStyle::Outline, None, journal).clicked() {
                out.push(Action::ShowCrashJournal);
            }
        });
    });
    if closed {
        out.push(Action::CloseCrashNotice);
    }
}

/// La page GitHub déjà remplie. Rien n'y part de soi-même : l'utilisateur relit et envoie. Ni le
/// message du plantage ni le journal, qui pourraient citer le projet.
fn report_url(lang: Lang, crash: &Crash) -> String {
    let args = [
        ("version", crash.version.as_str()),
        ("place", crash.place.as_str()),
        ("system", std::env::consts::OS),
    ];
    let title = lang.tr_with("crash.report_title", &args);
    let body = lang.tr_with("crash.report_body", &args);
    let [title, body] = [title, body].map(|text| files::percent_encoded(&text));
    format!("{REPORT_PAGE}?title={title}&body={body}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_says_where_and_nothing_of_the_project() {
        let crash = Crash {
            journal: "C:/Users/Ana/journaux/archibald-1.log".into(),
            version: "0.5.0".into(),
            place: "crates/archibald-canvas/src/scene.rs:12:9".into(),
        };
        for lang in Lang::ALL {
            let url = report_url(lang, &crash);
            assert!(url.starts_with("https://github.com/Gretsok/ArchiBald/issues/new?title="));
            assert!(
                url.contains("scene.rs:12:9") && url.contains("0.5.0"),
                "{url}"
            );
            assert!(
                !url.contains("Ana") && !url.contains([' ', '\n', '#']),
                "{url}"
            );
            assert_eq!(url.matches('&').count(), 1, "{url}");
        }
    }
}

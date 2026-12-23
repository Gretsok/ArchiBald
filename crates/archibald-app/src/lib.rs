//! Application de bureau ArchiBald.
//!
//! L'affichage lit l'état et émet des [`action::Action`] ; [`app::ArchiBald`] les traite après
//! chaque image. La base appartient à un fil dédié ([`session::worker`]).

pub mod action;
mod ai_dialog;
pub mod ai_link;
pub mod app;
mod background;
pub mod boundary;
mod dialog;
pub mod diff;
pub mod draft;
mod export_dialog;
pub mod files;
mod history;
pub mod icons;
mod inspector;
pub mod kinds;

mod motion;
mod notices;
mod picker;
pub mod rank;
mod reference_target;
mod references_dialog;
pub mod replay;
mod replay_bar;
pub mod review;
mod review_dialog;
pub mod screens;
pub mod search;
pub mod session;
pub mod settings;
mod shortcuts;
mod sound_question;
pub mod sounds;
mod status_bar;
mod text_field;
mod time_text;
mod top_bar;
mod type_field;
pub mod types;
pub mod versions;
mod versions_dialog;
mod widgets;

use app::{ArchiBald, Services};
use archibald_store::{Location, PASSWORD_VARIABLE};
use settings::Settings;
use std::ffi::OsString;

/// Le projet que désigne l'argument de l'application : un fichier, ou l'adresse d'une base, dont le
/// mot de passe vient de l'environnement. `None` si l'adresse est illisible : on ouvre l'accueil.
fn project_of_argument(argument: OsString, password: Option<&str>) -> Option<Location> {
    match argument.to_str() {
        Some(text) => Location::from_argument(text, password)
            // Le message ne répète jamais l'adresse, qui peut contenir un mot de passe.
            .inspect_err(|e| eprintln!("archibald: {e}"))
            .ok(),
        None => Some(Location::Sqlite(argument.into())),
    }
}

/// Ouvre la fenêtre, éventuellement sur un projet, et rend la main à sa fermeture.
pub fn run(project: Option<OsString>) -> eframe::Result {
    let password = std::env::var(PASSWORD_VARIABLE).ok();
    let project = project.and_then(|p| project_of_argument(p, password.as_deref()));
    let services = Services::default();
    let settings = services.settings_path.as_deref().map(Settings::load);
    let [width, height] = settings.and_then(|s| s.window).unwrap_or([1280.0, 800.0]);
    let viewport = egui::ViewportBuilder::default()
        .with_title("ArchiBald")
        .with_app_id("archibald")
        .with_icon(icons::window_icon())
        .with_inner_size([width, height])
        .with_min_inner_size([640.0, 420.0]);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "archibald",
        options,
        Box::new(move |cc| Ok(Box::new(ArchiBald::new(&cc.egui_ctx, services, project)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_argument_is_a_file_or_a_database() {
        let read = |text: &str| project_of_argument(text.into(), Some("secret"));
        assert_eq!(
            read("Été 1.archibald"),
            Some(Location::Sqlite("Été 1.archibald".into()))
        );
        let Some(Location::Postgres(remote)) = read("postgres://ana@localhost/boutique") else {
            panic!("a database was expected");
        };
        assert_eq!(remote.password, "secret");
        assert_eq!(read("postgres://ana@localhost"), None);
    }
}

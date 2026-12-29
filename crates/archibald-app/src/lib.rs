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
mod crash_dialog;
mod dialog;
pub mod diff;
pub mod draft;
mod elements;
mod export_dialog;
pub mod files;
pub mod graphics;
mod history;
pub mod icons;
mod inspector;
pub mod journal;
pub mod kinds;
mod marked_text;
pub mod models;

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
use graphics::Engine;
use journal::{Crash, Journal};
use settings::Settings;
use std::{cell::Cell, ffi::OsString, path::Path, rc::Rc};

/// Le projet que désigne l'argument de l'application : un fichier, ou l'adresse d'une base, dont le
/// mot de passe vient de l'environnement. `None` si l'adresse est illisible : on ouvre l'accueil.
fn project_of_argument(argument: OsString, password: Option<&str>) -> Option<Location> {
    let location = match argument.to_str() {
        Some(text) => Location::from_argument(text, password)
            // Le message ne répète jamais l'adresse, qui peut contenir un mot de passe.
            .inspect_err(|e| log::error!("{e}"))
            .ok(),
        None => Some(Location::Sqlite(argument.into())),
    };
    // Gardé dans les projets récents, un chemin relatif ne voudrait plus rien dire la fois d'après.
    location.map(|location| match location {
        Location::Sqlite(path) => Location::Sqlite(std::path::absolute(&path).unwrap_or(path)),
        remote => remote,
    })
}

/// De quoi démarrer l'application, rendu par l'essai qui échoue avant d'avoir ouvert la fenêtre,
/// pour le suivant.
type Start = Rc<Cell<Option<(Services, Option<Location>)>>>;

/// Ouvre la fenêtre, éventuellement sur un projet, et rend la main à sa fermeture.
pub fn run(project: Option<OsString>) -> eframe::Result {
    let journal = start_journal();
    let password = std::env::var(PASSWORD_VARIABLE).ok();
    let project = project.and_then(|p| project_of_argument(p, password.as_deref()));
    let (journal, crash) = journal.map_or((None, None), |(journal, crash)| (Some(journal), crash));
    let services = Services {
        journals: (journal.as_ref())
            .and_then(|j| j.path().parent())
            .map(Path::to_owned),
        crash,
        ..Services::default()
    };
    let settings = services.settings_path.as_deref().map(Settings::load);
    let settings = settings.unwrap_or_default();
    let lang = settings.lang();
    let size = settings.window.unwrap_or([1280.0, 800.0]);

    let start: Start = Rc::new(Cell::new(Some((services, project))));
    let mut result = open_window(size, Engine::Preferred, &start);
    if let Err(error @ eframe::Error::Wgpu(_)) = &result {
        log::warn!("moteur graphique préféré indisponible : {error}");
        result = open_window(size, Engine::Any, &start);
    }
    if let Err(error) = &result {
        log::error!("la fenêtre ne s'ouvre pas : {error}");
        // Sans console ni fenêtre, l'application disparaîtrait sans un mot.
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("ArchiBald")
            .set_description(lang.tr_with("crash.no_window", &[("reason", &error.to_string())]))
            .show();
    }
    if let Some(journal) = journal {
        journal.close();
    }
    result
}

/// Sans journal, on travaille quand même.
fn start_journal() -> Option<(Journal, Option<Crash>)> {
    let folder = journal::user_folder()?;
    let (journal, crash) = Journal::start(&folder, time_text::now_ms())
        .inspect_err(|e| eprintln!("archibald: {e}"))
        .ok()?;
    journal.install();
    Some((journal, crash))
}

fn open_window([width, height]: [f32; 2], engine: Engine, start: &Start) -> eframe::Result {
    let viewport = egui::ViewportBuilder::default()
        .with_title("ArchiBald")
        .with_app_id("archibald")
        .with_icon(icons::window_icon())
        .with_inner_size([width, height])
        .with_min_inner_size([640.0, 420.0]);
    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let lost_frames = graphics::configure(&mut options.wgpu_options, engine);
    let start = start.clone();
    eframe::run_native(
        "archibald",
        options,
        Box::new(move |cc| {
            graphics::log_card(cc);
            lost_frames.repaint_with(&cc.egui_ctx);
            let (services, project) = start.take().unwrap_or_default();
            Ok(Box::new(ArchiBald::new(&cc.egui_ctx, services, project)))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_argument_is_a_file_or_a_database() {
        let folder = std::env::current_dir().unwrap();
        let read = |text: &str| project_of_argument(text.into(), Some("secret"));
        assert_eq!(
            read("Été 1.archibald"),
            Some(Location::Sqlite(folder.join("Été 1.archibald")))
        );
        let Some(Location::Postgres(remote)) = read("postgres://ana@localhost/boutique") else {
            panic!("a database was expected");
        };
        assert_eq!(remote.password, "secret");
        assert_eq!(read("postgres://ana@localhost"), None);
    }
}

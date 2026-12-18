// Pas de console derrière la fenêtre sous Windows ; en développement, elle montre les paniques.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

/// `archibald [projet.archibald]`
fn main() -> eframe::Result {
    let project = std::env::args_os().nth(1).map(PathBuf::from);
    archibald_app::run(project)
}

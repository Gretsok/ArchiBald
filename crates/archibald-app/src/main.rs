// Pas de console derrière la fenêtre sous Windows ; en développement, elle montre les paniques.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// `archibald [projet.archibald | postgres://utilisateur@hôte/base]`
fn main() -> eframe::Result {
    archibald_app::run(std::env::args_os().nth(1))
}

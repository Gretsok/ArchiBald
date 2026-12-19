//! Le lanceur sans console, copié sous le nom `archibald` : il démarre l'application. Le même
//! programme que `archibald-launcher` ; seul le sous-système Windows change, pour qu'aucune
//! console ne s'ouvre derrière la fenêtre.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    archibald_launcher::main()
}

//! Crée un projet de démonstration complet :
//!
//! ```text
//! cargo run -p archibald-store --example demo -- <fichier.archibald> [--large]
//! ```
//!
//! Sans option, c'est l'architecture d'ArchiBald lui-même, avec historique, transactions et un
//! conflit. Avec `--large`, un projet généré (2 000 systèmes, 5 000 classes) pour mesurer la
//! performance. Un fichier existant n'est jamais écrasé.

mod builder;
mod large;
mod normal;
mod outline;

use archibald_store::{Location, Store};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

fn main() -> ExitCode {
    let mut path = None;
    let mut large = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--large" => large = true,
            other if other.starts_with("--") => {
                eprintln!("Option inconnue : {other}");
                return ExitCode::from(2);
            }
            other => path = Some(PathBuf::from(other)),
        }
    }
    let Some(path) = path else {
        eprintln!("Usage : demo <fichier.archibald> [--large]");
        return ExitCode::from(2);
    };
    if path.exists() {
        eprintln!("« {} » existe déjà : je ne l'écrase pas.", path.display());
        return ExitCode::FAILURE;
    }
    let started = Instant::now();
    let result = if large {
        large::create(&path)
    } else {
        normal::create(&path)
    };
    if let Err(error) = result {
        eprintln!("Échec : {error}");
        // Pas de base à moitié écrite derrière nous.
        let _ = std::fs::remove_file(&path);
        return ExitCode::FAILURE;
    }
    summarize(&path, started.elapsed().as_secs_f32());
    ExitCode::SUCCESS
}

fn summarize(path: &std::path::Path, seconds: f32) {
    match Store::open(&Location::Sqlite(path.into())) {
        Ok((_, snapshot)) => {
            let p = &snapshot.project;
            println!(
                "{} créé en {seconds:.1} s : {} systèmes, {} classes, {} dépendances (révision {}).",
                path.display(),
                p.systems().count(),
                p.classes().count(),
                p.dependencies().count(),
                snapshot.revision.number
            );
        }
        Err(error) => eprintln!("Relecture impossible : {error}"),
    }
}

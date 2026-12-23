//! Serveur MCP d'ArchiBald : une IA lit et modifie un projet, seule ou pendant qu'il est ouvert
//! dans l'application. stdout est réservé au protocole ; tout message va sur stderr.

mod app;
mod diff;
mod layout;
mod ops;
mod placement;
mod plan;
mod refs;
mod schema;
mod server;
mod session;
mod text;
mod view;

/// Réponse à l'IA. L'erreur lui est destinée : elle dit ce qui s'est passé et quoi faire.
type ResultForAi<T = ()> = Result<T, String>;

use archibald_i18n::Lang;
use archibald_store::{Location, PASSWORD_VARIABLE, Store};
use clap::Parser;
use rmcp::ServiceExt;
use std::{
    error::Error,
    process::ExitCode,
    sync::{Arc, Mutex},
};

/// MCP server giving an AI access to one ArchiBald project, over stdio.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Project file (.archibald) or postgres://user@host/database. The password can be given by
    /// the ARCHIBALD_PGPASSWORD environment variable instead of the URL.
    // Jamais de valeur dans l'aide ou les erreurs : l'adresse peut contenir un mot de passe.
    project: String,
    /// Only expose the tools that read the project.
    #[arg(long)]
    read_only: bool,
    /// Let the AI apply its own transactions to the main version. By default only the user can,
    /// in ArchiBald.
    #[arg(long, conflicts_with = "read_only")]
    allow_apply: bool,
    /// Language of the specs and diagnostics.
    #[arg(long, default_value = "fr", value_parser = ["fr", "en"])]
    lang: String,
}

fn serve_project(args: &Args) -> Result<(), Box<dyn Error>> {
    let password = std::env::var(PASSWORD_VARIABLE).ok();
    let location = Location::from_argument(&args.project, password.as_deref())?;
    // En lecture seule, la base elle-même refuse d'écrire, même pour se mettre à jour.
    let open = if args.read_only {
        Store::open_read_only
    } else {
        Store::open
    };
    let (store, snapshot) = open(&location)?;
    let lang = Lang::from_locale(&args.lang).unwrap_or_default();
    let mut session = session::Session::new(store, snapshot, lang, args.read_only);
    // En lecture seule, l'IA ne fait rien que l'utilisateur puisse regarder.
    if !args.read_only {
        // Complet : le serveur peut changer de dossier en ouvrant l'application.
        let project = match &location {
            Location::Sqlite(path) => Location::Sqlite(std::path::absolute(path)?),
            remote => remote.clone(),
        };
        session.set_app(app::App::beside_this_server(project)?);
    }
    // Gardée ici jusqu'à la fin : le client PostgreSQL ne doit pas être libéré dans le contexte
    // asynchrone, il y paniquerait.
    let session = Arc::new(Mutex::new(session));
    let access = match (args.read_only, args.allow_apply) {
        (true, _) => server::Access::ReadOnly,
        (_, true) => server::Access::Apply,
        _ => server::Access::Propose,
    };
    let server = server::Server::new(Arc::clone(&session), access)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    eprintln!(
        "archibald-mcp: serving {}{}",
        location.display_name(),
        if args.read_only { " (read-only)" } else { "" }
    );
    let served = runtime.block_on(async {
        let running = server.serve(rmcp::transport::stdio()).await?;
        running.waiting().await?;
        Ok::<_, Box<dyn Error>>(())
    });
    // Une lecture de stdin peut rester bloquée : ne pas l'attendre.
    runtime.shutdown_background();
    served
}

fn main() -> ExitCode {
    match serve_project(&Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("archibald-mcp: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_password_comes_from_the_url_then_the_environment() {
        let password = |url: &str| match Location::from_argument(url, Some("env")) {
            Ok(Location::Postgres(c)) => c.password,
            _ => panic!("expected postgres"),
        };
        assert_eq!(password("postgres://u:url@h/d"), "url");
        assert_eq!(password("postgres://u@h/d"), "env");
        let file = Location::from_argument("a.archibald", None).unwrap();
        assert!(matches!(file, Location::Sqlite(_)));
    }

    #[test]
    fn a_bad_url_is_refused_without_repeating_it() {
        let e = Location::from_argument("postgres://u:secret@h", None)
            .err()
            .unwrap();
        assert!(!e.to_string().contains("secret"));
    }
}

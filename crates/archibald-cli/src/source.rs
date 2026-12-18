//! De l'argument `<projet>` à un emplacement de base de données.

use archibald_store::{Location, PostgresConfig};
use std::path::PathBuf;

/// Variable d'environnement qui fournit le mot de passe PostgreSQL quand l'adresse n'en contient
/// pas : il n'apparaît alors ni dans l'historique du shell ni dans la liste des processus.
pub const PASSWORD_VARIABLE: &str = "ARCHIBALD_PGPASSWORD";

pub fn is_postgres_url(arg: &str) -> bool {
    arg.starts_with("postgres://") || arg.starts_with("postgresql://")
}

/// Un fichier SQLite, ou une adresse `postgres://…`. L'erreur ne cite jamais l'adresse (elle peut
/// contenir un mot de passe).
pub fn parse_location(arg: &str, env_password: Option<&str>) -> Result<Location, String> {
    if !is_postgres_url(arg) {
        return Ok(Location::Sqlite(PathBuf::from(arg)));
    }
    let mut config = PostgresConfig::from_url(arg).map_err(|e| e.to_string())?;
    if config.password.is_empty()
        && let Some(password) = env_password
    {
        config.password = password.to_owned();
    }
    Ok(Location::Postgres(config))
}

/// Retire le mot de passe d'un texte d'erreur venu d'une bibliothèque.
pub fn redact(text: &str, location: &Location) -> String {
    match location {
        Location::Postgres(config) if !config.password.is_empty() => {
            text.replace(&config.password, "***")
        }
        _ => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_path_is_sqlite() {
        assert!(matches!(
            parse_location("projets/mon.archibald", None),
            Ok(Location::Sqlite(p)) if p.as_path() == std::path::Path::new("projets/mon.archibald")
        ));
    }

    #[test]
    fn environment_password_completes_the_url() {
        let Ok(Location::Postgres(c)) =
            parse_location("postgresql://ana@localhost/specs", Some("from-env"))
        else {
            panic!("expected postgres");
        };
        assert_eq!(c.password, "from-env");
        let Ok(Location::Postgres(c)) = parse_location("postgres://ana:inline@h/d", Some("env"))
        else {
            panic!("expected postgres");
        };
        assert_eq!(c.password, "inline");
    }

    #[test]
    fn broken_urls_are_rejected_without_echoing_them() {
        for url in [
            "postgres://u:topsecret@/db",
            "postgres://u:topsecret@h",
            "postgres://u:%zz@h/db",
        ] {
            let Err(err) = parse_location(url, None) else {
                panic!("{url} should be rejected");
            };
            assert!(!err.contains("topsecret"), "{err}");
        }
    }

    #[test]
    fn redaction_hides_the_password() {
        let Ok(location) = parse_location("postgres://u:topsecret@h/d", None) else {
            panic!("valid url");
        };
        assert_eq!(
            redact("login failed for topsecret", &location),
            "login failed for ***"
        );
    }
}

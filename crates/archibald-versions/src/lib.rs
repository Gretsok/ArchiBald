//! Les versions d'ArchiBald installées côte à côte : laquelle ouvre quel projet, lesquelles
//! proposer, et comment les installer sans risque. Sert au lanceur et à l'application.
//!
//! Conception : `docs/lanceur-et-versions.md`. Rien ici ne dépend du store : le lanceur lui passe
//! ce qu'il a lu du projet.

mod choose;
mod github;
mod install;
mod release;
mod settings;

pub use choose::{
    Choice, Installed, Line, Need, Offer, OfferKind, Project, Request, choose, offers,
};
pub use github::{Client, REPOSITORY};
pub use install::{HOME_VARIABLE, Layout, MANIFEST, Manifest, extract_archive, verify_sha256};
pub use release::{
    ArchiveKind, Asset, CHECKSUMS, Family, Platform, Release, expected_sha256, parse_releases,
};
pub use semver::Version;

/// Donné par le lanceur à la version qu'il démarre : son dossier, où elle trouve `archibald-mcp`
/// à confier à une IA et `archibald` pour rouvrir un projet dans une autre version.
pub const LAUNCHER_VARIABLE: &str = "ARCHIBALD_LAUNCHER";
pub use settings::Settings;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("network error: {0}")]
    Network(String),
    #[error("unexpected answer from GitHub: {0}")]
    Answer(String),
    #[error("the download does not match its published SHA-256 checksum")]
    Checksum,
    #[error("version {0} has no archive for this system")]
    NoArchive(Version),
    #[error("invalid archive: {0}")]
    Archive(String),
    #[error("invalid version manifest: {0}")]
    Manifest(String),
    #[error("version {0} is already installed")]
    AlreadyInstalled(Version),
    #[error("the archive holds version {found}, not {expected}")]
    UnexpectedVersion { expected: Version, found: Version },
    #[error("this system gives no folder for ArchiBald's data")]
    NoHome,
}

impl Error {
    /// Le message pour l'utilisateur, dans sa langue. Le détail technique (système, réseau) reste
    /// tel quel : il sert à qui aidera.
    pub fn describe(&self, lang: archibald_i18n::Lang) -> String {
        match self {
            Self::Io(e) => lang.tr_with("versions.io", &[("reason", &e.to_string())]),
            Self::Network(reason) => lang.tr_with("versions.network", &[("reason", reason)]),
            Self::Answer(reason) => lang.tr_with("versions.answer", &[("reason", reason)]),
            Self::Checksum => lang.tr("versions.checksum").to_owned(),
            Self::NoArchive(v) => {
                lang.tr_with("versions.no_archive", &[("version", &v.to_string())])
            }
            Self::Archive(reason) => lang.tr_with("versions.archive", &[("reason", reason)]),
            Self::Manifest(reason) => lang.tr_with("versions.manifest", &[("reason", reason)]),
            Self::AlreadyInstalled(v) => {
                lang.tr_with("versions.already_installed", &[("version", &v.to_string())])
            }
            Self::UnexpectedVersion { expected, found } => lang.tr_with(
                "versions.unexpected_version",
                &[
                    ("expected", &expected.to_string()),
                    ("found", &found.to_string()),
                ],
            ),
            Self::NoHome => lang.tr("versions.no_home").to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_i18n::Lang;

    /// Chaque erreur a son texte dans chaque langue : jamais la clé à la place du message.
    #[test]
    fn every_error_is_described_in_every_language() {
        let v = Version::new(0, 3, 1);
        let errors = [
            Error::Io(std::io::Error::other("disque plein")),
            Error::Network("timeout".into()),
            Error::Answer("x".into()),
            Error::Checksum,
            Error::NoArchive(v.clone()),
            Error::Archive("x".into()),
            Error::Manifest("x".into()),
            Error::AlreadyInstalled(v.clone()),
            Error::UnexpectedVersion {
                expected: v.clone(),
                found: Version::new(0, 3, 2),
            },
            Error::NoHome,
        ];
        for lang in Lang::ALL {
            for error in &errors {
                let text = error.describe(lang);
                assert!(!text.contains("versions."), "{lang:?}: {text}");
                assert!(!text.contains('{'), "{lang:?}: {text}");
            }
        }
        assert!(Error::Checksum.describe(Lang::Fr).contains("SHA-256"));
    }
}

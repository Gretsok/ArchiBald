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
mod signature;

pub use choose::{
    InstalledVersion, ProjectRequirement, ProposedUpdate, UpdateKind, VersionChoice, VersionLine,
    VersionRequest, WantedVersion, choose_version, find_updates,
};
pub use github::{REPOSITORY, ReleaseClient};
pub use install::{
    HOME_VARIABLE, InstallFolder, MANIFEST, Manifest, extract_archive, matches_sha256,
};
pub use release::{
    ArchiveKind, Asset, CHECKSUMS, Platform, Release, ReleaseFamily, expected_sha256,
    parse_releases,
};
pub use semver::Version;
pub use settings::LauncherSettings;
pub use signature::{Origin, SIGNATURE, check_release, origin};

/// Donné par le lanceur à la version qu'il démarre : son dossier, où elle trouve `archibald-mcp`
/// à confier à une IA et `archibald` pour rouvrir un projet dans une autre version.
pub const LAUNCHER_FOLDER_VARIABLE: &str = "ARCHIBALD_LAUNCHER";

#[derive(Debug, thiserror::Error)]
pub enum VersionError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("network error: {0}")]
    Network(String),
    #[error("unexpected answer from GitHub: {0}")]
    Answer(String),
    #[error("the download does not match its published SHA-256 checksum")]
    Checksum,
    #[error("the version is not signed by the ArchiBald project")]
    Signature,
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

impl VersionError {
    /// Le message pour l'utilisateur, dans sa langue. Le détail technique (système, réseau) reste
    /// tel quel : il sert à qui aidera.
    pub fn describe(&self, lang: archibald_i18n::Lang) -> String {
        let with_reason = |key, reason: &str| lang.tr_with(key, &[("reason", reason)]);
        let with_version =
            |key, version: &Version| lang.tr_with(key, &[("version", &version.to_string())]);
        match self {
            Self::Io(e) => with_reason("versions.io", &e.to_string()),
            Self::Network(reason) => with_reason("versions.network", reason),
            Self::Answer(reason) => with_reason("versions.answer", reason),
            Self::Checksum => lang.tr("versions.checksum").to_owned(),
            Self::Signature => lang.tr("versions.signature").to_owned(),
            Self::NoArchive(version) => with_version("versions.no_archive", version),
            Self::Archive(reason) => with_reason("versions.archive", reason),
            Self::Manifest(reason) => with_reason("versions.manifest", reason),
            Self::AlreadyInstalled(version) => with_version("versions.already_installed", version),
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
            VersionError::Io(std::io::Error::other("disque plein")),
            VersionError::Network("timeout".into()),
            VersionError::Answer("x".into()),
            VersionError::Checksum,
            VersionError::Signature,
            VersionError::NoArchive(v.clone()),
            VersionError::Archive("x".into()),
            VersionError::Manifest("x".into()),
            VersionError::AlreadyInstalled(v.clone()),
            VersionError::UnexpectedVersion {
                expected: v.clone(),
                found: Version::new(0, 3, 2),
            },
            VersionError::NoHome,
        ];
        for lang in Lang::ALL {
            for error in &errors {
                let text = error.describe(lang);
                assert!(!text.contains("versions."), "{lang:?}: {text}");
                assert!(!text.contains('{'), "{lang:?}: {text}");
            }
        }
        assert!(
            VersionError::Checksum
                .describe(Lang::Fr)
                .contains("SHA-256")
        );
    }
}

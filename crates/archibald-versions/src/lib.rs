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

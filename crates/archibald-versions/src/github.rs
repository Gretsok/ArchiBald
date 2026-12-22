//! Les versions publiées, lues sur l'API GitHub, et leurs archives, téléchargées puis vérifiées.
//! Appels bloquants : à faire depuis un fil de fond, jamais depuis le fil d'interface.

use crate::VersionError;
use crate::install::{InstallFolder, Manifest, matches_sha256};
use crate::release::{
    ArchiveKind, Asset, CHECKSUMS, Platform, Release, expected_sha256, parse_releases,
};
use crate::signature::{SIGNATURE, check_release};
use std::time::Duration;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// Dépôt où sont publiées les deux familles.
pub const REPOSITORY: &str = "Gretsok/ArchiBald";

/// Pages de 100 versions lues au plus : bien au-delà de ce que le dépôt publiera.
const MAX_PAGES: u32 = 10;
const PAGE_SIZE: usize = 100;
/// Une page de l'API, ou le fichier des sommes.
const MAX_TEXT_BYTES: u64 = 8 * 1024 * 1024;
/// Une archive : les nôtres font quelques dizaines de mégaoctets.
const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

pub struct ReleaseClient {
    agent: Agent,
    releases_url: String,
}

impl Default for ReleaseClient {
    fn default() -> Self {
        Self::new()
    }
}

impl ReleaseClient {
    pub fn new() -> Self {
        // Le TLS et les certificats du système, comme pour PostgreSQL : pas de seconde pile
        // cryptographique ni de liste de certificats embarquée.
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent: Agent = Agent::config_builder()
            .tls_config(tls)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(600)))
            // Aucune information sur l'utilisateur : juste le nom du programme.
            .user_agent("ArchiBald")
            .build()
            .into();
        Self {
            agent,
            releases_url: format!("https://api.github.com/repos/{REPOSITORY}/releases"),
        }
    }

    fn read_api_page(&self, url: &str) -> Result<String, VersionError> {
        self.agent
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .call()
            .map_err(network_error)?
            .body_mut()
            .with_config()
            .limit(MAX_TEXT_BYTES)
            .read_to_string()
            .map_err(network_error)
    }

    /// Toutes les versions publiées, des deux familles, de la plus récente à la plus ancienne.
    pub fn fetch_releases(&self) -> Result<Vec<Release>, VersionError> {
        let mut all = Vec::new();
        for page in 1..=MAX_PAGES {
            let url = format!("{}?per_page={PAGE_SIZE}&page={page}", self.releases_url);
            let text = self.read_api_page(&url)?;
            let count = serde_json::from_str::<Vec<serde_json::Value>>(&text)
                .map_err(|e| VersionError::Answer(e.to_string()))?
                .len();
            all.extend(parse_releases(&text).map_err(|e| VersionError::Answer(e.to_string()))?);
            if count < PAGE_SIZE {
                break;
            }
        }
        all.sort_by(|a, b| b.version.cmp(&a.version));
        Ok(all)
    }

    fn download_asset(&self, asset: &Asset, limit: u64) -> Result<Vec<u8>, VersionError> {
        self.agent
            .get(&asset.url)
            .call()
            .map_err(network_error)?
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(network_error)
    }

    /// Un petit fichier texte joint à une version.
    fn text_asset(&self, asset: &Asset) -> Result<String, VersionError> {
        String::from_utf8(self.download_asset(asset, MAX_TEXT_BYTES)?)
            .map_err(|_| VersionError::Answer(format!("{} is not text", asset.name)))
    }

    /// L'archive d'une version pour une plateforme, vérifiée par le `SHA256SUMS` publié avec elle,
    /// lui-même authentifié par sa signature (voir [`check_release`]).
    pub fn download_verified(
        &self,
        release: &Release,
        platform: Platform,
    ) -> Result<(Vec<u8>, ArchiveKind), VersionError> {
        let archive = release
            .archive(platform)
            .ok_or_else(|| VersionError::NoArchive(release.version.clone()))?;
        let sums = release.asset(CHECKSUMS).ok_or_else(|| {
            VersionError::Answer(format!("no {CHECKSUMS} in {}", release.version))
        })?;
        let sums = self.text_asset(sums)?;
        let signature = release
            .asset(SIGNATURE)
            .map(|asset| self.text_asset(asset))
            .transpose()?;
        check_release(
            release.family,
            &release.version,
            &sums,
            signature.as_deref(),
        )?;
        let expected = expected_sha256(&sums, &archive.name).ok_or(VersionError::Checksum)?;
        let bytes = self.download_asset(archive, MAX_ARCHIVE_BYTES)?;
        if !matches_sha256(&bytes, &expected) {
            return Err(VersionError::Checksum);
        }
        Ok((bytes, platform.archive_kind()))
    }

    /// Télécharge, vérifie et installe une version de l'application.
    pub fn install(
        &self,
        layout: &InstallFolder,
        release: &Release,
        platform: Platform,
    ) -> Result<Manifest, VersionError> {
        let (bytes, kind) = self.download_verified(release, platform)?;
        layout.install_archive(&bytes, kind, Some(&release.version))
    }
}

fn network_error(e: ureq::Error) -> VersionError {
    VersionError::Network(e.to_string())
}

//! Les versions installées côte à côte, chacune dans `versions/<X.Y.Z>/` du dossier de données.
//!
//! Disposition (contrat avec toutes les versions de l'application, ne s'élargit qu'en ajoutant) :
//!
//! ```text
//! <dossier de données>/versions/0.3.2/version.toml   manifeste (version, format, lanceur minimal)
//! <dossier de données>/versions/0.3.2/archibald-app   et archibald-cli, archibald-mcp
//! ```
//!
//! Une installation s'extrait dans un dossier temporaire caché du même disque, puis est renommée
//! d'un coup : une installation interrompue ne laisse jamais de version à moitié là.

use crate::VersionError;
use crate::choose::InstalledVersion;
use crate::release::ArchiveKind;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

/// Variable qui remplace le dossier de données (installations portables, tests).
pub const HOME_VARIABLE: &str = "ARCHIBALD_HOME";
/// Manifeste à la racine d'une version.
pub const MANIFEST: &str = "version.toml";
/// Dossier racine de chaque archive publiée.
const ARCHIVE_ROOT: &str = "ArchiBald";
/// Taille maximale du contenu extrait d'une archive : rien de légitime n'en approche, une bombe
/// de décompression si.
const MAX_EXTRACTED_BYTES: u64 = 1024 * 1024 * 1024;

/// Ce que chaque version de l'application dit d'elle-même.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: Version,
    /// Format des données qu'elle écrit (`archibald_store::FORMAT`).
    pub format: i64,
    /// Version la plus ancienne du lanceur qui sait la démarrer.
    pub min_launcher: Version,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, VersionError> {
        toml::from_str(text).map_err(|e| VersionError::Manifest(e.message().to_owned()))
    }

    pub fn to_toml(&self) -> String {
        // Trois champs simples : la sérialisation ne peut pas échouer.
        toml::to_string(self).unwrap_or_default()
    }
}

/// Le dossier de données et ce qu'il contient.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallFolder {
    root: PathBuf,
}

impl InstallFolder {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `ARCHIBALD_HOME` s'il est défini, sinon le dossier de données local de l'utilisateur (sans
    /// droits d'administrateur).
    pub fn from_env() -> Result<Self, VersionError> {
        if let Some(home) = std::env::var_os(HOME_VARIABLE).filter(|h| !h.is_empty()) {
            return Ok(Self::new(home));
        }
        directories::ProjectDirs::from("", "", "ArchiBald")
            .map(|d| Self::new(d.data_local_dir()))
            .ok_or(VersionError::NoHome)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn versions_dir(&self) -> PathBuf {
        self.root.join("versions")
    }

    pub fn version_dir(&self, version: &Version) -> PathBuf {
        self.versions_dir().join(version.to_string())
    }

    /// Le manifeste d'une version installée.
    pub fn manifest(&self, version: &Version) -> Result<Manifest, VersionError> {
        Manifest::parse(&fs::read_to_string(
            self.version_dir(version).join(MANIFEST),
        )?)
    }

    /// Les versions installées, de la plus ancienne à la plus récente. Un dossier sans manifeste
    /// lisible, ou dont le nom ne correspond pas à son manifeste, est ignoré.
    pub fn installed_versions(&self) -> Result<Vec<InstalledVersion>, VersionError> {
        let entries = match fs::read_dir(self.versions_dir()) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            other => other?,
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.') || !entry.file_type()?.is_dir() {
                continue;
            }
            let Ok(text) = fs::read_to_string(entry.path().join(MANIFEST)) else {
                continue;
            };
            let Ok(manifest) = Manifest::parse(&text) else {
                continue;
            };
            if manifest.version.to_string() == name {
                found.push(InstalledVersion {
                    version: manifest.version,
                    format: manifest.format,
                });
            }
        }
        found.sort_by(|a, b| a.version.cmp(&b.version));
        Ok(found)
    }

    /// Installe une archive publiée (déjà vérifiée par [`matches_sha256`]). Si `expected` est donné,
    /// l'archive doit contenir cette version-là.
    pub fn install_archive(
        &self,
        archive: &[u8],
        kind: ArchiveKind,
        expected: Option<&Version>,
    ) -> Result<Manifest, VersionError> {
        let versions = self.versions_dir();
        fs::create_dir_all(&versions)?;
        let staging = versions.join(format!(
            ".install-{}-{}",
            std::process::id(),
            unique_number()
        ));
        let result = self.install_through(&staging, archive, kind, expected);
        // Le dossier temporaire disparaît dans tous les cas ; une erreur ici n'en est pas une
        // pour l'utilisateur.
        let _ = fs::remove_dir_all(&staging);
        result
    }

    /// Extrait dans `staging`, contrôle, puis met en place d'un seul renommage.
    fn install_through(
        &self,
        staging: &Path,
        archive: &[u8],
        kind: ArchiveKind,
        expected: Option<&Version>,
    ) -> Result<Manifest, VersionError> {
        fs::create_dir(staging)?;
        extract_archive(archive, kind, staging)?;
        let content = staging.join(ARCHIVE_ROOT);
        let text = fs::read_to_string(content.join(MANIFEST))
            .map_err(|_| VersionError::Archive(format!("no {ARCHIVE_ROOT}/{MANIFEST}")))?;
        let manifest = Manifest::parse(&text)?;
        if let Some(expected) = expected
            && *expected != manifest.version
        {
            return Err(VersionError::UnexpectedVersion {
                expected: expected.clone(),
                found: manifest.version,
            });
        }
        let target = self.version_dir(&manifest.version);
        if target.exists() {
            return Err(VersionError::AlreadyInstalled(manifest.version));
        }
        fs::rename(&content, &target)?;
        Ok(manifest)
    }

    /// Retire une version. Échoue (sans rien retirer d'utile) si elle tourne encore sous Windows.
    pub fn uninstall(&self, version: &Version) -> Result<(), VersionError> {
        let dir = self.version_dir(version);
        // Renommée d'abord : si la suppression s'arrête à mi-chemin, ce qui reste n'est plus vu
        // comme une version installée.
        let trash = self
            .versions_dir()
            .join(format!(".remove-{version}-{}", unique_number()));
        fs::rename(&dir, &trash)?;
        fs::remove_dir_all(&trash)?;
        Ok(())
    }
}

/// Assez pour distinguer deux installations lancées en même temps par le même processus.
fn unique_number() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

/// Vrai si `bytes` a pour somme SHA-256 `expected_hex` (casse indifférente).
pub fn matches_sha256(bytes: &[u8], expected_hex: &str) -> bool {
    let digest = Sha256::digest(bytes);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    hex.eq_ignore_ascii_case(expected_hex)
}

/// Chemin relatif sûr : rien que des noms ordinaires, ni `..`, ni racine, ni lecteur.
fn to_safe_relative_path(path: &Path) -> Result<PathBuf, VersionError> {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            _ => {
                return Err(VersionError::Archive(format!(
                    "unsafe path {}",
                    path.display()
                )));
            }
        }
    }
    if out.as_os_str().is_empty() {
        return Err(VersionError::Archive("empty path".into()));
    }
    Ok(out)
}

/// Copie au plus ce qui reste du budget d'extraction.
fn copy_within_budget(
    reader: &mut dyn Read,
    dest: &Path,
    budget: &mut u64,
) -> Result<(), VersionError> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = fs::File::create_new(dest)?;
    let copied = io::copy(&mut reader.take(*budget + 1), &mut file)?;
    if copied > *budget {
        return Err(VersionError::Archive(
            "archive is too large once extracted".into(),
        ));
    }
    *budget -= copied;
    Ok(())
}

#[cfg(unix)]
fn apply_unix_mode(path: &Path, mode: Option<u32>) -> Result<(), VersionError> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(mode) = mode {
        // Seuls les droits ordinaires : jamais setuid, setgid ni sticky depuis une archive.
        fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o777))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn apply_unix_mode(_path: &Path, _mode: Option<u32>) -> Result<(), VersionError> {
    Ok(())
}

/// Extrait une archive publiée dans `dest` (dossier existant), en refusant tout ce qui en
/// sortirait : chemins qui remontent, liens, contenu démesuré.
pub fn extract_archive(archive: &[u8], kind: ArchiveKind, dest: &Path) -> Result<(), VersionError> {
    match kind {
        ArchiveKind::Zip => extract_zip(archive, dest),
        ArchiveKind::TarGz => extract_tar_gz(archive, dest),
    }
}

fn extract_zip(archive: &[u8], dest: &Path) -> Result<(), VersionError> {
    let bad = |e: zip::result::ZipError| VersionError::Archive(e.to_string());
    let mut zip = zip::ZipArchive::new(io::Cursor::new(archive)).map_err(bad)?;
    let mut budget = MAX_EXTRACTED_BYTES;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(bad)?;
        let name = entry.name().map_err(bad)?.into_owned();
        let relative = to_safe_relative_path(Path::new(&name))?;
        let target = dest.join(relative);
        if entry.is_symlink() {
            return Err(VersionError::Archive(format!("link in archive: {name}")));
        }
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        copy_within_budget(&mut entry, &target, &mut budget)?;
        apply_unix_mode(&target, entry.unix_mode())?;
    }
    Ok(())
}

fn extract_tar_gz(archive: &[u8], dest: &Path) -> Result<(), VersionError> {
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    let mut budget = MAX_EXTRACTED_BYTES;
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let relative = to_safe_relative_path(&path)?;
        let target = dest.join(relative);
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            fs::create_dir_all(&target)?;
        } else if kind.is_file() {
            let mode = entry.header().mode().ok();
            copy_within_budget(&mut entry, &target, &mut budget)?;
            apply_unix_mode(&target, mode)?;
        } else if kind.is_pax_global_extensions() || kind.is_pax_local_extensions() {
            // Métadonnées étendues, déjà lues par `tar`.
        } else {
            return Err(VersionError::Archive(format!(
                "unsupported entry in archive: {}",
                path.display()
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    pub(crate) fn manifest(version: &str, format: i64) -> Manifest {
        Manifest {
            version: Version::parse(version).unwrap(),
            format,
            min_launcher: Version::new(1, 0, 0),
        }
    }

    /// Une archive comme celles que publie le workflow.
    pub(crate) fn zip_archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
            for (name, content) in files {
                zip.start_file(*name, options).unwrap();
                zip.write_all(content).unwrap();
            }
            zip.finish().unwrap();
        }
        out.into_inner()
    }

    fn tar_gz_archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        for (name, content) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(content.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            tar.append_data(&mut header, name, *content).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    /// `tar::Builder` refuse d'écrire un chemin qui remonte : l'en-tête est écrit à la main,
    /// comme le ferait une archive piégée.
    fn escaping_tar_gz(path: &str) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        let mut header = tar::Header::new_old();
        header.as_old_mut().name[..path.len()].copy_from_slice(path.as_bytes());
        header.set_size(1);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append(&header, &b"x"[..]).unwrap();
        tar.into_inner().unwrap().finish().unwrap()
    }

    fn release_files(m: &Manifest) -> Vec<(String, Vec<u8>)> {
        vec![
            (format!("ArchiBald/{MANIFEST}"), m.to_toml().into_bytes()),
            ("ArchiBald/archibald-app".into(), b"binaire".to_vec()),
        ]
    }

    fn borrow(files: &[(String, Vec<u8>)]) -> Vec<(&str, &[u8])> {
        files
            .iter()
            .map(|(n, c)| (n.as_str(), c.as_slice()))
            .collect()
    }

    #[test]
    fn manifest_roundtrip() {
        let m = manifest("0.3.2", 4);
        assert_eq!(Manifest::parse(&m.to_toml()).unwrap(), m);
        assert!(Manifest::parse("version = \"x\"").is_err());
    }

    #[test]
    fn installs_both_archive_kinds_side_by_side() {
        let dir = tempfile::tempdir().unwrap();
        let layout = InstallFolder::new(dir.path());
        assert!(layout.installed_versions().unwrap().is_empty());
        let zip = zip_archive(&borrow(&release_files(&manifest("0.3.2", 4))));
        let tgz = tar_gz_archive(&borrow(&release_files(&manifest("0.5.0", 6))));
        layout
            .install_archive(&zip, ArchiveKind::Zip, Some(&Version::new(0, 3, 2)))
            .unwrap();
        layout
            .install_archive(&tgz, ArchiveKind::TarGz, None)
            .unwrap();
        let installed = layout.installed_versions().unwrap();
        let shown: Vec<(String, i64)> = installed
            .iter()
            .map(|i| (i.version.to_string(), i.format))
            .collect();
        assert_eq!(shown, [("0.3.2".into(), 4), ("0.5.0".into(), 6)]);
        let app = layout
            .version_dir(&Version::new(0, 3, 2))
            .join("archibald-app");
        assert_eq!(fs::read(&app).unwrap(), b"binaire");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&app).unwrap().permissions().mode() & 0o777,
                0o755
            );
        }
        // Rien de temporaire ne reste.
        let leftovers = fs::read_dir(layout.versions_dir())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with('.')
            })
            .count();
        assert_eq!(leftovers, 0);

        assert!(matches!(
            layout.install_archive(&zip, ArchiveKind::Zip, None),
            Err(VersionError::AlreadyInstalled(_))
        ));
        layout.uninstall(&Version::new(0, 3, 2)).unwrap();
        assert_eq!(layout.installed_versions().unwrap().len(), 1);
    }

    #[test]
    fn refuses_the_wrong_version() {
        let dir = tempfile::tempdir().unwrap();
        let layout = InstallFolder::new(dir.path());
        let zip = zip_archive(&borrow(&release_files(&manifest("0.3.2", 4))));
        let r = layout.install_archive(&zip, ArchiveKind::Zip, Some(&Version::new(0, 4, 0)));
        assert!(
            matches!(r, Err(VersionError::UnexpectedVersion { .. })),
            "{r:?}"
        );
        assert!(layout.installed_versions().unwrap().is_empty());
    }

    #[test]
    fn refuses_archives_that_escape_or_lack_a_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let layout = InstallFolder::new(dir.path().join("home"));
        let escaping = escaping_tar_gz("ArchiBald/../../evil");
        let r = layout.install_archive(&escaping, ArchiveKind::TarGz, None);
        assert!(matches!(r, Err(VersionError::Archive(_))), "{r:?}");
        assert!(!dir.path().join("evil").exists());
        let no_manifest = zip_archive(&[("ArchiBald/archibald-app", b"x")]);
        let r = layout.install_archive(&no_manifest, ArchiveKind::Zip, None);
        assert!(matches!(r, Err(VersionError::Archive(_))), "{r:?}");
        assert!(layout.installed_versions().unwrap().is_empty());
        assert!(matches!(
            layout.install_archive(b"pas une archive", ArchiveKind::Zip, None),
            Err(VersionError::Archive(_))
        ));
    }

    #[test]
    fn ignores_folders_that_are_not_versions() {
        let dir = tempfile::tempdir().unwrap();
        let layout = InstallFolder::new(dir.path());
        let versions = layout.versions_dir();
        fs::create_dir_all(versions.join("0.9.0")).unwrap();
        fs::create_dir_all(versions.join("0.8.0")).unwrap();
        fs::write(
            versions.join("0.8.0").join(MANIFEST),
            manifest("0.7.0", 1).to_toml(),
        )
        .unwrap();
        fs::create_dir_all(versions.join(".install-1-2")).unwrap();
        assert!(layout.installed_versions().unwrap().is_empty());
    }

    #[test]
    fn checks_sha256() {
        // printf 'abc' | sha256sum
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(matches_sha256(b"abc", abc));
        assert!(matches_sha256(b"abc", &abc.to_ascii_uppercase()));
        assert!(!matches_sha256(b"abd", abc));
    }
}

//! Le lanceur se met à jour par ses propres versions (`launcher-v…`), en remplaçant ses fichiers
//! en place. Un exécutable en cours d'usage ne peut pas être écrasé sous Windows, mais il peut être
//! renommé : l'ancien devient `….old`, retiré au démarrage suivant.

use crate::{VERSION, launcher_dir};
use archibald_versions::{
    Platform, Release, ReleaseClient, ReleaseFamily, Version, VersionError, extract_archive,
};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const OLD_SUFFIX: &str = ".old";

fn own_binary_name() -> String {
    format!("archibald-launcher{}", std::env::consts::EXE_SUFFIX)
}

/// Installe la dernière version stable du lanceur si elle est plus récente que celle-ci. Rend la
/// version installée, ou `None` s'il était à jour.
pub fn self_update() -> Result<Option<Version>, VersionError> {
    let current = Version::parse(VERSION).map_err(|e| VersionError::Manifest(e.to_string()))?;
    let client = ReleaseClient::new();
    let releases = client.fetch_releases()?;
    let is_newer_launcher =
        |r: &Release| r.family == ReleaseFamily::Launcher && r.version > current;
    let Some(release) = Release::latest_stable(&releases, is_newer_launcher) else {
        return Ok(None);
    };
    let platform =
        Platform::current().ok_or_else(|| VersionError::NoArchive(release.version.clone()))?;
    let (bytes, kind) = client.download_verified(release, platform)?;
    let dir =
        launcher_dir().ok_or_else(|| VersionError::Io(io::Error::other("no launcher folder")))?;
    // Sur le même disque que le lanceur, pour que les renommages soient instantanés.
    let staging = dir.join(format!(".update-{}", std::process::id()));
    let result = (|| {
        fs::create_dir(&staging)?;
        extract_archive(&bytes, kind, &staging)?;
        let source = find_launcher_files(&staging)
            .ok_or_else(|| VersionError::Archive(format!("no {} in archive", own_binary_name())))?;
        replace_files(&source, &dir)?;
        Ok(Some(release.version.clone()))
    })();
    let _ = fs::remove_dir_all(&staging);
    result
}

/// Le dossier de l'archive qui contient le lanceur : à la racine, ou dans l'application macOS.
fn find_launcher_files(extracted: &Path) -> Option<PathBuf> {
    let root = extracted.join("ArchiBald");
    [
        root.clone(),
        root.join("ArchiBald.app").join("Contents").join("MacOS"),
    ]
    .into_iter()
    .find(|dir| dir.join(own_binary_name()).is_file())
}

/// Met chaque fichier de `from` à sa place dans `to`. Un fichier remplacé est d'abord renommé en
/// `….old` ; si la mise en place échoue, il reprend son nom.
pub fn replace_files(from: &Path, to: &Path) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        let target = to.join(&name);
        let mut old = name.clone();
        old.push(OLD_SUFFIX);
        let old = to.join(old);
        let replaced = target.exists();
        if replaced {
            // Un `.old` d'une mise à jour précédente encore en usage : on le laisse.
            let _ = fs::remove_file(&old);
            fs::rename(&target, &old)?;
        }
        if let Err(e) = fs::rename(entry.path(), &target) {
            if replaced {
                let _ = fs::rename(&old, &target);
            }
            return Err(e);
        }
    }
    Ok(())
}

/// Retire les `….old` laissés par une mise à jour, maintenant qu'ils ne tournent plus. Un échec
/// n'est pas grave : on réessaiera au prochain démarrage.
pub fn remove_old_files() {
    if let Some(dir) = launcher_dir() {
        remove_old_files_in(&dir);
    }
}

pub fn remove_old_files_in(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("archibald") && name.ends_with(OLD_SUFFIX) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

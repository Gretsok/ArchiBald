//! `archibald-launcher` : lister, installer, retirer les versions, choisir celle par défaut,
//! mettre le lanceur à jour.

use crate::{
    VERSION, describe_failed_check, describe_failed_install, describe_invalid_version,
    find_release, update,
};
use archibald_i18n::Lang;
use archibald_versions::{
    ArchiveKind, CHECKSUMS, InstallFolder, Manifest, Origin, Platform, ReleaseClient,
    ReleaseFamily, SIGNATURE, Version, VersionError, VersionLine, WantedVersion, expected_sha256,
    matches_sha256, origin,
};
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

/// Option d'`install-file` : installer quand même ce que rien ne permet de vérifier.
const UNVERIFIED: &str = "--unverified";

/// Ce que désigne `install` : `latest`, une version exacte, ou une lignée (`0.3`).
pub fn parse_wanted_version(text: &str) -> Option<WantedVersion> {
    if text == "latest" {
        return Some(WantedVersion::Any);
    }
    if let Ok(version) = Version::parse(text) {
        return Some(WantedVersion::Exact(version));
    }
    let (major, minor) = text.split_once('.')?;
    let number = |part: &str| {
        (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
    };
    Some(WantedVersion::Line(VersionLine {
        major: number(major)?,
        minor: number(minor)?,
    }))
}

/// Exécute la commande ; les échecs sont écrits sur la sortie d'erreur, dans la langue `lang`.
pub fn run_command(layout: &InstallFolder, lang: Lang, args: Vec<OsString>) -> ExitCode {
    let args: Vec<String> = args
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        [] | ["help" | "--help" | "-h"] => {
            println!("{}", lang.tr("launcher.usage"));
            Ok(())
        }
        ["--version" | "version"] => {
            println!("archibald-launcher {VERSION}");
            Ok(())
        }
        ["list"] => list_installed(layout, lang),
        ["available"] => list_available(lang),
        ["install", spec] => install_published(layout, lang, spec),
        ["install-file", path] => install_archive_file(layout, lang, Path::new(path), false),
        ["install-file", UNVERIFIED, path] | ["install-file", path, UNVERIFIED] => {
            install_archive_file(layout, lang, Path::new(path), true)
        }
        ["uninstall", version] => uninstall(layout, lang, version),
        ["default", version] => set_default(layout, lang, version),
        ["self-update"] => self_update(lang),
        _ => Err(lang.tr("launcher.usage").to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn list_installed(layout: &InstallFolder, lang: Lang) -> Result<(), String> {
    let installed = layout.installed_versions().map_err(|e| e.describe(lang))?;
    if installed.is_empty() {
        println!("{}", lang.tr("launcher.installed_none"));
    }
    let default = layout.settings().default;
    for i in installed {
        let marker = match default.as_ref() == Some(&i.version) {
            true => lang.tr("launcher.default_marker"),
            false => "",
        };
        println!(
            "{}",
            lang.tr_with(
                "launcher.installed_line",
                &[
                    ("version", &i.version.to_string()),
                    ("format", &i.format.to_string()),
                    ("default", marker),
                ],
            )
        );
    }
    Ok(())
}

fn list_available(lang: Lang) -> Result<(), String> {
    let releases = ReleaseClient::new()
        .fetch_releases()
        .map_err(|e| describe_failed_check(lang, &e))?;
    for r in releases.iter().filter(|r| r.family == ReleaseFamily::App) {
        let kind = match r.is_stable() {
            true => "",
            false => lang.tr("launcher.prerelease_marker"),
        };
        println!("{}{kind}", r.version);
    }
    Ok(())
}

fn parse_version(lang: Lang, text: &str) -> Result<Version, String> {
    Version::parse(text).map_err(|_| describe_invalid_version(lang, text))
}

fn print_installed(lang: Lang, manifest: &Manifest) {
    let version = manifest.version.to_string();
    println!(
        "{}",
        lang.tr_with("launcher.installed_ok", &[("version", &version)])
    );
}

fn install_published(layout: &InstallFolder, lang: Lang, text: &str) -> Result<(), String> {
    let no_release = || lang.tr("launcher.no_release").to_owned();
    let wanted = parse_wanted_version(text).ok_or_else(|| describe_invalid_version(lang, text))?;
    let platform = Platform::current().ok_or_else(no_release)?;
    let client = ReleaseClient::new();
    let releases = client
        .fetch_releases()
        .map_err(|e| describe_failed_check(lang, &e))?;
    let release = find_release(&releases, &wanted).ok_or_else(no_release)?;
    let manifest = client
        .install(layout, release, platform)
        .map_err(|e| describe_failed_install(lang, &release.version, &e))?;
    print_installed(lang, &manifest);
    Ok(())
}

/// Le genre d'archive, d'après son nom.
pub fn archive_kind_from_name(path: &Path) -> Option<ArchiveKind> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    if name.ends_with(".zip") {
        Some(ArchiveKind::Zip)
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        Some(ArchiveKind::TarGz)
    } else {
        None
    }
}

/// Contrôle une archive par les fichiers posés à côté d'elle. Rend la version qu'elle doit
/// contenir, si elle est connue ; une archive que rien ne permet de vérifier n'est acceptée que
/// si `unverified` le demande, une archive **fausse** jamais.
fn check_file(path: &Path, bytes: &[u8], unverified: bool) -> Result<Option<Version>, FileError> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let beside = |name: &str| std::fs::read_to_string(path.with_file_name(name)).ok();
    let unchecked = || match unverified {
        true => Ok(None),
        false => Err(FileError::Unverified),
    };
    let Some(sums) = beside(CHECKSUMS) else {
        return unchecked();
    };
    let Some(expected) = expected_sha256(&sums, name) else {
        return unchecked();
    };
    if !matches_sha256(bytes, &expected) {
        return Err(FileError::Wrong(VersionError::Checksum));
    }
    let signature = beside(SIGNATURE);
    match origin(&sums, signature.as_deref()) {
        Ok(Origin::Known(ReleaseFamily::App, version)) => Ok(Some(version)),
        Ok(Origin::Known(ReleaseFamily::Launcher, _)) => {
            Err(FileError::Wrong(VersionError::Signature))
        }
        Ok(Origin::Unknown) => Ok(None),
        Err(_) if signature.is_none() => unchecked(),
        Err(e) => Err(FileError::Wrong(e)),
    }
}

#[derive(Debug)]
enum FileError {
    /// Rien ne permet de vérifier l'archive.
    Unverified,
    /// L'archive n'est pas celle qui a été publiée.
    Wrong(VersionError),
}

/// Installe une archive téléchargée à la main (sans réseau), contrôlée par [`check_file`].
fn install_archive_file(
    layout: &InstallFolder,
    lang: Lang,
    path: &Path,
    unverified: bool,
) -> Result<(), String> {
    let shown = path.display().to_string();
    let kind = archive_kind_from_name(path)
        .ok_or_else(|| lang.tr_with("launcher.not_an_archive", &[("path", &shown)]))?;
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let expected = check_file(path, &bytes, unverified).map_err(|e| match e {
        FileError::Unverified => lang.tr_with("launcher.unverified", &[("path", &shown)]),
        FileError::Wrong(e) => e.describe(lang),
    })?;
    let manifest = layout
        .install_archive(&bytes, kind, expected.as_ref())
        .map_err(|e| {
            lang.tr_with(
                "launcher.install_file_failed",
                &[("path", &shown), ("reason", &e.describe(lang))],
            )
        })?;
    print_installed(lang, &manifest);
    Ok(())
}

fn uninstall(layout: &InstallFolder, lang: Lang, text: &str) -> Result<(), String> {
    let version = parse_version(lang, text)?;
    layout.uninstall(&version).map_err(|e| e.describe(lang))?;
    let mut settings = layout.settings();
    if settings.default.as_ref() == Some(&version) {
        settings.default = None;
        layout
            .save_settings(&settings)
            .map_err(|e| e.describe(lang))?;
    }
    println!(
        "{}",
        lang.tr_with("launcher.uninstalled", &[("version", text)])
    );
    Ok(())
}

fn set_default(layout: &InstallFolder, lang: Lang, text: &str) -> Result<(), String> {
    let mut settings = layout.settings();
    if text == "none" {
        settings.default = None;
    } else {
        let version = parse_version(lang, text)?;
        let installed = layout.installed_versions().map_err(|e| e.describe(lang))?;
        if !installed.iter().any(|i| i.version == version) {
            return Err(lang.tr_with("launcher.missing_exact", &[("version", text)]));
        }
        settings.default = Some(version);
    }
    layout
        .save_settings(&settings)
        .map_err(|e| e.describe(lang))?;
    let message = match &settings.default {
        Some(v) => lang.tr_with("launcher.default_set", &[("version", &v.to_string())]),
        None => lang.tr("launcher.default_cleared").to_owned(),
    };
    println!("{message}");
    Ok(())
}

fn self_update(lang: Lang) -> Result<(), String> {
    let message = match update::self_update().map_err(|e| e.describe(lang))? {
        Some(version) => lang.tr_with("launcher.updated", &[("version", &version.to_string())]),
        None => lang.tr_with("launcher.up_to_date", &[("version", VERSION)]),
    };
    println!("{message}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_archive_needs_its_checksums_or_an_explicit_yes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ArchiBald-linux-x86_64.tar.gz");
        let check = |yes| check_file(&path, b"abc", yes);
        assert!(matches!(check(false), Err(FileError::Unverified)));
        assert!(matches!(check(true), Ok(None)));

        // Des sommes qui ne parlent pas de cette archive ne la vérifient pas.
        let sums = dir.path().join(CHECKSUMS);
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        std::fs::write(&sums, format!("{abc}  autre.zip\n")).unwrap();
        assert!(matches!(check(false), Err(FileError::Unverified)));

        // Une archive fausse est refusée, même avec l'option.
        let wrong = "0".repeat(64);
        std::fs::write(&sums, format!("{wrong}  ArchiBald-linux-x86_64.tar.gz\n")).unwrap();
        for yes in [false, true] {
            assert!(matches!(
                check(yes),
                Err(FileError::Wrong(VersionError::Checksum))
            ));
        }
    }
}

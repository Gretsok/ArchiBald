//! `archibald-launcher` : lister, installer, retirer les versions, choisir celle par défaut,
//! mettre le lanceur à jour.

use crate::{VERSION, pick_release, update};
use archibald_i18n::Lang;
use archibald_versions::{
    ArchiveKind, CHECKSUMS, Client, Family, Layout, Line, Need, Platform, Version, expected_sha256,
    verify_sha256,
};
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

/// Ce que désigne `install` : `latest`, une version exacte, ou une lignée (`0.3`).
pub fn parse_spec(text: &str) -> Option<Need> {
    if text == "latest" {
        return Some(Need::Any);
    }
    if let Ok(version) = Version::parse(text) {
        return Some(Need::Exact(version));
    }
    let (major, minor) = text.split_once('.')?;
    let number = |part: &str| {
        (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
    };
    Some(Need::Line(Line {
        major: number(major)?,
        minor: number(minor)?,
    }))
}

pub fn run(layout: &Layout, lang: Lang, args: Vec<OsString>) -> ExitCode {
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
        ["list"] => list(layout, lang),
        ["available"] => available(lang),
        ["install", spec] => install(layout, lang, spec),
        ["install-file", path] => install_file(layout, lang, Path::new(path)),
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

fn list(layout: &Layout, lang: Lang) -> Result<(), String> {
    let installed = layout.installed().map_err(|e| e.describe(lang))?;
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

fn available(lang: Lang) -> Result<(), String> {
    let releases = Client::new()
        .releases()
        .map_err(|e| check_failed(lang, &e))?;
    for r in releases.iter().filter(|r| r.family == Family::App) {
        let kind = match r.is_stable() {
            true => "",
            false => lang.tr("launcher.prerelease_marker"),
        };
        println!("{}{kind}", r.version);
    }
    Ok(())
}

fn check_failed(lang: Lang, e: &archibald_versions::Error) -> String {
    lang.tr_with("launcher.check_failed", &[("reason", &e.describe(lang))])
}

fn install(layout: &Layout, lang: Lang, spec: &str) -> Result<(), String> {
    let need = parse_spec(spec)
        .ok_or_else(|| lang.tr_with("launcher.invalid_version", &[("version", spec)]))?;
    let platform = Platform::current().ok_or_else(|| lang.tr("launcher.no_release").to_owned())?;
    let client = Client::new();
    let releases = client.releases().map_err(|e| check_failed(lang, &e))?;
    let release =
        pick_release(&releases, &need).ok_or_else(|| lang.tr("launcher.no_release").to_owned())?;
    let version = release.version.to_string();
    let manifest = client.install(layout, release, platform).map_err(|e| {
        lang.tr_with(
            "launcher.install_failed",
            &[("version", &version), ("reason", &e.describe(lang))],
        )
    })?;
    println!(
        "{}",
        lang.tr_with(
            "launcher.installed_ok",
            &[("version", &manifest.version.to_string())]
        )
    );
    Ok(())
}

/// Le genre d'archive, d'après son nom.
pub fn archive_kind(path: &Path) -> Option<ArchiveKind> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    if name.ends_with(".zip") {
        Some(ArchiveKind::Zip)
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        Some(ArchiveKind::TarGz)
    } else {
        None
    }
}

/// Installe une archive téléchargée à la main (sans réseau). Si le `SHA256SUMS` de la version est
/// à côté, l'archive doit lui correspondre ; sinon elle s'installe, avec un avertissement.
fn install_file(layout: &Layout, lang: Lang, path: &Path) -> Result<(), String> {
    let shown = path.display().to_string();
    let kind = archive_kind(path)
        .ok_or_else(|| lang.tr_with("launcher.not_an_archive", &[("path", &shown)]))?;
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let sums = path.with_file_name(CHECKSUMS);
    match std::fs::read_to_string(&sums)
        .ok()
        .and_then(|text| expected_sha256(&text, name))
    {
        Some(expected) if !verify_sha256(&bytes, &expected) => {
            return Err(archibald_versions::Error::Checksum.describe(lang));
        }
        Some(_) => {}
        None => eprintln!("{}", lang.tr("launcher.unverified")),
    }
    let manifest = layout.install_archive(&bytes, kind, None).map_err(|e| {
        lang.tr_with(
            "launcher.install_file_failed",
            &[("path", &shown), ("reason", &e.describe(lang))],
        )
    })?;
    println!(
        "{}",
        lang.tr_with(
            "launcher.installed_ok",
            &[("version", &manifest.version.to_string())]
        )
    );
    Ok(())
}

fn uninstall(layout: &Layout, lang: Lang, text: &str) -> Result<(), String> {
    let version = Version::parse(text)
        .map_err(|_| lang.tr_with("launcher.invalid_version", &[("version", text)]))?;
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

fn set_default(layout: &Layout, lang: Lang, text: &str) -> Result<(), String> {
    let mut settings = layout.settings();
    if text == "none" {
        settings.default = None;
    } else {
        let version = Version::parse(text)
            .map_err(|_| lang.tr_with("launcher.invalid_version", &[("version", text)]))?;
        let installed = layout.installed().map_err(|e| e.describe(lang))?;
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
    match update::self_update().map_err(|e| e.describe(lang))? {
        Some(version) => println!(
            "{}",
            lang.tr_with("launcher.updated", &[("version", &version.to_string())])
        ),
        None => println!(
            "{}",
            lang.tr_with("launcher.up_to_date", &[("version", VERSION)])
        ),
    }
    Ok(())
}

use super::*;
use crate::update::{remove_old_files_in, replace_files};
use crate::version_manager::parse_wanted_version;
use archibald_core::Project as Model;
use archibald_store::PinnedVersion;
use std::fs;

fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
}

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

#[test]
fn the_name_says_what_to_start() {
    assert_eq!(Tool::from_executable_name("archibald"), Tool::App);
    assert_eq!(Tool::from_executable_name("ArchiBald"), Tool::App);
    assert_eq!(Tool::from_executable_name("archibald-cli"), Tool::Cli);
    assert_eq!(Tool::from_executable_name("ARCHIBALD-MCP"), Tool::Mcp);
    assert_eq!(
        Tool::from_executable_name("archibald-launcher"),
        Tool::VersionManager
    );
    assert_eq!(
        Tool::from_executable_name("archibald-launcher-gui"),
        Tool::VersionManager
    );
    assert_eq!(Tool::VersionManager.binary(), None);
    let cli = Tool::Cli.binary().unwrap();
    assert!(cli.starts_with("archibald-cli"));
}

#[test]
fn a_leading_plus_names_the_version() {
    let (version, rest) = split_explicit_version(os(&["+0.3.2", "p.archibald"]), None).unwrap();
    assert_eq!(version, Some(v("0.3.2")));
    assert_eq!(rest, os(&["p.archibald"]));
    // La variable n'est lue qu'en l'absence de `+…`.
    let (version, rest) =
        split_explicit_version(os(&["p.archibald"]), Some("0.5.0".into())).unwrap();
    assert_eq!(version, Some(v("0.5.0")));
    assert_eq!(rest, os(&["p.archibald"]));
    let (version, _) = split_explicit_version(os(&["+1.0.0"]), Some("0.5.0".into())).unwrap();
    assert_eq!(version, Some(v("1.0.0")));
    assert_eq!(
        split_explicit_version(os(&[]), Some(String::new()))
            .unwrap()
            .0,
        None
    );
    assert_eq!(
        split_explicit_version(os(&["+0.3"]), None),
        Err(InvalidVersion("0.3".into()))
    );
    assert!(split_explicit_version(os(&[]), Some("abc".into())).is_err());
}

#[test]
fn finds_the_project_among_the_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.archibald");
    let location = Location::Sqlite(path.clone());
    let (mut store, _) = Store::create(&location, &Model::new("p")).unwrap();
    store
        .set_pinned_version(Some(PinnedVersion { major: 0, minor: 3 }))
        .unwrap();
    drop(store);
    // Un fichier existant qui n'est pas un projet, avant le projet : ignoré.
    let other = dir.path().join("sortie.md");
    fs::write(&other, "x").unwrap();
    let args = vec![
        OsString::from("export"),
        other.into_os_string(),
        path.into_os_string(),
    ];
    let project = find_project_requirement(&args, None).unwrap();
    assert_eq!(project.format, archibald_store::FORMAT);
    assert_eq!(project.pin, Some(VersionLine { major: 0, minor: 3 }));
    assert_eq!(
        find_project_requirement(&os(&["--help", "absent.archibald"]), None),
        None
    );
    // Base injoignable : comme sans projet, sans attendre.
    assert_eq!(
        find_project_requirement(&os(&["postgres://u@[::1]:1/d"]), None),
        None
    );
}

fn release(family: ReleaseFamily, version: &str) -> Release {
    Release {
        family,
        version: v(version),
        prerelease: !v(version).pre.is_empty(),
        notes: String::new(),
        page: String::new(),
        assets: Vec::new(),
    }
}

#[test]
fn picks_the_release_that_fills_the_gap() {
    let releases = vec![
        release(ReleaseFamily::Launcher, "9.0.0"),
        release(ReleaseFamily::App, "0.4.0-beta.1"),
        release(ReleaseFamily::App, "0.3.4"),
        release(ReleaseFamily::App, "0.3.3"),
        release(ReleaseFamily::App, "0.2.0"),
    ];
    let pick = |need| find_release(&releases, &need).map(|r| r.version.to_string());
    assert_eq!(
        pick(WantedVersion::Exact(v("0.3.3"))).as_deref(),
        Some("0.3.3")
    );
    assert_eq!(
        pick(WantedVersion::Exact(v("0.4.0-beta.1"))).as_deref(),
        Some("0.4.0-beta.1")
    );
    assert_eq!(
        pick(WantedVersion::Exact(v("9.0.0"))),
        None,
        "le lanceur n'est pas l'application"
    );
    assert_eq!(
        pick(WantedVersion::Line(VersionLine { major: 0, minor: 3 })).as_deref(),
        Some("0.3.4")
    );
    assert_eq!(
        pick(WantedVersion::Line(VersionLine { major: 0, minor: 1 })),
        None
    );
    assert_eq!(pick(WantedVersion::Any).as_deref(), Some("0.3.4"));
    assert_eq!(pick(WantedVersion::Format(9)).as_deref(), Some("0.3.4"));
}

#[test]
fn install_accepts_latest_a_version_or_a_line() {
    assert_eq!(parse_wanted_version("latest"), Some(WantedVersion::Any));
    assert_eq!(
        parse_wanted_version("0.3.2"),
        Some(WantedVersion::Exact(v("0.3.2")))
    );
    assert_eq!(
        parse_wanted_version("0.3"),
        Some(WantedVersion::Line(VersionLine { major: 0, minor: 3 }))
    );
    assert_eq!(parse_wanted_version("0."), None);
    assert_eq!(parse_wanted_version("dernière"), None);
}

#[test]
fn replacing_files_keeps_the_old_ones_aside() {
    let dir = tempfile::tempdir().unwrap();
    let new = dir.path().join("nouveau");
    let here = dir.path().join("ici");
    fs::create_dir_all(&new).unwrap();
    fs::create_dir_all(&here).unwrap();
    fs::write(new.join("archibald"), "2").unwrap();
    fs::write(new.join("archibald-cli"), "2").unwrap();
    fs::write(here.join("archibald"), "1").unwrap();
    replace_files(&new, &here).unwrap();
    assert_eq!(fs::read_to_string(here.join("archibald")).unwrap(), "2");
    assert_eq!(fs::read_to_string(here.join("archibald-cli")).unwrap(), "2");
    assert_eq!(fs::read_to_string(here.join("archibald.old")).unwrap(), "1");
    fs::write(here.join("autre.old"), "x").unwrap();
    remove_old_files_in(&here);
    assert!(!here.join("archibald.old").exists());
    assert!(here.join("autre.old").exists(), "seulement les nôtres");
}

#[test]
fn archives_are_known_by_their_name() {
    use crate::version_manager::archive_kind_from_name;
    use archibald_versions::ArchiveKind;
    use std::path::Path;
    assert_eq!(
        archive_kind_from_name(Path::new("a/ArchiBald-windows-x86_64.zip")),
        Some(ArchiveKind::Zip)
    );
    assert_eq!(
        archive_kind_from_name(Path::new("ArchiBald-linux-x86_64.TAR.GZ")),
        Some(ArchiveKind::TarGz)
    );
    assert_eq!(archive_kind_from_name(Path::new("notes.txt")), None);
}

#[test]
fn a_version_may_ask_for_a_newer_launcher() {
    assert!(is_launcher_recent_enough(&v("0.0.1")));
    assert!(is_launcher_recent_enough(&Version::parse(VERSION).unwrap()));
    assert!(!is_launcher_recent_enough(&v("999.0.0")));
}

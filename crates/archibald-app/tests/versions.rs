//! Un projet d'une autre version d'ArchiBald : mis à jour avec l'accord de l'utilisateur, lu sans
//! être modifié, ou passé en lecture seule quand une version plus récente le prend.

mod common;

use archibald_app::versions::{CURRENT_VERSION, VersionSource};
use archibald_i18n::Lang;
use archibald_store::FORMAT;
use archibald_versions::{
    InstalledVersion, LauncherSettings, Release, ReleaseFamily, Version, VersionError,
};
use common::{App, Options};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::SnapshotResults;
use egui_kittest::kittest::Queryable;
use std::sync::{Arc, Mutex};

const CTRL: Modifiers = Modifiers::COMMAND;

fn system_count(app: &App) -> usize {
    app.stored("Boutique.archibald").systems().count()
}

#[test]
fn an_old_project_is_updated_only_on_request_with_a_copy() {
    let mut shots = SnapshotResults::new();
    let mut app = App::old_shop(Options::default());
    app.until_button("Garder une copie et mettre à jour…");
    assert!(app.harness.state().editor().is_none());
    app.snapshot(&mut shots, "upgrade_fr_light");
    // Rien n'a été touché tant que l'utilisateur n'a pas choisi.
    assert_eq!(app.format("Boutique.archibald"), 3);

    let copy = app.dir.path().join("copie.archibald");
    *app.files.0.lock().unwrap() = Some(copy.clone());
    // L'ouverture tourne en fond, avec son indicateur : attendre l'éditeur, pas le repos.
    app.button("Garder une copie et mettre à jour…").click();
    app.wait_until("project opened", |a| a.harness.state().editor().is_some());
    app.wait_until_idle();
    assert_eq!(app.format("Boutique.archibald"), FORMAT);
    assert_eq!(app.format("copie.archibald"), 3);
    let editor = app.harness.state().editor().unwrap();
    assert_eq!(editor.session.read_only(), None);
}

#[test]
fn an_old_project_can_be_read_then_updated_later() {
    let mut shots = SnapshotResults::new();
    let mut app = App::old_shop(Options {
        lang: Lang::En,
        theme: archibald_app::settings::ThemeChoice::Dark,
        ..Options::default()
    });
    app.until_button("Open read-only");
    app.button("Open read-only").click();
    app.wait_until("project opened", |a| a.harness.state().editor().is_some());
    app.wait_until_idle();
    assert!(app.has("Read-only: this project comes from an older version of ArchiBald"));
    app.snapshot(&mut shots, "read_only_en_dark");

    let before = system_count(&app);
    app.shortcut(CTRL, Key::N);
    assert!(app.has("This project is read-only"));
    assert_eq!(system_count(&app), before);
    assert_eq!(app.format("Boutique.archibald"), 3);

    app.click("Update…");
    app.until_button("Update without a copy");
    app.button("Update without a copy").click();
    app.wait_until("project reopened", |a| {
        a.harness
            .state()
            .editor()
            .is_some_and(|e| e.session.read_only().is_none())
    });
    assert_eq!(app.format("Boutique.archibald"), FORMAT);
}

#[test]
fn a_project_updated_by_a_newer_version_turns_read_only() {
    let mut shots = SnapshotResults::new();
    let mut app = App::shop(Options::default());
    app.set_format(FORMAT + 1);
    app.wait_until("read-only", |a| {
        a.harness
            .state()
            .editor()
            .is_some_and(|e| e.session.read_only().is_some())
    });
    app.wait_until_idle();
    assert!(app.has("Ce projet a été mis à jour par une version plus récente d'ArchiBald"));
    // Sans lanceur, rien pour rouvrir : il faut le faire à la main.
    assert!(!app.has("Rouvrir avec la bonne version"));
    app.snapshot(&mut shots, "newer_fr_light");

    let before = system_count_raw(&app);
    app.shortcut(CTRL, Key::N);
    assert!(app.has("Ce projet est en lecture seule"));
    assert_eq!(system_count_raw(&app), before);
}

/// Le projet est à un format que cette version ne sait plus ouvrir : compté directement.
fn system_count_raw(app: &App) -> i64 {
    let conn = rusqlite::Connection::open(app.dir.path().join("Boutique.archibald")).unwrap();
    conn.query_row("SELECT COUNT(*) FROM systems", [], |r| r.get(0))
        .unwrap()
}

/// Base d'équipe ouverte par son responsable : on propose une fois de la figer sur cette version.
#[test]
fn a_shared_project_is_offered_a_pin_once() {
    let mut shots = SnapshotResults::new();
    let shared = || Options {
        shared: true,
        ..Options::default()
    };
    let mut app = App::shop(shared());
    let line = archibald_app::versions::current_pin().to_string();
    let accept = format!("Figer sur {line}");
    app.until_button(&accept);
    app.snapshot(&mut shots, "pin_fr_light");
    app.click(&accept);
    let location = archibald_store::Location::Sqlite(app.dir.path().join("Boutique.archibald"));
    app.wait_until("pinned", |_| {
        archibald_store::Store::read_info_without_opening(&location)
            .unwrap()
            .pin
            .is_some()
    });
    assert!(app.has(&format!("Projet figé sur ArchiBald {line}")));
    let info = archibald_store::Store::read_info_without_opening(&location).unwrap();
    assert_eq!(info.pin.unwrap().to_string(), line);
    assert!(info.pin_offered);
}

/// Un lanceur imité : ses versions installées, ses réglages, et ce que GitHub publierait.
#[derive(Default)]
struct FakeLauncher {
    installed: Mutex<Vec<InstalledVersion>>,
    settings: Mutex<LauncherSettings>,
    published: Vec<Release>,
}

impl VersionSource for FakeLauncher {
    fn installed(&self) -> Result<Vec<InstalledVersion>, VersionError> {
        Ok(self.installed.lock().unwrap().clone())
    }
    fn settings(&self) -> LauncherSettings {
        self.settings.lock().unwrap().clone()
    }
    fn save_settings(&self, settings: &LauncherSettings) -> Result<(), VersionError> {
        *self.settings.lock().unwrap() = settings.clone();
        Ok(())
    }
    fn published(&self) -> Result<Vec<Release>, VersionError> {
        Ok(self.published.clone())
    }
    fn install(&self, release: &Release) -> Result<Version, VersionError> {
        self.installed.lock().unwrap().push(InstalledVersion {
            version: release.version.clone(),
            format: archibald_store::FORMAT,
        });
        Ok(release.version.clone())
    }
    fn uninstall(&self, version: &Version) -> Result<(), VersionError> {
        self.installed
            .lock()
            .unwrap()
            .retain(|i| i.version != *version);
        Ok(())
    }
}

fn release(version: &str, prerelease: bool) -> Release {
    Release {
        family: ReleaseFamily::App,
        version: Version::parse(version).unwrap(),
        prerelease,
        notes: String::new(),
        page: format!("https://github.com/Gretsok/ArchiBald/releases/tag/v{version}"),
        assets: Vec::new(),
    }
}

/// Une nouvelle mineure s'annonce discrètement à l'accueil, s'installe en fond, puis la fenêtre
/// des versions la montre et permet d'en retirer une autre.
#[test]
fn a_new_version_is_announced_installed_and_managed() {
    let mut shots = SnapshotResults::new();
    let current = Version::parse(CURRENT_VERSION).unwrap();
    let next = format!("{}.{}.0", current.major, current.minor + 1);
    let older = format!("{}.{}.0", current.major + 9, 0);
    let launcher = Arc::new(FakeLauncher {
        published: vec![
            release(&format!("{older}-rc.1"), true),
            release(&next, false),
            release(CURRENT_VERSION, false),
        ],
        ..FakeLauncher::default()
    });
    launcher.installed.lock().unwrap().extend([
        InstalledVersion {
            version: current.clone(),
            format: archibald_store::FORMAT,
        },
        InstalledVersion {
            version: Version::new(0, 0, 9),
            format: 3,
        },
    ]);
    let source: Arc<dyn VersionSource> = launcher.clone();
    let mut app = App::home(Options {
        versions: Some(source),
        ..Options::default()
    });
    let install = format!("Installer la {next}");
    app.until_button(&install);
    assert!(app.has(&format!("ArchiBald {next} est disponible.")));
    app.snapshot(&mut shots, "update_offer_fr_light");
    app.click(&install);
    let done = format!("ArchiBald {next} est installée : elle servira à la prochaine ouverture.");
    app.wait_until("installed", |app| app.has(&done));
    assert_eq!(launcher.installed.lock().unwrap().len(), 3);
    assert!(launcher.settings().last_check_ms.is_some());

    app.menu("Réglages", "Versions d'ArchiBald…");
    app.until_button(&format!("Installer la {older}-rc.1"));
    app.snapshot(&mut shots, "versions_fr_light");

    app.click("Retirer la 0.0.9");
    app.wait_until("removed", |app| app.has("ArchiBald 0.0.9 est retirée."));
    assert_eq!(launcher.installed.lock().unwrap().len(), 2);

    app.harness
        .get_by_role_and_label(Role::CheckBox, "Ouvrir avec la plus récente installée")
        .click();
    app.wait_until_idle();
    app.wait_until("default", |_| launcher.settings().default.is_some());
    assert_eq!(launcher.settings().default, Some(current));
}

#[test]
fn a_crash_is_told_at_the_next_start_and_can_be_reported() {
    let mut shots = SnapshotResults::new();
    let mut app = App::home(Options {
        crash: Some(archibald_app::journal::Crash {
            journal: "/journaux/archibald-1.txt".into(),
            version: "0.4.0".into(),
            place: "crates/archibald-canvas/src/scene.rs:12:9".into(),
        }),
        ..Options::default()
    });
    app.snapshot(&mut shots, "crash_fr_light");
    app.click("Voir le journal");
    let report = app.opened_by_a_click_on("Signaler");
    assert!(report[0].contains("scene.rs:12:9"), "{report:?}");
    app.click("Continuer");
    assert!(!app.has("s'est arrêté brusquement"));
    app.click("Réglages");
    app.click("Journaux de l'application");
    let journals = app.dir.path().join("journaux");
    let opened = app.files.1.lock().unwrap().clone();
    assert_eq!(opened, ["/journaux/archibald-1.txt".into(), journals]);
}

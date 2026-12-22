//! Les versions d'ArchiBald vues de l'application : le lanceur qui l'a démarrée, les versions qu'il
//! a installées, celles qui sont publiées. Tout ce qui lit le disque ou le réseau se fait dans un
//! fil à part ; l'interface ne fait que lire l'état et envoyer des demandes.

use crate::session::worker::InterfaceWaker;
use archibald_versions::{
    InstallFolder, InstalledVersion, LauncherSettings, Platform, Release, ReleaseClient,
    ReleaseFamily, UpdateKind, Version, VersionError, find_updates,
};
use std::{
    io,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

/// Cette version de l'application.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Une recherche des versions publiées par jour, au plus.
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Dossier du lanceur qui a démarré cette version, s'il y en a un et s'il est encore là. Une
/// version démarrée à la main (en développement, ou une archive décompressée) n'en a pas.
pub fn launcher_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os(
        archibald_versions::LAUNCHER_FOLDER_VARIABLE,
    )?);
    dir.is_dir().then_some(dir)
}

/// L'outil du lanceur qui démarre l'application.
fn launcher_app(dir: &Path) -> PathBuf {
    dir.join(format!("archibald{}", std::env::consts::EXE_SUFFIX))
}

/// Rouvre `project` par le lanceur, qui choisit la version qui sait l'ouvrir. Rend la main dès que
/// le lanceur est démarré.
pub fn reopen_with_launcher(dir: &Path, project: &Path) -> io::Result<()> {
    Command::new(launcher_app(dir)).arg(project).spawn()?;
    Ok(())
}

/// La ligne de cette version (majeure et mineure), sur laquelle un projet peut être figé.
pub fn current_pin() -> archibald_store::PinnedVersion {
    archibald_store::PinnedVersion {
        major: parse_part(env!("CARGO_PKG_VERSION_MAJOR")),
        minor: parse_part(env!("CARGO_PKG_VERSION_MINOR")),
    }
}

/// Cargo donne toujours un nombre ici ; 0 ne servirait qu'à un numéro de version invalide.
fn parse_part(text: &str) -> u64 {
    text.parse().unwrap_or(0)
}

/// Ce que l'application fait des versions : celles du lanceur, ou une imitation dans les tests.
/// Chaque méthode peut être lente (disque, réseau) : jamais appelée depuis l'interface.
pub trait VersionSource: Send + Sync {
    fn installed(&self) -> Result<Vec<InstalledVersion>, VersionError>;
    fn settings(&self) -> LauncherSettings;
    fn save_settings(&self, settings: &LauncherSettings) -> Result<(), VersionError>;
    /// Les versions de l'application publiées pour ce système, de la plus récente à la plus
    /// ancienne.
    fn published(&self) -> Result<Vec<Release>, VersionError>;
    /// Télécharge, vérifie et installe ; rend la version installée.
    fn install(&self, release: &Release) -> Result<Version, VersionError>;
    fn uninstall(&self, version: &Version) -> Result<(), VersionError>;
}

/// Les versions installées par le lanceur, et celles publiées sur GitHub.
pub struct LauncherVersions {
    layout: InstallFolder,
}

impl LauncherVersions {
    /// Seulement si un lanceur a démarré l'application : sans lui, ces versions ne serviraient à
    /// rien.
    pub fn from_env() -> Option<Self> {
        launcher_dir()?;
        Some(Self {
            layout: InstallFolder::from_env().ok()?,
        })
    }
}

impl VersionSource for LauncherVersions {
    fn installed(&self) -> Result<Vec<InstalledVersion>, VersionError> {
        self.layout.installed_versions()
    }
    fn settings(&self) -> LauncherSettings {
        self.layout.settings()
    }
    fn save_settings(&self, settings: &LauncherSettings) -> Result<(), VersionError> {
        self.layout.save_settings(settings)
    }
    fn published(&self) -> Result<Vec<Release>, VersionError> {
        let platform = Platform::current();
        let releases = ReleaseClient::new().fetch_releases()?;
        Ok(releases
            .into_iter()
            .filter(|r| r.family == ReleaseFamily::App)
            .filter(|r| platform.is_some_and(|p| r.archive(p).is_some()))
            .collect())
    }
    fn install(&self, release: &Release) -> Result<Version, VersionError> {
        let platform =
            Platform::current().ok_or_else(|| VersionError::NoArchive(release.version.clone()))?;
        Ok(ReleaseClient::new()
            .install(&self.layout, release, platform)?
            .version)
    }
    fn uninstall(&self, version: &Version) -> Result<(), VersionError> {
        self.layout.uninstall(version)
    }
}

/// Ce qu'un fil de fond rapporte.
enum Reply {
    Loaded {
        installed: Vec<InstalledVersion>,
        settings: LauncherSettings,
    },
    /// Recherche du jour : la version à proposer, s'il y en a une.
    Checked(Option<Release>),
    Published(Result<Vec<Release>, VersionError>),
    Installed(Result<Version, VersionError>),
    Uninstalled(Result<Version, VersionError>),
    Saved(Result<(), VersionError>),
}

/// Le résultat de la dernière action demandée, à montrer.
#[derive(Debug)]
pub enum VersionOutcome {
    Installed(Version),
    Uninstalled(Version),
    Failed(VersionError),
}

/// L'état des versions, tenu à jour par des fils de fond.
pub struct VersionManager {
    source: Option<Arc<dyn VersionSource>>,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
    wake: InterfaceWaker,
    pub installed: Vec<InstalledVersion>,
    pub settings: LauncherSettings,
    pub loaded: bool,
    /// Versions publiées, une fois demandées.
    pub published: Option<Vec<Release>>,
    pub fetching: bool,
    /// Version proposée d'elle-même (bandeau), jusqu'à ce qu'on l'écarte.
    pub offer: Option<Release>,
    /// Installation ou retrait en cours.
    pub busy: Option<Version>,
    pub outcome: Option<VersionOutcome>,
}

impl VersionManager {
    pub fn new(source: Option<Arc<dyn VersionSource>>, wake: InterfaceWaker) -> Self {
        let (tx, rx) = channel();
        Self {
            source,
            tx,
            rx,
            wake,
            installed: Vec::new(),
            settings: LauncherSettings::default(),
            loaded: false,
            published: None,
            fetching: false,
            offer: None,
            busy: None,
            outcome: None,
        }
    }

    /// Démarré par un lanceur : il y a des versions à gérer.
    pub fn is_available(&self) -> bool {
        self.source.is_some()
    }

    fn spawn(&self, work: impl FnOnce(&dyn VersionSource) -> Vec<Reply> + Send + 'static) -> bool {
        let Some(source) = self.source.clone() else {
            return false;
        };
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let run = move || {
            for reply in work(source.as_ref()) {
                // L'application a pu se fermer entre-temps.
                let _ = tx.send(reply);
            }
            wake();
        };
        thread::Builder::new()
            .name("archibald-versions".to_owned())
            .spawn(run)
            .is_ok()
    }

    /// Au démarrage : lit les versions installées et, si c'est le moment, cherche une nouvelle
    /// version à proposer. Une recherche qui échoue ne dérange personne : elle sera refaite.
    pub fn load_and_check_for_update(&mut self, now_ms: i64) {
        self.spawn(move |source| {
            let installed = source.installed().unwrap_or_default();
            let mut settings = source.settings();
            let mut replies = Vec::new();
            let due = settings
                .last_check_ms
                .is_none_or(|last| now_ms - last >= DAY_MS);
            if settings.check_updates
                && due
                && let Ok(published) = source.published()
            {
                settings.last_check_ms = Some(now_ms);
                let _ = source.save_settings(&settings);
                replies.push(Reply::Checked(best_offer(&installed, &published)));
                replies.push(Reply::Published(Ok(published)));
            }
            replies.insert(
                0,
                Reply::Loaded {
                    installed,
                    settings,
                },
            );
            replies
        });
    }

    /// Les versions publiées, pour la fenêtre des versions.
    pub fn fetch_published(&mut self) {
        if self.fetching {
            return;
        }
        self.fetching = self.spawn(|source| vec![Reply::Published(source.published())]);
    }

    pub fn install(&mut self, release: Release) {
        if self.busy.is_some() {
            return;
        }
        let version = release.version.clone();
        let started = self.spawn(move |source| {
            let result = source.install(&release);
            vec![Reply::Installed(result), read_installed(source)]
        });
        if started {
            self.busy = Some(version);
            self.outcome = None;
        }
    }

    pub fn uninstall(&mut self, version: Version) {
        if self.busy.is_some() || version.to_string() == CURRENT_VERSION {
            return;
        }
        let removed = version.clone();
        let started = self.spawn(move |source| {
            let result = source.uninstall(&removed).map(|()| removed.clone());
            let mut settings = source.settings();
            // La version par défaut retirée : la plus récente installée prend sa place.
            if settings.default.as_ref() == Some(&removed) {
                settings.default = None;
                let _ = source.save_settings(&settings);
            }
            vec![Reply::Uninstalled(result), read_installed(source)]
        });
        if started {
            self.busy = Some(version);
            self.outcome = None;
        }
    }

    /// Change les réglages partagés avec le lanceur (version par défaut, recherche quotidienne).
    pub fn change_settings(&mut self, change: impl FnOnce(&mut LauncherSettings)) {
        change(&mut self.settings);
        let settings = self.settings.clone();
        self.spawn(move |source| vec![Reply::Saved(source.save_settings(&settings))]);
    }

    pub fn dismiss_offer(&mut self) {
        self.offer = None;
    }

    /// Met à jour l'état avec ce que les fils ont rapporté.
    pub fn apply_replies(&mut self) {
        while let Ok(reply) = self.rx.try_recv() {
            match reply {
                Reply::Loaded {
                    installed,
                    settings,
                } => {
                    self.installed = installed;
                    self.settings = settings;
                    self.loaded = true;
                }
                Reply::Checked(offer) => self.offer = offer,
                Reply::Published(result) => {
                    self.fetching = false;
                    match result {
                        Ok(published) => self.published = Some(published),
                        Err(error) => self.outcome = Some(VersionOutcome::Failed(error)),
                    }
                }
                Reply::Installed(result) => {
                    if let Ok(version) = &result {
                        self.offer.take_if(|o| o.version == *version);
                    }
                    self.finish(result.map(VersionOutcome::Installed));
                }
                Reply::Uninstalled(result) => self.finish(result.map(VersionOutcome::Uninstalled)),
                Reply::Saved(Err(error)) => self.outcome = Some(VersionOutcome::Failed(error)),
                Reply::Saved(Ok(())) => {}
            }
        }
    }

    /// L'installation ou le retrait en cours est terminé.
    fn finish(&mut self, result: Result<VersionOutcome, VersionError>) {
        self.busy = None;
        self.outcome = Some(result.unwrap_or_else(VersionOutcome::Failed));
    }

    /// Versions publiées pas encore installées, de la plus récente à la plus ancienne.
    pub fn installable(&self) -> Vec<&Release> {
        let Some(published) = &self.published else {
            return Vec::new();
        };
        published
            .iter()
            .filter(|r| !self.installed.iter().any(|i| i.version == r.version))
            .collect()
    }
}

fn read_installed(source: &dyn VersionSource) -> Reply {
    Reply::Loaded {
        installed: source.installed().unwrap_or_default(),
        settings: source.settings(),
    }
}

/// La version à proposer d'elle-même : la plus récente des propositions (correctif d'une lignée
/// installée, ou nouvelle mineure). Jamais de majeure ni de préversion.
fn best_offer(installed: &[InstalledVersion], published: &[Release]) -> Option<Release> {
    let mut versions: Vec<Version> = installed.iter().map(|i| i.version.clone()).collect();
    // Celle-ci compte comme installée, même lancée hors du dossier des versions.
    if let Ok(current) = Version::parse(CURRENT_VERSION) {
        versions.push(current);
    }
    find_updates(&versions, published, false)
        .into_iter()
        .filter(|o| matches!(o.kind, UpdateKind::Patch | UpdateKind::Minor))
        .map(|o| o.release)
        .max_by(|a, b| a.version.cmp(&b.version))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn release(text: &str) -> Release {
        Release {
            family: ReleaseFamily::App,
            version: v(text),
            prerelease: false,
            notes: String::new(),
            page: String::new(),
            assets: Vec::new(),
        }
    }

    #[derive(Default)]
    struct Fake {
        installed: Mutex<Vec<InstalledVersion>>,
        settings: Mutex<LauncherSettings>,
        published: Vec<Release>,
        checks: Mutex<usize>,
    }

    impl VersionSource for Fake {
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
            *self.checks.lock().unwrap() += 1;
            Ok(self.published.clone())
        }
        fn install(&self, release: &Release) -> Result<Version, VersionError> {
            self.installed.lock().unwrap().push(InstalledVersion {
                version: release.version.clone(),
                format: 4,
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

    fn updates(fake: &Arc<Fake>) -> VersionManager {
        let source: Arc<dyn VersionSource> = fake.clone();
        VersionManager::new(Some(source), Arc::new(|| {}))
    }

    fn until(updates: &mut VersionManager, done: impl Fn(&VersionManager) -> bool) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            updates.apply_replies();
            if done(updates) {
                return;
            }
            thread::sleep(Duration::from_millis(2));
        }
        panic!("timeout");
    }

    fn current_minor_plus(n: u64) -> String {
        let current = v(CURRENT_VERSION);
        format!("{}.{}.0", current.major, current.minor + n)
    }

    #[test]
    fn a_newer_minor_is_offered_once_a_day() {
        let next = current_minor_plus(1);
        let fake = Arc::new(Fake {
            published: vec![release(&next), release(CURRENT_VERSION)],
            ..Fake::default()
        });
        let mut first = updates(&fake);
        first.load_and_check_for_update(10 * DAY_MS);
        until(&mut first, |u| u.loaded && u.offer.is_some());
        assert_eq!(first.offer.as_ref().unwrap().version, v(&next));
        assert_eq!(fake.settings().last_check_ms, Some(10 * DAY_MS));

        // Le même jour : pas de nouvelle recherche, donc rien à proposer.
        let mut again = updates(&fake);
        again.load_and_check_for_update(10 * DAY_MS + 1000);
        until(&mut again, |u| u.loaded);
        assert!(again.offer.is_none());
        assert_eq!(*fake.checks.lock().unwrap(), 1);
    }

    #[test]
    fn nothing_is_looked_up_when_checks_are_off_or_without_launcher() {
        let fake = Arc::new(Fake {
            published: vec![release(&current_minor_plus(1))],
            ..Fake::default()
        });
        fake.settings.lock().unwrap().check_updates = false;
        let mut off = updates(&fake);
        off.load_and_check_for_update(10 * DAY_MS);
        until(&mut off, |u| u.loaded);
        assert!(off.offer.is_none());
        assert_eq!(*fake.checks.lock().unwrap(), 0);

        let mut alone = VersionManager::new(None, Arc::new(|| {}));
        alone.load_and_check_for_update(10 * DAY_MS);
        alone.fetch_published();
        assert!(!alone.is_available());
        assert!(!alone.fetching);
    }

    #[test]
    fn installing_the_offer_clears_it_and_lists_the_version() {
        let next = current_minor_plus(1);
        let fake = Arc::new(Fake {
            published: vec![release(&next)],
            ..Fake::default()
        });
        let mut updates = updates(&fake);
        updates.load_and_check_for_update(10 * DAY_MS);
        until(&mut updates, |u| u.offer.is_some());
        let offer = updates.offer.clone().unwrap();
        updates.install(offer);
        assert_eq!(updates.busy, Some(v(&next)));
        until(&mut updates, |u| u.busy.is_none() && u.installed.len() == 1);
        assert!(updates.offer.is_none());
        assert!(
            matches!(updates.outcome, Some(VersionOutcome::Installed(ref w)) if *w == v(&next))
        );
        assert!(updates.installable().is_empty());
    }

    #[test]
    fn removing_the_default_version_falls_back_to_the_newest() {
        let old = v("0.0.1");
        let fake = Arc::new(Fake::default());
        fake.installed.lock().unwrap().push(InstalledVersion {
            version: old.clone(),
            format: 3,
        });
        fake.settings.lock().unwrap().default = Some(old.clone());
        let mut updates = updates(&fake);
        updates.load_and_check_for_update(0);
        until(&mut updates, |u| u.loaded);
        updates.uninstall(old.clone());
        until(&mut updates, |u| u.busy.is_none() && u.installed.is_empty());
        assert_eq!(fake.settings().default, None);
        assert_eq!(updates.settings.default, None);

        // La version qui tourne ne se retire pas.
        updates.uninstall(v(CURRENT_VERSION));
        assert!(updates.busy.is_none());
    }

    #[test]
    fn prereleases_and_majors_are_never_offered() {
        let current = v(CURRENT_VERSION);
        let mut pre = release(&current_minor_plus(1));
        pre.prerelease = true;
        let major = release(&format!("{}.0.0", current.major + 1));
        assert_eq!(best_offer(&[], &[pre, major]), None);
    }
}

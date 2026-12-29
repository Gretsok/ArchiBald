//! L'application complète dans un harnais, sur de vraies bases SQLite temporaires.
#![allow(dead_code, reason = "each test file uses its own part")]

pub mod ai;
pub mod demo;
mod gpu;

use archibald_app::{
    action::Action,
    app::{ArchiBald, Services},
    files::FileDialogs,
    session::{
        backend::{
            Backend, Connector, Failure, FailureKind, Opened, ReviewedTransaction, StoreConnector,
        },
        worker::StoreTiming,
    },
    settings::{Motion, Settings, ThemeChoice},
};
use archibald_core::{ChangeSet, Project};
use archibald_i18n::Lang;
use archibald_opened_files::OpenedFiles;
use archibald_sound::{Cue, Sound, SoundOutput, SoundSettings};
use archibald_store::{
    ChangeCounters, Location, LoggedCommit, ProjectAtRevision, Revision, RevisionChange, Signature,
    Store, Transaction, TransactionId, TransactionSnapshot,
};
use egui::accesskit::Role;
use egui_kittest::{
    Harness, Node, SnapshotResults,
    kittest::{NodeT, Queryable},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Horloge des tests : part de sa première lecture et n'avance que d'une milliseconde par
/// lecture. Les dates relatives (« à l'instant », « il y a 12 min ») ne dépendent ainsi pas de la
/// vitesse de la machine : sur une CI chargée, un test peut durer des minutes. Deux lectures
/// restent ordonnées, et ce que la base date avec la vraie horloge, plus tard, compte comme
/// présent.
pub fn now_ms() -> i64 {
    static START: OnceLock<i64> = OnceLock::new();
    static TICKS: AtomicI64 = AtomicI64::new(0);
    let start = *START.get_or_init(|| {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        i64::try_from(now.as_millis()).unwrap()
    });
    start + TICKS.fetch_add(1, Ordering::Relaxed)
}

/// Dialogues de fichiers simulés : renvoient le chemin préparé par le test.
#[derive(Clone, Default)]
pub struct FakeFiles(
    pub Arc<Mutex<Option<PathBuf>>>,
    /// Ce que le système aurait ouvert.
    pub Arc<Mutex<Vec<PathBuf>>>,
);

impl FileDialogs for FakeFiles {
    fn pick_project_to_open(&mut self, _: &str, _: &eframe::Frame) -> Option<PathBuf> {
        self.0.lock().unwrap().take()
    }
    fn pick_save_path(&mut self, _: &str, _: &Path, _: &eframe::Frame) -> Option<PathBuf> {
        self.0.lock().unwrap().take()
    }
    fn open(&mut self, path: &Path) -> std::io::Result<()> {
        self.1.lock().unwrap().push(path.to_owned());
        Ok(())
    }
}

/// Retient ce qui aurait été entendu : jamais de vrai son pendant les tests.
#[derive(Clone, Default)]
pub struct Recorder {
    played: Arc<Mutex<Vec<Sound>>>,
    tuning: Arc<Mutex<Option<SoundSettings>>>,
}

impl SoundOutput for Recorder {
    fn play(&self, sound: Sound) {
        self.played.lock().unwrap().push(sound);
    }
    fn apply_settings(&self, tuning: SoundSettings) {
        *self.tuning.lock().unwrap() = Some(tuning);
    }
}

/// Un vrai projet d'un format plus ancien, ou le numéro d'un format plus récent.
fn set_format(path: &Path, format: i64) {
    if format < archibald_store::FORMAT {
        archibald_store::rewrite_sqlite_at_format(path, format).unwrap();
        return;
    }
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute("UPDATE schema_version SET version = ?1", [format])
        .unwrap();
}

/// Vraie base dont les écritures échouent à la demande.
struct Breakable {
    broken: Arc<AtomicBool>,
    /// Se présente comme une base d'équipe, ce qu'un fichier de test ne peut pas être.
    shared: bool,
}

struct BreakableStore {
    inner: Box<dyn Backend>,
    broken: Arc<AtomicBool>,
    shared: bool,
}

impl BreakableStore {
    fn check(&self) -> Result<(), Failure> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(Failure {
                kind: FailureKind::Other,
                detail: "disk full".into(),
            });
        }
        Ok(())
    }
}

impl Breakable {
    fn wrap(&self, (inner, snapshot): Opened) -> Opened {
        let broken = self.broken.clone();
        let shared = self.shared;
        (
            Box::new(BreakableStore {
                inner,
                broken,
                shared,
            }),
            snapshot,
        )
    }
}

impl Connector for Breakable {
    fn open(&self, location: &Location) -> Result<Opened, Failure> {
        StoreConnector.open(location).map(|o| self.wrap(o))
    }
    fn create(&self, location: &Location, project: &Project) -> Result<Opened, Failure> {
        StoreConnector
            .create(location, project)
            .map(|o| self.wrap(o))
    }
    fn open_read_only(&self, location: &Location) -> Result<Opened, Failure> {
        StoreConnector
            .open_read_only(location)
            .map(|o| self.wrap(o))
    }
    fn upgrade(&self, location: &Location, backup: Option<&Path>) -> Result<Opened, Failure> {
        StoreConnector
            .upgrade(location, backup)
            .map(|o| self.wrap(o))
    }
}

impl Backend for BreakableStore {
    fn read_project(&mut self) -> Result<ProjectAtRevision, Failure> {
        self.inner.read_project()
    }
    fn read_change_counters(&mut self) -> Result<ChangeCounters, Failure> {
        self.inner.read_change_counters()
    }
    fn commit_to_main(
        &mut self,
        expected: Option<Revision>,
        changes: &ChangeSet,
        by: &Signature,
    ) -> Result<RevisionChange, Failure> {
        self.check()?;
        self.inner.commit_to_main(expected, changes, by)
    }
    fn history(&mut self, before: Option<i64>, limit: usize) -> Result<Vec<LoggedCommit>, Failure> {
        self.inner.history(before, limit)
    }
    fn begin_transaction(&mut self, by: &Signature) -> Result<TransactionSnapshot, Failure> {
        self.inner.begin_transaction(by)
    }
    fn list_transactions(&mut self) -> Result<Vec<Transaction>, Failure> {
        self.inner.list_transactions()
    }
    fn read_transaction(&mut self, id: TransactionId) -> Result<TransactionSnapshot, Failure> {
        self.inner.read_transaction(id)
    }
    fn commit_to_transaction(
        &mut self,
        to: ReviewedTransaction,
        changes: &ChangeSet,
        by: &Signature,
    ) -> Result<Transaction, Failure> {
        self.check()?;
        self.inner.commit_to_transaction(to, changes, by)
    }
    fn discard_transaction(&mut self, id: TransactionId) -> Result<(), Failure> {
        self.inner.discard_transaction(id)
    }
    fn apply_transaction(
        &mut self,
        reviewed: ReviewedTransaction,
        expected: Revision,
        merged: &ChangeSet,
        by: &Signature,
    ) -> Result<RevisionChange, Failure> {
        self.inner.apply_transaction(reviewed, expected, merged, by)
    }
    fn is_shared(&self) -> bool {
        self.shared || self.inner.is_shared()
    }
    fn read_info(&mut self) -> Result<archibald_store::ProjectInfo, Failure> {
        self.inner.read_info()
    }
    fn is_maintainer(&mut self) -> Result<bool, Failure> {
        self.inner.is_maintainer()
    }
    fn answer_pin(&mut self, pin: Option<archibald_store::PinnedVersion>) -> Result<(), Failure> {
        self.inner.answer_pin(pin)
    }
}

pub struct Options {
    pub lang: Lang,
    pub theme: ThemeChoice,
    pub size: [f32; 2],
    pub ui_scale: u16,
    /// Réglages de départ, complétés par les champs ci-dessus.
    pub settings: Settings,
    /// Le projet se présente comme une base d'équipe (PostgreSQL).
    pub shared: bool,
    /// Aucun réglage n'a encore été choisi : l'application demande si elle garde les sons.
    pub first_launch: bool,
    /// Le lancement précédent a planté.
    pub crash: Option<archibald_app::journal::Crash>,
    /// Versions d'un lanceur imité ; sans elles, l'application a été démarrée seule.
    pub versions: Option<Arc<dyn archibald_app::versions::VersionSource>>,
    /// Le projet contient exprès des écritures que nos polices ne dessinent pas.
    pub foreign_scripts: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            lang: Lang::Fr,
            theme: ThemeChoice::Light,
            size: [1280.0, 800.0],
            ui_scale: 100,
            // Les captures montrent chaque chose à sa place. Animations activées, le graphe fait
            // couler sans fin le trajet des changements d'une transaction : l'interface ne serait
            // jamais au repos.
            settings: Settings {
                motion: Motion::Reduced,
                // Une IA qui écrit n'emmène pas ailleurs les tests qui parlent d'autre chose.
                follow_ai: false,
                ..Settings::default()
            },
            shared: false,
            first_launch: false,
            crash: None,
            versions: None,
            foreign_scripts: false,
        }
    }
}

pub struct App {
    pub harness: Harness<'static, ArchiBald>,
    pub dir: tempfile::TempDir,
    pub files: FakeFiles,
    pub broken: Arc<AtomicBool>,
    pub sounds: Recorder,
    /// Pour jouer le système qui demande d'ouvrir un fichier.
    pub opened_files: OpenedFiles,
}

impl App {
    pub fn home(options: Options) -> Self {
        Self::launch(options, None, false)
    }

    /// Ouvre la boutique de démonstration.
    pub fn shop(options: Options) -> Self {
        Self::launch(options, Some(demo::shop()), false)
    }

    /// Ouvre le projet donné.
    pub fn open(options: Options, project: Project) -> Self {
        Self::launch(options, Some(project), false)
    }

    /// Ouvre la boutique, enregistrée par une version plus ancienne (format 3) : l'application
    /// demande quoi faire avant de l'ouvrir.
    pub fn old_shop(options: Options) -> Self {
        Self::launch(options, Some(demo::shop()), true)
    }

    /// Ce que ferait une autre version d'ArchiBald : changer le format du projet ouvert.
    pub fn set_format(&self, format: i64) {
        set_format(&self.dir.path().join("Boutique.archibald"), format);
    }

    pub fn format(&self, file: &str) -> i64 {
        let location = Location::Sqlite(self.dir.path().join(file));
        Store::read_info_without_opening(&location).unwrap().format
    }

    fn launch(options: Options, project: Option<Project>, old: bool) -> Self {
        // L'horloge part avant que la base ne date quoi que ce soit.
        now_ms();
        let dir = tempfile::tempdir().unwrap();
        let settings_path = dir.path().join("settings.toml");
        let settings = Settings {
            lang: Some(options.lang),
            theme: options.theme,
            ui_scale: options.ui_scale,
            sound_question_answered: !options.first_launch,
            ..options.settings
        };
        settings.save(&settings_path).unwrap();
        let path = project.map(|project| {
            let path = dir.path().join("Boutique.archibald");
            Store::create(&Location::Sqlite(path.clone()), &project).unwrap();
            if old {
                set_format(&path, 3);
            }
            path
        });
        let files = FakeFiles::default();
        let broken = Arc::new(AtomicBool::new(false));
        let sounds = Recorder::default();
        let opened_files = OpenedFiles::default();
        let services = Services {
            connector: Arc::new(Breakable {
                broken: broken.clone(),
                shared: options.shared,
            }),
            files: Box::new(files.clone()),
            timing: StoreTiming {
                poll: Duration::from_millis(40),
                ..StoreTiming::default()
            },
            settings_path: Some(settings_path),
            now_ms,
            ai_server: Some(dir.path().join("archibald-mcp.exe")),
            author: "Camille".into(),
            launcher: None,
            versions: options.versions.clone(),
            sound: Box::new(sounds.clone()),
            opened_files: opened_files.clone(),
            journals: Some(dir.path().join("journaux")),
            crash: options.crash,
        };
        let theme = match options.theme {
            ThemeChoice::Dark => egui::Theme::Dark,
            _ => egui::Theme::Light,
        };
        let opens = path.is_some() && !old;
        let start = path.map(Location::Sqlite);
        let mut builder = Harness::builder();
        if options.foreign_scripts {
            builder = builder.allow_missing_glyphs();
        }
        let harness = builder
            .with_size(options.size)
            // Proche du temps réel que prend une image de `until` : avec le pas d'origine (250 ms),
            // les messages s'effaçaient avant qu'une base un peu lente ait répondu.
            .with_step_dt(0.01)
            .with_max_steps(400)
            .with_theme(theme)
            .renderer(gpu::renderer())
            .build_eframe(move |cc| ArchiBald::new(&cc.egui_ctx, services, start));
        let mut app = Self {
            harness,
            dir,
            files,
            broken,
            sounds,
            opened_files,
        };
        if opens {
            app.wait_until("project opened", |app| {
                app.harness.state().editor().is_some()
            });
        }
        app.wait_until_idle();
        app
    }

    /// Laisse l'interface et le fil de la base finir.
    pub fn wait_until_idle(&mut self) {
        // Les événements en attente (un clic) peuvent ouvrir un projet. L'indicateur d'ouverture
        // redessine sans fin : `run` épuiserait ses images avant que la base ait répondu, d'autant
        // plus vite que les tests tournent en parallèle.
        self.harness.run_steps(3);
        for _ in 0..1000 {
            if !self.harness.state().is_opening() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
            self.harness.step();
        }
        self.harness.run();
        for _ in 0..200 {
            let editor = self.harness.state().editor();
            let waiting = editor.is_some_and(|e| {
                e.session.status() == archibald_app::session::SyncStatus::Saving
                    || !e.session.has_current_findings()
            });
            if !waiting {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
            self.harness.step();
        }
        self.harness.run();
    }

    /// Fait dans l'éditeur ce que demanderait un bouton ou un raccourci.
    #[track_caller]
    pub fn perform(&mut self, action: Action) {
        let lang = self.harness.state().settings().lang();
        let editor = self.harness.state_mut().editor_mut().unwrap();
        assert!(editor.perform(action, lang).is_none());
    }

    #[track_caller]
    pub fn perform_and_wait(&mut self, action: Action) {
        self.perform(action);
        self.wait_until_idle();
    }

    #[track_caller]
    pub fn wait_until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..1000 {
            self.harness.step();
            if done(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out waiting for: {what}");
    }

    /// Ce qui s'est entendu depuis le dernier appel, sans les petits sons des gestes de la souris
    /// (sélection, prise, crans, clics) : leurs propres tests les vérifient.
    pub fn take_cues(&mut self) -> Vec<Cue> {
        let small = [
            Cue::Select,
            Cue::Lift,
            Cue::Tick,
            Cue::Press,
            Cue::Field,
            Cue::Toggle,
            Cue::Confirm,
        ];
        let mut cues = self.take_all_cues();
        cues.retain(|c| !small.contains(c));
        cues
    }

    pub fn take_all_cues(&mut self) -> Vec<Cue> {
        let played = std::mem::take(&mut *self.sounds.played.lock().unwrap());
        played.into_iter().map(|s| s.cue).collect()
    }

    pub fn tuning(&self) -> SoundSettings {
        self.sounds.tuning.lock().unwrap().unwrap()
    }

    pub fn project(&self) -> &Project {
        self.harness.state().editor().unwrap().session.project()
    }

    /// Ce qui est vraiment sur le disque.
    pub fn stored(&self, file: &str) -> Project {
        let location = Location::Sqlite(self.dir.path().join(file));
        // Sans le modifier, quel que soit son format.
        Store::open_read_only(&location).unwrap().1.project
    }

    /// Attend un bouton précis. Pour une fenêtre qui lit la base, c'est le seul signe sûr : un texte
    /// peut déjà se trouver derrière elle, dans le graphe.
    #[track_caller]
    pub fn until_button(&mut self, name: &str) {
        self.wait_until(name, |app| {
            app.harness
                .query_by_role_and_label(Role::Button, name)
                .is_some()
        });
    }

    #[track_caller]
    pub fn button<'a>(&'a self, name: &'a str) -> Node<'a> {
        self.harness.get_by_role_and_label(Role::Button, name)
    }

    #[track_caller]
    pub fn click(&mut self, name: &str) {
        self.button(name).click();
        self.wait_until_idle();
    }

    /// Les adresses que ce bouton fait ouvrir par le système.
    #[track_caller]
    pub fn opened_by_a_click_on(&mut self, name: &str) -> Vec<String> {
        self.button(name).click();
        self.harness.step();
        let commands = &self.harness.output().platform_output.commands;
        let opened = commands.iter().filter_map(|c| match c {
            egui::OutputCommand::OpenUrl(open) => Some(open.url.clone()),
            _ => None,
        });
        opened.collect()
    }

    #[track_caller]
    pub fn menu(&mut self, menu: &str, item: &str) {
        self.click(menu);
        self.click(item);
    }

    /// Bouton dont le nom contient ce texte.
    #[track_caller]
    pub fn click_containing(&mut self, text: &str) {
        let mut buttons = self.harness.query_all_by(|n| {
            n.role() == Role::Button && n.label().is_some_and(|l| l.contains(text))
        });
        let button = buttons.next().unwrap_or_else(|| panic!("no button {text}"));
        button.click();
        drop(buttons);
        self.wait_until_idle();
    }

    /// Premier choix dont le nom commence ainsi.
    #[track_caller]
    pub fn choose(&mut self, text: &str) {
        let mut choices = self.harness.query_all_by(|n| {
            n.role() == Role::RadioButton && n.label().is_some_and(|l| l.starts_with(text))
        });
        choices
            .next()
            .unwrap_or_else(|| panic!("no choice {text}"))
            .click();
        drop(choices);
        self.wait_until_idle();
    }

    pub fn is_disabled(&self, name: &str) -> bool {
        self.button(name).accesskit_node().is_disabled()
    }

    pub fn in_transaction(&self) -> bool {
        let editor = self.harness.state().editor();
        editor.is_some_and(|e| e.session.transaction().is_some())
    }

    /// Remplace le contenu d'un champ, sans le valider.
    #[track_caller]
    pub fn fill(&mut self, label: &str, text: &str) {
        self.field(label).click();
        self.harness.run();
        self.harness
            .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        self.field(label).type_text(text);
        self.harness.run();
    }

    #[track_caller]
    pub fn field<'a>(&'a self, label: &'a str) -> Node<'a> {
        self.harness
            .get_all_by_label(label)
            .find(|n| {
                matches!(
                    n.accesskit_node().role(),
                    Role::TextInput | Role::MultilineTextInput | Role::PasswordInput
                )
            })
            .unwrap_or_else(|| panic!("no text field {label}"))
    }

    pub fn key(&mut self, key: egui::Key) {
        self.harness.key_press(key);
        self.wait_until_idle();
    }

    pub fn shortcut(&mut self, modifiers: egui::Modifiers, key: egui::Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.wait_until_idle();
    }

    /// Va à un élément par la recherche, comme un utilisateur.
    pub fn go_to(&mut self, name: &str) {
        self.shortcut(egui::Modifiers::COMMAND, egui::Key::P);
        let search = self
            .harness
            .state()
            .settings()
            .lang()
            .tr("picker.search_title");
        self.field(search).type_text(name);
        self.wait_until_idle();
        self.key(egui::Key::Enter);
    }

    pub fn has(&self, text: &str) -> bool {
        self.harness
            .query_all_by_label_contains(text)
            .next()
            .is_some()
    }

    pub fn snapshot(&mut self, shots: &mut SnapshotResults, name: &str) {
        self.snapshot_without(shots, name, &[]);
    }

    /// Cache aussi ce qui change à chaque exécution.
    pub fn snapshot_without(
        &mut self,
        shots: &mut SnapshotResults,
        name: &str,
        hidden: &[egui::Rect],
    ) {
        self.wait_until_idle();
        // Sans pointeur ni curseur clignotant dans l'image.
        self.harness.remove_cursor();
        self.harness.run();
        for rect in hidden {
            self.harness.mask(*rect);
        }
        // Tolère le lissage d'un glyphe qui varie avec l'ordre de remplissage de l'atlas de
        // police (quelques pixels à peine plus clairs), pas un texte ni un trait déplacé.
        let options = egui_kittest::SnapshotOptions::new()
            .threshold(1.5)
            .max_failed_pixels(16);
        self.harness.snapshot_options(name, &options);
        shots.extend(self.harness.take_snapshot_results());
    }
}

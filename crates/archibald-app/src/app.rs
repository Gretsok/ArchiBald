//! L'application : écran courant, réglages, ouverture et fermeture des projets.

use crate::{
    action::Action,
    ai_link,
    crash_dialog::show_crash_dialog,
    dialog,
    files::{FileDialogs, NativeFileDialogs},
    journal::{Crash, variant_name},
    motion,
    screens::home::backup_path,
    screens::{
        editor::{Editor, EditorEnv},
        home::{Home, HomeEnv},
    },
    session::{
        Opening, OpeningState, Session,
        backend::{Connector, FailureKind, StoreConnector},
        worker::{InterfaceWaker, OpenRequest, StoreTiming},
    },
    settings::{self, SavedLocation, Settings},
    shortcuts::{self, ShortcutScope},
    sound_question::show_sound_question,
    sounds, time_text,
    versions::{self, LauncherVersions, VersionManager, VersionSource},
    widgets::{self, ButtonStyle},
};
use archibald_canvas::theme;
use archibald_core::Project;
use archibald_i18n::Lang;
use archibald_opened_files::OpenedFiles;
use archibald_sound::{Cue, Sound, SoundOutput, Speaker};
use archibald_store::Location;
use egui::{Context, Id, Popup, Ui, ViewportCommand};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// Attente maximale des dernières écritures avant de demander quoi faire.
const MAX_CLOSING_WAIT: Duration = Duration::from_secs(3);
/// Entre les deux sons de l'exemple d'un réglage, en secondes.
const SOUND_SAMPLE_GAP: f64 = 0.24;

/// Ce que l'application reçoit de l'extérieur ; remplacé dans les tests.
pub struct Services {
    pub connector: Arc<dyn Connector>,
    pub files: Box<dyn FileDialogs>,
    pub timing: StoreTiming,
    pub settings_path: Option<PathBuf>,
    pub now_ms: fn() -> i64,
    pub ai_server: Option<PathBuf>,
    /// Nom de l'utilisateur dans l'historique.
    pub author: String,
    /// Dossier du lanceur qui a démarré l'application, s'il y en a un : de quoi rouvrir un projet
    /// dans une autre version.
    pub launcher: Option<PathBuf>,
    /// Les versions installées par ce lanceur, et celles publiées.
    pub versions: Option<Arc<dyn VersionSource>>,
    /// Ce qui fait entendre les gestes.
    pub sound: Box<dyn SoundOutput>,
    /// Les fichiers que le système demande d'ouvrir pendant que l'application tourne.
    pub opened_files: OpenedFiles,
    /// Dossier des journaux de l'application, si elle en tient un.
    pub journals: Option<PathBuf>,
    /// Le lancement précédent a planté : on le dit, une fois.
    pub crash: Option<Crash>,
}

impl Default for Services {
    fn default() -> Self {
        Self {
            connector: Arc::new(StoreConnector),
            files: Box::new(NativeFileDialogs),
            timing: StoreTiming::default(),
            settings_path: settings::user_settings_path(),
            now_ms: time_text::now_ms,
            ai_server: ai_link::server_path(),
            author: ["USERNAME", "USER"]
                .iter()
                .find_map(|name| std::env::var(name).ok())
                .unwrap_or_default(),
            launcher: versions::launcher_dir(),
            versions: LauncherVersions::from_env().map(|v| Arc::new(v) as Arc<dyn VersionSource>),
            sound: Box::new(Speaker::new(Settings::default().sound_tuning())),
            opened_files: OpenedFiles::from_system(),
            journals: None,
            crash: None,
        }
    }
}

/// Où aller une fois le projet courant quitté.
#[derive(Clone)]
enum Destination {
    Home,
    Open(Location),
    /// L'accueil, avec la proposition de mettre ce projet à jour.
    Upgrade(Location),
    Quit,
}

pub struct ArchiBald {
    services: Services,
    settings: Settings,
    home: Home,
    opening: Option<Opening>,
    editor: Option<Box<Editor>>,
    /// Départ suspendu : des changements ne sont pas écrits.
    blocked_departure: Option<Destination>,
    quitting: bool,
    shortcuts_open: bool,
    window_title: String,
    /// Élément à qui rendre le focus à la fermeture d'une fenêtre.
    focus_before: Option<Id>,
    restore_focus: Option<Id>,
    had_dialog: bool,
    updates: VersionManager,
    versions_open: bool,
    /// Second son de l'exemple d'un réglage, et quand le jouer.
    second_sample_sound_at: Option<f64>,
}

impl ArchiBald {
    pub fn new(ctx: &Context, services: Services, project: Option<Location>) -> Self {
        let settings = services
            .settings_path
            .as_deref()
            .map(Settings::load)
            .unwrap_or_default();
        theme::install_theme(ctx);
        widgets::install_menu_style(ctx);
        ctx.all_styles_mut(|style| style.spacing.icon_spacing = 7.0);
        // Ctrl+molette et Ctrl+plus règlent l'échelle du plan ; celle de l'interface a son menu.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        services.opened_files.wake_with(repaint_waker(ctx));
        let mut updates = VersionManager::new(services.versions.clone(), repaint_waker(ctx));
        updates.load_and_check_for_update((services.now_ms)());
        let mut app = Self {
            updates,
            versions_open: false,
            services,
            settings,
            home: Home::default(),
            opening: None,
            editor: None,
            blocked_departure: None,
            quitting: false,
            shortcuts_open: false,
            window_title: String::new(),
            focus_before: None,
            restore_focus: None,
            had_dialog: false,
            second_sample_sound_at: None,
        };
        app.apply_settings(ctx);
        if let Some(location) = project {
            app.start_opening(ctx, OpenRequest::Open(location));
        }
        app
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Un projet est en cours d'ouverture : l'accueil montre un indicateur animé.
    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    pub fn editor(&self) -> Option<&Editor> {
        self.editor.as_deref()
    }

    /// Pour les tests : agir sur le projet ouvert sans passer par la souris.
    pub fn editor_mut(&mut self) -> Option<&mut Editor> {
        self.editor.as_deref_mut()
    }

    fn apply_settings(&self, ctx: &Context) {
        ctx.set_theme(self.settings.theme.egui_preference());
        ctx.set_zoom_factor(f32::from(self.settings.ui_scale) / 100.0);
        motion::set_animations_enabled(ctx, self.settings.motion.is_on());
        self.services
            .sound
            .apply_settings(self.settings.sound_tuning());
    }

    fn play(&self, sound: Sound) {
        if self.settings.sound {
            self.services.sound.play(sound);
        }
    }

    /// Fait entendre le réglage choisi : un bloc créé, puis posé.
    fn play_sound_sample(&mut self, ctx: &Context) {
        self.play(Sound::new(Cue::Create));
        self.second_sample_sound_at = Some(ctx.input(|i| i.time) + SOUND_SAMPLE_GAP);
    }

    /// Le son de cette image, une fois tout traité.
    fn play_frame_sound(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        // L'exemple d'un réglage de son se juge seul, sans le clic qui l'a choisi.
        let touched = ctx
            .output(|o| sounds::touched_widget_cue(&o.events))
            .filter(|_| self.second_sample_sound_at.is_none());
        let sound = match &mut self.editor {
            Some(editor) => editor.take_sound(touched, now),
            None => touched.map(Sound::new),
        };
        if let Some(sound) = sound.filter(|_| !self.awaits_sound_answer()) {
            self.play(sound);
        }
        if let Some(at) = self.second_sample_sound_at {
            if now >= at {
                self.second_sample_sound_at = None;
                self.play(Sound::new(Cue::Drop));
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(at - now));
            }
        }
    }

    fn toggle_sound(&mut self) {
        self.settings.sound_question_answered = true;
        self.settings.sound = !self.settings.sound;
        let lang = self.settings.lang();
        let (off, on) = (lang.tr("notice.sound_off"), lang.tr("notice.sound_on"));
        let (old, new) = if self.settings.sound {
            (off, on)
        } else {
            (on, off)
        };
        if let Some(editor) = &mut self.editor {
            editor.notices().replace(old, new);
        }
    }

    /// Un réglage perdu n'empêche pas de travailler : l'échec n'est pas signalé.
    fn save_settings(&self) {
        if let Some(path) = &self.services.settings_path {
            let _ = self.settings.save(path);
        }
    }

    fn start_opening(&mut self, ctx: &Context, request: OpenRequest) {
        self.opening = Some(Opening::start(
            request,
            self.services.connector.clone(),
            self.services.timing,
            repaint_waker(ctx),
            self.services.author.clone(),
        ));
    }

    /// Double-clic dans le Finder. Un seul projet tient dans la fenêtre : les autres fichiers
    /// attendent leur tour, et le dernier reste affiché.
    fn open_file_from_system(&mut self, ctx: &Context) {
        if self.is_opening() || self.blocked_departure.is_some() {
            return;
        }
        let Some(file) = self.services.opened_files.take() else {
            return;
        };
        let location = Location::Sqlite(file);
        let current = self.editor.as_ref().map(|e| &e.session.location);
        if current != Some(&location) {
            self.leave_project(ctx, Destination::Open(location));
        }
    }

    fn poll_opening(&mut self) {
        let Some(opening) = self.opening.take() else {
            return;
        };
        let location = opening.location.clone();
        match opening.poll() {
            OpeningState::Pending(opening) => self.opening = Some(opening),
            OpeningState::Failed(failure) if failure.kind == FailureKind::OutdatedSchema => {
                self.home.ask_upgrade(location);
            }
            OpeningState::Failed(failure) => {
                self.home.set_failure(failure, location.display_name());
            }
            OpeningState::Ready(session) => {
                self.add_to_recents(&session);
                self.save_settings();
                self.home.clear();
                let lang = self.settings.lang();
                let width = self.settings.inspector_width;
                self.editor = Some(Box::new(Editor::new(*session, lang, width)));
            }
        }
    }

    /// Le nom du projet et la date changent pendant qu'il est ouvert : à refaire en le fermant.
    fn add_to_recents(&mut self, session: &Session) {
        let location = SavedLocation::from(&session.location);
        let now = (self.services.now_ms)();
        self.settings
            .add_recent(session.project().name(), location, now);
    }

    /// Quitte le projet ouvert, si tout est écrit ; sinon demande quoi faire.
    fn leave_project(&mut self, ctx: &Context, destination: Destination) {
        let lang = self.settings.lang();
        if let Some(editor) = &mut self.editor {
            editor.write_drafts(lang);
            if !editor.session.wait_until_written(MAX_CLOSING_WAIT) {
                self.blocked_departure = Some(destination);
                return;
            }
        }
        self.close_project_and_go(ctx, destination);
    }

    fn close_project_and_go(&mut self, ctx: &Context, destination: Destination) {
        self.blocked_departure = None;
        if let Some(editor) = self.editor.take() {
            self.add_to_recents(&editor.session);
            self.settings.inspector_width = editor.inspector_width;
        }
        self.save_settings();
        match destination {
            Destination::Home => {}
            Destination::Open(location) => self.start_opening(ctx, OpenRequest::Open(location)),
            Destination::Upgrade(location) => self.home.ask_upgrade(location),
            Destination::Quit => {
                self.quitting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn has_dialog(&self) -> bool {
        self.asks_about_sound() || self.has_other_dialog()
    }

    /// Au premier projet ouvert, là où les sons servent. Une autre fenêtre passe d'abord.
    fn asks_about_sound(&self) -> bool {
        self.awaits_sound_answer()
            && self.editor.is_some()
            && !self.is_opening()
            && !self.has_other_dialog()
    }

    /// D'ici la réponse, rien ne s'entend. Qui a déjà coupé le son a déjà répondu.
    fn awaits_sound_answer(&self) -> bool {
        self.settings.sound && !self.settings.sound_question_answered
    }

    fn has_other_dialog(&self) -> bool {
        self.services.crash.is_some()
            || self.shortcuts_open
            || self.versions_open
            || self.blocked_departure.is_some()
            || match &self.editor {
                Some(editor) => editor.has_dialog(),
                None => self.home.has_dialog(),
            }
    }

    fn perform(&mut self, ctx: &Context, action: Action, frame: &eframe::Frame) {
        match &action {
            Action::Execute(command) => log::info!("commande {}", variant_name(command)),
            action => log::info!("action {}", variant_name(action)),
        }
        let lang = self.settings.lang();
        let unhandled = match &mut self.editor {
            Some(editor) => editor.perform(action, lang),
            None => Some(action),
        };
        let Some(action) = unhandled else { return };
        let changes_sound = matches!(
            action,
            Action::SetVolume(Some(_))
                | Action::SetTimbre(_)
                | Action::ToggleSound
                | Action::AnswerSoundQuestion { keep: true }
        );
        match action {
            Action::ShowShortcuts => self.shortcuts_open = true,
            Action::ShowJournals => {
                if let Some(folder) = &self.services.journals {
                    note_failure(self.services.files.open(folder));
                }
            }
            Action::ShowCrashJournal => {
                if let Some(crash) = &self.services.crash {
                    note_failure(self.services.files.open(&crash.journal));
                }
            }
            Action::CloseCrashNotice => self.services.crash = None,
            Action::SetTheme(theme) => self.settings.theme = theme,
            Action::SetLang(lang) => self.settings.lang = lang,
            Action::SetUiScale(scale) => self.settings.ui_scale = scale,
            Action::SetMotion(motion) => self.settings.motion = motion,
            Action::SetWheel(wheel) => self.settings.wheel = wheel,
            Action::SetEffects(effects) => self.settings.effects = effects,
            Action::SetOutsideChangesDisplay(live) => self.settings.live = live,
            Action::SetFollowAi(follow) => self.settings.follow_ai = follow,
            Action::SetReplaySpeed(speed) => self.settings.live_speed = speed,
            Action::SetVolume(volume) => {
                // Régler le son depuis l'accueil, c'est déjà répondre.
                self.settings.sound_question_answered = true;
                self.settings.sound = volume.is_some();
                self.settings.volume = volume.unwrap_or(self.settings.volume);
            }
            Action::AnswerSoundQuestion { keep } => {
                self.settings.sound = keep;
                self.settings.sound_question_answered = true;
            }
            Action::SetTimbre(timbre) => {
                self.settings.sound_question_answered = true;
                self.settings.timbre = timbre;
            }
            Action::ToggleSound => self.toggle_sound(),
            Action::CloseProject => self.leave_project(ctx, Destination::Home),
            Action::AskNewProject => self.home.ask_new_project(),
            Action::AskRemote(location) => self.home.ask_remote(match location {
                Some(Location::Postgres(config)) => Some(config),
                _ => None,
            }),
            Action::AskOpenProject => {
                let title = lang.tr("home.open_title");
                if let Some(path) = self.services.files.pick_project_to_open(title, frame) {
                    self.leave_project(ctx, Destination::Open(Location::Sqlite(path)));
                }
            }
            Action::Open(location) => self.leave_project(ctx, Destination::Open(location)),
            Action::Create(location, name) => {
                let project = Box::new(Project::new(name));
                self.start_opening(ctx, OpenRequest::Create(location, project));
            }
            Action::ForgetRecent(index) if index < self.settings.recents.len() => {
                self.settings.recents.remove(index);
            }
            Action::ChooseNewProjectPath(suggested) => {
                let title = lang.tr("new.title");
                if let Some(path) = self.services.files.pick_save_path(title, &suggested, frame) {
                    self.home.set_new_project_path(path);
                }
            }
            Action::Copy(text) => {
                ctx.copy_text(text);
                self.notify(lang.tr("notice.copied"));
            }
            Action::SaveText { file_name, text } => {
                let title = lang.tr("export_dialog.save_title");
                let suggested = crate::files::default_projects_dir().join(file_name);
                if let Some(path) = self.services.files.pick_save_path(title, &suggested, frame) {
                    self.save_exported_text(&path, &text, lang);
                }
            }
            Action::LeaveAnyway => {
                if let Some(destination) = self.blocked_departure.take() {
                    self.close_project_and_go(ctx, destination);
                }
            }
            Action::CancelLeaving => self.blocked_departure = None,
            Action::AskUpgrade(location) => self.leave_project(ctx, Destination::Upgrade(location)),
            Action::Upgrade { location, copy } => {
                let mut backup = None;
                if copy {
                    let title = lang.tr("upgrade.copy_title");
                    let suggested = backup_path(&location, lang);
                    backup = self.services.files.pick_save_path(title, &suggested, frame);
                    if backup.is_none() {
                        // Pas de copie, pas de mise à jour : l'utilisateur a renoncé.
                        return;
                    }
                }
                self.home.clear_failure();
                self.start_opening(ctx, OpenRequest::Upgrade(location, backup));
            }
            Action::OpenReadOnly(location) => {
                self.home.clear_failure();
                self.start_opening(ctx, OpenRequest::ReadOnly(location));
            }
            Action::ReopenWithLauncher => self.reopen_with_launcher(ctx),
            Action::ShowVersions => {
                self.versions_open = true;
                self.updates.outcome = None;
            }
            Action::FetchVersions => self.updates.fetch_published(),
            Action::InstallVersion(version) => {
                let release = (self.updates.offer.iter())
                    .chain(self.updates.published.iter().flatten())
                    .find(|r| r.version == version)
                    .cloned();
                if let Some(release) = release {
                    self.updates.install(release);
                }
            }
            Action::UninstallVersion(version) => self.updates.uninstall(version),
            Action::SetDefaultVersion(version) => {
                self.updates.change_settings(|s| s.default = version);
            }
            Action::SetCheckUpdates(check) => {
                self.updates.change_settings(|s| s.check_updates = check);
            }
            Action::DismissUpdate => self.updates.dismiss_offer(),
            // Le reste concerne un projet ouvert, et il n'y en a pas.
            _ => return,
        }
        self.apply_settings(ctx);
        self.save_settings();
        if changes_sound && self.settings.sound {
            self.play_sound_sample(ctx);
        }
    }

    /// Le projet a été mis à jour par une version plus récente : le lanceur sait laquelle l'ouvre.
    /// Celle-ci se ferme une fois l'autre démarrée.
    fn reopen_with_launcher(&mut self, ctx: &Context) {
        let lang = self.settings.lang();
        let (Some(dir), Some(editor)) = (&self.services.launcher, &self.editor) else {
            return;
        };
        let Location::Sqlite(path) = &editor.session.location else {
            return;
        };
        match versions::reopen_with_launcher(dir, path) {
            Ok(()) => self.leave_project(ctx, Destination::Quit),
            Err(error) => {
                let reason = error.to_string();
                let text = lang.tr_with("notice.reopen_failed", &[("reason", &reason)]);
                self.notify_error(text);
            }
        }
    }

    fn save_exported_text(&mut self, path: &Path, text: &str, lang: Lang) {
        let shown = path.display().to_string();
        match std::fs::write(path, text) {
            Ok(()) => self.notify(&lang.tr_with("notice.saved", &[("path", &shown)])),
            Err(error) => {
                let reason = error.to_string();
                let args = [("path", &*shown), ("reason", &*reason)];
                let text = lang.tr_with("notice.save_failed", &args);
                self.notify_error(text);
            }
        }
    }

    fn notify(&mut self, text: &str) {
        if let Some(editor) = &mut self.editor {
            editor.notices().info(text);
        }
    }

    fn notify_error(&mut self, text: String) {
        if let Some(editor) = &mut self.editor {
            editor.notices().error(text);
        }
    }

    fn update_window_title(&mut self, ctx: &Context) {
        let title = match &self.editor {
            Some(editor) => {
                let name = editor.session.project().name();
                let name = archibald_export::display_name(self.settings.lang(), name);
                format!("{name} — ArchiBald")
            }
            None => "ArchiBald".to_owned(),
        };
        if title != self.window_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }

    /// Rend le focus à l'élément qui l'avait avant l'ouverture d'une fenêtre.
    fn restore_focus_after_dialog(&mut self, ctx: &Context) {
        let has_dialog = self.has_dialog();
        if self.had_dialog && !has_dialog {
            // egui bloque encore le focus sous la fenêtre pendant l'image suivante.
            self.restore_focus = self.focus_before.take();
            ctx.request_repaint();
        } else if let Some(id) = self.restore_focus.take() {
            if ctx.memory(|m| m.focused().is_none()) {
                ctx.memory_mut(|m| m.request_focus(id));
                ctx.request_repaint();
            }
        } else if !has_dialog && !Popup::is_any_open(ctx) {
            let focused = ctx.memory(|m| m.focused());
            let left = self.focus_before.is_some() && focused.is_none();
            if left && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                // Entrée valide un champ et le quitte : sans cela, plus rien n'aurait le clavier.
                if let Some(editor) = &mut self.editor {
                    editor.focus_graph();
                    ctx.request_repaint();
                }
            }
            self.focus_before = focused;
        }
        self.had_dialog = has_dialog;
    }

    fn unwritten_changes_dialog(&self, ctx: &Context, out: &mut Vec<Action>) {
        let (Some(_), Some(editor)) = (&self.blocked_departure, &self.editor) else {
            return;
        };
        let lang = self.settings.lang();
        let title = lang.tr("leave.title");
        let close = lang.tr("app.close");
        let ((), closed) = dialog::show_dialog(ctx, "leave", title, close, 460.0, |ui, opened| {
            let count = editor.session.unwritten_count().to_string();
            ui.label(lang.tr_with("leave.text", &[("n", &count)]));
            if let Some(failure) = editor.session.write_failure() {
                widgets::hint(ui, lang.tr(failure.message_key()));
            }
            dialog::button_row(ui, |ui| {
                let stay = widgets::button(ui, ButtonStyle::Accent, None, lang.tr("leave.stay"));
                if opened.0 {
                    stay.request_focus();
                }
                if stay.clicked() {
                    out.push(Action::RetryWrites);
                    out.push(Action::CancelLeaving);
                }
                if widgets::button(ui, ButtonStyle::Outline, None, lang.tr("leave.anyway"))
                    .clicked()
                {
                    out.push(Action::LeaveAnyway);
                }
            });
        });
        if closed {
            out.push(Action::CancelLeaving);
        }
    }
}

fn note_failure(result: std::io::Result<()>) {
    if let Err(error) = result {
        log::warn!("ouverture refusée par le système : {error}");
    }
}

/// Redessine l'interface quand un autre fil a quelque chose pour elle.
pub(crate) fn repaint_waker(ctx: &Context) -> InterfaceWaker {
    let ctx = ctx.clone();
    Arc::new(move || ctx.request_repaint())
}

impl eframe::App for ArchiBald {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let lang = self.settings.lang();
        self.poll_opening();
        self.open_file_from_system(ctx);
        self.updates.apply_replies();
        if let Some(editor) = &mut self.editor {
            editor.receive_updates(ctx, lang);
        }
        self.update_window_title(ctx);

        let (closing, size) = ctx.input(|i| {
            let viewport = i.viewport();
            let restored = viewport.maximized != Some(true) && viewport.minimized != Some(true);
            let size = viewport.inner_rect.filter(|_| restored).map(|r| r.size());
            (viewport.close_requested(), size)
        });
        if let Some(size) = size.filter(|s| s.x > 0.0 && s.y > 0.0) {
            // En points d'écran, indépendamment de la taille d'interface choisie.
            let zoom = ctx.zoom_factor();
            self.settings.window = Some([size.x * zoom, size.y * zoom]);
        }
        if closing && !self.quitting {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.leave_project(ctx, Destination::Quit);
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let lang = self.settings.lang();
        let mut actions = Vec::new();

        if !self.has_dialog() {
            let place = match &self.editor {
                Some(editor) => ShortcutScope::Editor {
                    typing: editor.is_typing(),
                },
                None => ShortcutScope::Home,
            };
            actions = shortcuts::take_shortcut_actions(&ctx, place);
        }

        let now_ms = (self.services.now_ms)();
        match &mut self.editor {
            Some(editor) => {
                let env = EditorEnv {
                    lang,
                    now_ms,
                    settings: &self.settings,
                    ai_server: self.services.ai_server.as_deref(),
                    can_reopen: self.services.launcher.is_some(),
                };
                editor.show(ui, &env, &mut actions);
            }
            None => {
                let env = HomeEnv {
                    lang,
                    now_ms,
                    settings: &self.settings,
                    opening: self.opening.as_ref().map(|o| o.location.display_name()),
                    updates: Some(&self.updates).filter(|u| u.is_available()),
                };
                self.home.show(ui, &env, &mut actions);
            }
        }
        // Les dates relatives vieillissent même quand rien ne bouge.
        ctx.request_repaint_after(Duration::from_secs(30));

        self.unwritten_changes_dialog(&ctx, &mut actions);
        if let Some(crash) = &self.services.crash {
            show_crash_dialog(&ctx, lang, crash, &mut actions);
        }
        if self.asks_about_sound() {
            show_sound_question(&ctx, lang, &mut actions);
        }
        if self.shortcuts_open {
            self.shortcuts_open = shortcuts::show_shortcuts_dialog(&ctx, lang);
        }
        if self.versions_open
            && crate::versions_dialog::show_versions_dialog(&ctx, &self.updates, lang, &mut actions)
        {
            self.versions_open = false;
        }
        if !actions.is_empty() {
            ctx.request_repaint();
        }
        for action in actions {
            self.perform(&ctx, action, frame);
        }
        // Après les actions : elles ont été calculées sans ces saisies.
        if let Some(editor) = &mut self.editor {
            editor.write_unfocused_drafts(&ctx, lang);
        }
        self.play_frame_sound(&ctx);
        self.restore_focus_after_dialog(&ctx);
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }

    fn on_exit(&mut self) {
        self.save_settings();
    }
}

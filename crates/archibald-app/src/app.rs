//! L'application : écran courant, réglages, ouverture et fermeture des projets.

use crate::{
    action::Action,
    ai_link, dialog,
    files::{Files, SystemFiles},
    motion,
    screens::home::backup_path,
    screens::{
        editor::{Editor, Env},
        home::{Home, HomeEnv},
    },
    session::{
        Opening, OpeningState,
        backend::{Connector, FailureKind, Stores},
        worker::{Start, Timing},
    },
    settings::{self, SavedLocation, Settings},
    shortcuts::{self, Place},
    time_text,
    widgets::{self, Look},
};
use archibald_canvas::theme;
use archibald_core::Project;
use archibald_i18n::Lang;
use archibald_sound::{Cue, Output, Sound, Speaker};
use archibald_store::Location;
use egui::{Context, Id, Popup, Ui, ViewportCommand};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// Attente maximale des dernières écritures avant de demander quoi faire.
const CLOSING_PATIENCE: Duration = Duration::from_secs(3);
/// Entre les deux sons de l'exemple d'un réglage, en secondes.
const SAMPLE_GAP: f64 = 0.24;

/// Ce que l'application reçoit de l'extérieur ; remplacé dans les tests.
pub struct Services {
    pub connector: Arc<dyn Connector>,
    pub files: Box<dyn Files>,
    pub timing: Timing,
    pub settings_path: Option<PathBuf>,
    pub now_ms: fn() -> i64,
    pub ai_server: Option<PathBuf>,
    /// Nom de l'utilisateur dans l'historique.
    pub author: String,
    /// Dossier du lanceur qui a démarré l'application, s'il y en a un : de quoi rouvrir un projet
    /// dans une autre version.
    pub launcher: Option<PathBuf>,
    /// Les versions installées par ce lanceur, et celles publiées.
    pub versions: Option<Arc<dyn crate::versions::Versions>>,
    /// Ce qui fait entendre les gestes.
    pub sound: Box<dyn Output>,
}

impl Default for Services {
    fn default() -> Self {
        Self {
            connector: Arc::new(Stores),
            files: Box::new(SystemFiles),
            timing: Timing::default(),
            settings_path: settings::default_path(),
            now_ms: time_text::now_ms,
            ai_server: ai_link::server_path(),
            author: ["USERNAME", "USER"]
                .iter()
                .find_map(|name| std::env::var(name).ok())
                .unwrap_or_default(),
            launcher: crate::versions::launcher_dir(),
            versions: crate::versions::LauncherVersions::from_env()
                .map(|v| Arc::new(v) as Arc<dyn crate::versions::Versions>),
            sound: Box::new(Speaker::new(Settings::default().tuning())),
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
    leaving: Option<Destination>,
    quitting: bool,
    shortcuts: bool,
    title: String,
    /// Élément à qui rendre le focus à la fermeture d'une fenêtre.
    focus_before: Option<Id>,
    restore_focus: Option<Id>,
    had_dialog: bool,
    updates: crate::versions::Updates,
    versions_open: bool,
    /// Second son de l'exemple d'un réglage, et quand le jouer.
    sample: Option<f64>,
}

impl ArchiBald {
    pub fn new(ctx: &Context, services: Services, project: Option<PathBuf>) -> Self {
        let settings = services
            .settings_path
            .as_deref()
            .map(Settings::load)
            .unwrap_or_default();
        theme::install(ctx);
        crate::widgets::install(ctx);
        ctx.all_styles_mut(|style| style.spacing.icon_spacing = 7.0);
        // Ctrl+molette et Ctrl+plus règlent l'échelle du plan ; celle de l'interface a son menu.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let wake: crate::session::worker::Waker = {
            let ctx = ctx.clone();
            Arc::new(move || ctx.request_repaint())
        };
        let mut updates = crate::versions::Updates::new(services.versions.clone(), wake);
        updates.start((services.now_ms)());
        let mut app = Self {
            updates,
            versions_open: false,
            services,
            settings,
            home: Home::default(),
            opening: None,
            editor: None,
            leaving: None,
            quitting: false,
            shortcuts: false,
            title: String::new(),
            focus_before: None,
            restore_focus: None,
            had_dialog: false,
            sample: None,
        };
        app.apply_settings(ctx);
        if let Some(path) = project {
            app.start(ctx, Start::Open(Location::Sqlite(path)));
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
        ctx.set_theme(self.settings.theme.preference());
        ctx.set_zoom_factor(f32::from(self.settings.ui_scale) / 100.0);
        motion::set_enabled(ctx, self.settings.motion.is_on());
        self.services.sound.tune(self.settings.tuning());
    }

    fn play(&self, sound: Sound) {
        if self.settings.sound {
            self.services.sound.play(sound);
        }
    }

    /// Fait entendre le réglage choisi : un bloc créé, puis posé.
    fn play_sample(&mut self, ctx: &Context) {
        self.play(Sound::new(Cue::Create));
        self.sample = Some(ctx.input(|i| i.time) + SAMPLE_GAP);
    }

    /// Le son de cette image, une fois tout traité.
    fn play_heard(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        if let Some(sound) = self.editor.as_mut().and_then(|e| e.take_sound(now)) {
            self.play(sound);
        }
        if let Some(at) = self.sample {
            if now >= at {
                self.sample = None;
                self.play(Sound::new(Cue::Drop));
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(at - now));
            }
        }
    }

    fn toggle_sound(&mut self) {
        self.settings.sound = !self.settings.sound;
        let lang = self.settings.lang();
        let (off, on) = (lang.tr("notice.sound_off"), lang.tr("notice.sound_on"));
        let (old, new) = if self.settings.sound {
            (off, on)
        } else {
            (on, off)
        };
        if let Some(editor) = &mut self.editor {
            editor.notices().instead_of(old, new);
        }
    }

    /// Un réglage perdu n'empêche pas de travailler : l'échec n'est pas signalé.
    fn save_settings(&self) {
        if let Some(path) = &self.services.settings_path {
            let _ = self.settings.save(path);
        }
    }

    fn start(&mut self, ctx: &Context, start: Start) {
        let ctx = ctx.clone();
        let wake = Arc::new(move || ctx.request_repaint());
        let connector = self.services.connector.clone();
        self.opening = Some(Opening::start(
            start,
            connector,
            self.services.timing,
            wake,
            self.services.author.clone(),
        ));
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
                let name = session.project().name().to_owned();
                let now = (self.services.now_ms)();
                self.settings
                    .remember(&name, SavedLocation::from(&session.location), now);
                self.save_settings();
                self.home.reset();
                let lang = self.settings.lang();
                let width = self.settings.inspector_width;
                self.editor = Some(Box::new(Editor::new(*session, lang, width)));
            }
        }
    }

    /// Quitte le projet ouvert, si tout est écrit ; sinon demande quoi faire.
    fn leave(&mut self, ctx: &Context, destination: Destination) {
        let lang = self.settings.lang();
        if let Some(editor) = &mut self.editor {
            editor.write_drafts(lang);
            if !editor.session.settle(CLOSING_PATIENCE) {
                self.leaving = Some(destination);
                return;
            }
        }
        self.depart(ctx, destination);
    }

    fn depart(&mut self, ctx: &Context, destination: Destination) {
        self.leaving = None;
        if let Some(editor) = self.editor.take() {
            let name = editor.session.project().name().to_owned();
            let location = SavedLocation::from(&editor.session.location);
            let now = (self.services.now_ms)();
            self.settings.remember(&name, location, now);
            self.settings.inspector_width = editor.inspector_width;
        }
        self.save_settings();
        match destination {
            Destination::Home => {}
            Destination::Open(location) => self.start(ctx, Start::Open(location)),
            Destination::Upgrade(location) => self.home.ask_upgrade(location),
            Destination::Quit => {
                self.quitting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn has_dialog(&self) -> bool {
        self.shortcuts
            || self.versions_open
            || self.leaving.is_some()
            || match &self.editor {
                Some(editor) => editor.has_dialog(),
                None => self.home.has_dialog(),
            }
    }

    fn handle(&mut self, ctx: &Context, action: Action, frame: &eframe::Frame) {
        let lang = self.settings.lang();
        let action = match &mut self.editor {
            Some(editor) => match editor.handle(action, lang) {
                Some(action) => action,
                None => return,
            },
            None => action,
        };
        let sample = matches!(
            action,
            Action::SetVolume(Some(_)) | Action::SetTimbre(_) | Action::ToggleSound
        );
        match action {
            Action::ShowShortcuts => self.shortcuts = true,
            Action::SetTheme(theme) => self.settings.theme = theme,
            Action::SetLang(lang) => self.settings.lang = lang,
            Action::SetUiScale(scale) => self.settings.ui_scale = scale,
            Action::SetMotion(motion) => self.settings.motion = motion,
            Action::SetWheel(wheel) => self.settings.wheel = wheel,
            Action::SetEffects(effects) => self.settings.effects = effects,
            Action::SetLive(live) => self.settings.live = live,
            Action::SetFollowAi(follow) => self.settings.follow_ai = follow,
            Action::SetSpeed(speed) => self.settings.live_speed = speed,
            Action::SetVolume(volume) => {
                self.settings.sound = volume.is_some();
                self.settings.volume = volume.unwrap_or(self.settings.volume);
            }
            Action::SetTimbre(timbre) => self.settings.timbre = timbre,
            Action::ToggleSound => self.toggle_sound(),
            Action::CloseProject => self.leave(ctx, Destination::Home),
            Action::AskNewProject => self.home.ask_new_project(),
            Action::AskRemote(location) => self.home.ask_remote(match location {
                Some(Location::Postgres(config)) => Some(config),
                _ => None,
            }),
            Action::AskOpenProject => {
                let title = lang.tr("home.open_title");
                if let Some(path) = self.services.files.open_project(title, frame) {
                    self.leave(ctx, Destination::Open(Location::Sqlite(path)));
                }
            }
            Action::Open(location) => self.leave(ctx, Destination::Open(location)),
            Action::Create(location, name) => {
                let project = Box::new(Project::new(name));
                self.start(ctx, Start::Create(location, project));
            }
            Action::ForgetRecent(index) if index < self.settings.recents.len() => {
                self.settings.recents.remove(index);
            }
            Action::ChooseNewProjectPath(suggested) => {
                let title = lang.tr("new.title");
                if let Some(path) = self.services.files.save_as(title, &suggested, frame) {
                    self.home.set_new_project_path(path);
                }
            }
            Action::Copy(text) => {
                ctx.copy_text(text);
                self.tell(lang.tr("notice.copied"));
            }
            Action::SaveText { file_name, text } => {
                let title = lang.tr("export_dialog.save_title");
                let suggested = crate::files::projects_dir().join(file_name);
                if let Some(path) = self.services.files.save_as(title, &suggested, frame) {
                    self.save_text(&path, &text, lang);
                }
            }
            Action::LeaveAnyway => {
                if let Some(destination) = self.leaving.take() {
                    self.depart(ctx, destination);
                }
            }
            Action::Stay => self.leaving = None,
            Action::AskUpgrade(location) => self.leave(ctx, Destination::Upgrade(location)),
            Action::Upgrade { location, copy } => {
                let backup = if copy {
                    let title = lang.tr("upgrade.copy_title");
                    let suggested = backup_path(&location, lang);
                    match self.services.files.save_as(title, &suggested, frame) {
                        Some(path) => Some(path),
                        None => return,
                    }
                } else {
                    None
                };
                self.home.clear_failure();
                self.start(ctx, Start::Upgrade(location, backup));
            }
            Action::OpenReadOnly(location) => {
                self.home.clear_failure();
                self.start(ctx, Start::ReadOnly(location));
            }
            Action::ReopenWithLauncher => self.reopen_with_launcher(ctx),
            Action::ShowVersions => {
                self.versions_open = true;
                self.updates.outcome = None;
            }
            Action::FetchVersions => self.updates.fetch(),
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
        if sample && self.settings.sound {
            self.play_sample(ctx);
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
        match crate::versions::reopen(dir, path) {
            Ok(()) => self.leave(ctx, Destination::Quit),
            Err(error) => {
                let reason = error.to_string();
                let text = lang.tr_with("notice.reopen_failed", &[("reason", &reason)]);
                if let Some(editor) = &mut self.editor {
                    editor.notices().error(text);
                }
            }
        }
    }

    fn save_text(&mut self, path: &Path, text: &str, lang: Lang) {
        let shown = path.display().to_string();
        match std::fs::write(path, text) {
            Ok(()) => self.tell(&lang.tr_with("notice.saved", &[("path", &shown)])),
            Err(error) => {
                let reason = error.to_string();
                let args = [("path", &*shown), ("reason", &*reason)];
                let text = lang.tr_with("notice.save_failed", &args);
                if let Some(editor) = &mut self.editor {
                    editor.notices().error(text);
                }
            }
        }
    }

    fn tell(&mut self, text: &str) {
        if let Some(editor) = &mut self.editor {
            editor.notices().info(text);
        }
    }

    fn update_title(&mut self, ctx: &Context) {
        let title = match &self.editor {
            Some(editor) => {
                let name = editor.session.project().name();
                let name = archibald_export::display_name(self.settings.lang(), name);
                format!("{name} — ArchiBald")
            }
            None => "ArchiBald".to_owned(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    /// Rend le focus à l'élément qui l'avait avant l'ouverture d'une fenêtre.
    fn track_focus(&mut self, ctx: &Context) {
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

    fn leaving_dialog(&self, ctx: &Context, out: &mut Vec<Action>) {
        let (Some(_), Some(editor)) = (&self.leaving, &self.editor) else {
            return;
        };
        let lang = self.settings.lang();
        let title = lang.tr("leave.title");
        let close = lang.tr("app.close");
        let ((), closed) = dialog::show(ctx, "leave", title, close, 460.0, |ui, opened| {
            let count = editor.session.pending().to_string();
            ui.label(lang.tr_with("leave.text", &[("n", &count)]));
            if let Some(failure) = editor.session.failure() {
                widgets::hint(ui, lang.tr(failure.message_key()));
            }
            dialog::buttons(ui, |ui| {
                let stay = widgets::button(ui, Look::Accent, None, lang.tr("leave.stay"));
                if opened.0 {
                    stay.request_focus();
                }
                if stay.clicked() {
                    out.push(Action::RetryWrites);
                    out.push(Action::Stay);
                }
                if widgets::button(ui, Look::Outline, None, lang.tr("leave.anyway")).clicked() {
                    out.push(Action::LeaveAnyway);
                }
            });
        });
        if closed {
            out.push(Action::Stay);
        }
    }
}

impl eframe::App for ArchiBald {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let lang = self.settings.lang();
        self.poll_opening();
        self.updates.poll();
        if let Some(editor) = &mut self.editor {
            editor.sync(ctx, lang);
        }
        self.update_title(ctx);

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
            self.leave(ctx, Destination::Quit);
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let lang = self.settings.lang();
        let mut actions = Vec::new();

        if !self.has_dialog() {
            let place = match &self.editor {
                Some(editor) => Place::Editor {
                    typing: editor.is_typing(),
                },
                None => Place::Home,
            };
            actions = shortcuts::read(&ctx, place);
        }

        let now_ms = (self.services.now_ms)();
        match &mut self.editor {
            Some(editor) => {
                let env = Env {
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

        self.leaving_dialog(&ctx, &mut actions);
        if self.shortcuts {
            self.shortcuts = shortcuts::show(&ctx, lang);
        }
        if self.versions_open
            && crate::versions_dialog::show(&ctx, &self.updates, lang, &mut actions)
        {
            self.versions_open = false;
        }
        if !actions.is_empty() {
            ctx.request_repaint();
        }
        for action in actions {
            self.handle(&ctx, action, frame);
        }
        // Après les actions : elles ont été calculées sans ces saisies.
        if let Some(editor) = &mut self.editor {
            editor.end_frame(&ctx, lang);
        }
        self.play_heard(&ctx);
        self.track_focus(&ctx);
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }

    fn on_exit(&mut self) {
        self.save_settings();
    }
}

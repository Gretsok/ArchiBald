//! Accueil : une feuille posée sur la table, avec les projets récents.

use crate::{
    action::Action,
    dialog::{self, JustOpened},
    export_dialog::file_stem,
    files::{default_projects_dir, with_project_extension},
    icons::Icon,
    motion,
    session::backend::Failure,
    settings::{Recent, SavedLocation, Settings},
    shortcuts::shortcut_text,
    time_text,
    top_bar::show_preferences_menu,
    widgets::{self, ButtonStyle},
};
use archibald_canvas::theme::{self, Palette, motion::QUICK_DURATION};
use archibald_i18n::Lang;
use archibald_store::{Location, PostgresConfig};
use egui::{
    Align2, Context, FontId, Key, Label, Margin, Popup, Pos2, Rect, RichText, Role, ScrollArea,
    Sense, Stroke, StrokeKind, TextEdit, TextStyle, TextWrapMode, Ui, UiBuilder, WidgetInfo,
    WidgetText, pos2, vec2,
};
use std::path::PathBuf;

/// Hauteur d'une carte de projet récent.
const RECENT_CARD_HEIGHT: f32 = 64.0;
/// Hauteur du bas de la carte d'accueil.
const FOOTER_HEIGHT: f32 = 48.0;

#[derive(Default)]
pub struct Home {
    dialog: Option<HomeDialog>,
    /// Échec de la dernière ouverture, et l'emplacement concerné.
    failure: Option<(Failure, String)>,
}

enum HomeDialog {
    NewProject(NewProjectForm),
    Remote(RemoteForm),
    /// Le projet vient d'une version plus ancienne : le mettre à jour, ou le lire tel quel.
    Upgrade(Location),
}

#[derive(Default)]
struct NewProjectForm {
    name: String,
    /// Chemin choisi à la main ; sinon il suit le nom.
    path: Option<PathBuf>,
}

impl NewProjectForm {
    fn path(&self) -> PathBuf {
        match &self.path {
            Some(path) => with_project_extension(path.clone()),
            None => with_project_extension(default_projects_dir().join(file_stem(&self.name))),
        }
    }
}

struct RemoteForm {
    host: String,
    port: String,
    database: String,
    user: String,
    /// En mémoire seulement, le temps de se connecter.
    password: String,
    tls: bool,
    /// Nom du projet à créer ; `None` pour ouvrir celui qui s'y trouve.
    create: Option<String>,
    /// Base d'un projet récent : tout est connu, sauf le mot de passe, qui n'est jamais enregistré.
    only_password_missing: bool,
}

impl Default for RemoteForm {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: "5432".into(),
            database: String::new(),
            user: String::new(),
            password: String::new(),
            tls: true,
            create: None,
            only_password_missing: false,
        }
    }
}

impl RemoteForm {
    fn without_password(config: PostgresConfig) -> Self {
        Self {
            host: config.host,
            port: config.port.to_string(),
            database: config.database,
            user: config.user,
            password: String::new(),
            tls: config.tls,
            create: None,
            only_password_missing: true,
        }
    }

    /// Paramètres complets, ou la clé du message qui dit ce qui manque.
    fn to_config(&self) -> Result<PostgresConfig, &'static str> {
        let required = |text: &str| {
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_owned())
        };
        let port = self.port.trim().parse().ok().filter(|p| *p > 0);
        if self.create.as_ref().is_some_and(|n| n.trim().is_empty()) {
            return Err("remote.missing_name");
        }
        Ok(PostgresConfig {
            host: required(&self.host).ok_or("remote.missing_host")?,
            port: port.ok_or("remote.bad_port")?,
            database: required(&self.database).ok_or("remote.missing_database")?,
            user: required(&self.user).ok_or("remote.missing_user")?,
            password: self.password.clone(),
            tls: self.tls,
        })
    }
}

pub struct HomeEnv<'a> {
    pub lang: Lang,
    pub now_ms: i64,
    pub settings: &'a Settings,
    /// Emplacement en cours d'ouverture.
    pub opening: Option<String>,
    /// Les versions, quand un lanceur a démarré l'application.
    pub updates: Option<&'a crate::versions::VersionManager>,
}

impl Home {
    pub fn ask_new_project(&mut self) {
        self.failure = None;
        self.dialog = Some(HomeDialog::NewProject(NewProjectForm::default()));
    }

    pub fn ask_remote(&mut self, known: Option<PostgresConfig>) {
        self.failure = None;
        let remote = known.map_or_else(RemoteForm::default, RemoteForm::without_password);
        self.dialog = Some(HomeDialog::Remote(remote));
    }

    pub fn set_new_project_path(&mut self, path: PathBuf) {
        if let Some(HomeDialog::NewProject(new)) = &mut self.dialog {
            new.path = Some(path);
        }
    }

    pub fn set_failure(&mut self, failure: Failure, location: String) {
        self.failure = Some((failure, location));
    }

    pub fn ask_upgrade(&mut self, location: Location) {
        self.failure = None;
        self.dialog = Some(HomeDialog::Upgrade(location));
    }

    /// Un nouvel essai commence : l'échec précédent ne le concerne plus.
    pub fn clear_failure(&mut self) {
        self.failure = None;
    }

    /// Projet ouvert : plus rien ne doit rester, surtout pas un mot de passe.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn show(&mut self, ui: &mut Ui, env: &HomeEnv<'_>, out: &mut Vec<Action>) {
        let palette = Palette::of(ui.ctx());
        let full = ui.max_rect();
        paint_drafting_table(ui, full, palette);

        let margin = if full.width() < 760.0 { 12.0 } else { 40.0 };
        let narrow = full.width() - 2.0 * margin < 620.0;
        let padding = if narrow { 16.0 } else { 44.0 };
        let top = if full.height() < 420.0 { 12.0 } else { 36.0 };
        // La carte épouse son contenu, mesuré à l'image précédente : pas de grand vide sous une
        // liste courte.
        let measured = ui.scope_id().with("home_content_height");
        let content_height: f32 = ui.data(|d| d.get_temp(measured)).unwrap_or(440.0);
        let size = vec2(
            (full.width() - 2.0 * margin).min(840.0),
            (content_height + 8.0 + 2.0 * top + FOOTER_HEIGHT)
                .max(380.0)
                .min(full.height() - 2.0 * margin),
        );
        let card = Rect::from_center_size(full.center(), size);
        let radius = theme::RADIUS_WINDOW;
        ui.painter()
            .add(palette.soft_shadow(2.6).as_shape(card, radius));
        let border = Stroke::new(1.0, palette.separator);
        ui.painter().rect(
            card,
            radius,
            palette.card_background,
            border,
            StrokeKind::Inside,
        );

        let (body, footer) = card.split_top_bottom_at_y(card.bottom() - FOOTER_HEIGHT);
        let content = body.shrink2(vec2(padding - 4.0, top));
        let builder = UiBuilder::new().id_salt("home").max_rect(content);
        ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(body.shrink(1.0));
            ui.visuals_mut().panel_fill = palette.card_background;
            // Le tout défile : en petite fenêtre agrandie, les récents restent accessibles.
            let shown = ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                // Une marge pour les ombres et les anneaux de focus, que le défilement rognerait.
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(4, 4))
                    .show(ui, |ui| self.project_choices(ui, env, palette, out));
            });
            let height = shown.content_size.y;
            if (height - content_height).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(measured, height));
                ui.ctx().request_discard("home content height changed");
            }
        });
        self.footer(ui, footer, env, palette, out);
        self.dialogs(ui.ctx(), env, out);
    }

    fn project_choices(
        &self,
        ui: &mut Ui,
        env: &HomeEnv<'_>,
        palette: &Palette,
        out: &mut Vec<Action>,
    ) {
        let tr = |key| env.lang.tr(key);
        ui.horizontal(|ui| {
            widgets::show_brand(ui, 48.0, false);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                widgets::title_text(ui, "ArchiBald", 27.0);
                let tagline = RichText::new(tr("home.tagline"))
                    .size(15.0)
                    .color(palette.secondary_text);
                ui.add(Label::new(tagline).wrap());
            });
        });
        ui.add_space(26.0);

        ui.add_enabled_ui(env.opening.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                let new =
                    widgets::button(ui, ButtonStyle::Accent, Some(Icon::Plus), tr("home.new"));
                if new
                    .on_hover_text(shortcut_text(ui.ctx(), env.lang, "keys.new_project"))
                    .clicked()
                {
                    out.push(Action::AskNewProject);
                }
                let open = widgets::button(
                    ui,
                    ButtonStyle::Outline,
                    Some(Icon::Folder),
                    tr("home.open"),
                );
                if open
                    .on_hover_text(shortcut_text(ui.ctx(), env.lang, "keys.open"))
                    .clicked()
                {
                    out.push(Action::AskOpenProject);
                }
                let remote = tr("home.remote");
                if widgets::button(ui, ButtonStyle::Quiet, Some(Icon::Database), remote).clicked() {
                    out.push(Action::AskRemote(None));
                }
            });
        });
        if let Some(opening) = &env.opening {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spinner();
                let text = env.lang.tr_with("home.opening", &[("name", opening)]);
                ui.add(Label::new(text).truncate());
            });
        }
        if let (Some((failure, location)), None) = (&self.failure, &self.dialog) {
            ui.add_space(8.0);
            show_failure(ui, env.lang, failure, Some(location));
        }
        ui.add_space(30.0);
        widgets::heading(ui, tr("home.recents"));
        ui.add_space(8.0);
        if env.settings.recents.is_empty() {
            empty_recents(ui, tr("home.no_recent"), palette);
            return;
        }
        ui.spacing_mut().item_spacing.y = 4.0;
        let age = motion::seconds_since_appearance(ui.ctx(), ui.scope_id().with("recents"), 0.8);
        ui.add_enabled_ui(env.opening.is_none(), |ui| {
            for (index, recent) in env.settings.recents.iter().enumerate() {
                // Les cartes arrivent l'une après l'autre, à peine décalées.
                let t = ((age - 0.05 * index as f32) / 0.32).clamp(0.0, 1.0);
                ui.push_id(index, |ui| {
                    recent_card(ui, env, palette, (index, t), recent, out);
                });
            }
        });
    }

    /// Bas de la carte : version et réglages.
    fn footer(
        &self,
        ui: &mut Ui,
        rect: Rect,
        env: &HomeEnv<'_>,
        palette: &Palette,
        out: &mut Vec<Action>,
    ) {
        ui.painter().hline(
            rect.x_range().shrink(1.0),
            rect.top(),
            Stroke::new(1.0, palette.separator),
        );
        let inner = rect.shrink2(vec2(18.0, 6.0));
        let builder = UiBuilder::new().id_salt("home_footer").max_rect(inner);
        ui.scope_builder(builder, |ui| {
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            ui.with_layout(layout, |ui| {
                let version = concat!("ArchiBald ", env!("CARGO_PKG_VERSION"));
                ui.label(widgets::small_text(ui, version));
                if let Some(updates) = env.updates {
                    crate::versions_dialog::show_update_line(ui, updates, env.lang, out);
                }
                let layout = egui::Layout::right_to_left(egui::Align::Center);
                ui.with_layout(layout, |ui| {
                    let preferences = env.lang.tr("app.preferences");
                    let button =
                        widgets::button(ui, ButtonStyle::Quiet, Some(Icon::More), preferences);
                    widgets::show_menu(&button, |ui| {
                        show_preferences_menu(
                            ui,
                            env.lang,
                            env.settings,
                            env.updates.is_some(),
                            out,
                        );
                        let help = shortcut_text(ui.ctx(), env.lang, "keys.help");
                        let title = env.lang.tr("shortcuts.title");
                        if widgets::menu_item(ui, title, Some(&help), true) {
                            out.push(Action::ShowShortcuts);
                        }
                    });
                });
            });
        });
    }

    fn dialogs(&mut self, ctx: &Context, env: &HomeEnv<'_>, out: &mut Vec<Action>) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let lang = env.lang;
        let busy = env.opening.is_some();
        let (id, title, width) = match dialog {
            HomeDialog::NewProject(_) => ("new", "new.title", 500.0),
            HomeDialog::Remote(_) => ("remote", "remote.title", 500.0),
            HomeDialog::Upgrade(_) => ("upgrade", "upgrade.title", 520.0),
        };
        let (title, close) = (lang.tr(title), lang.tr("app.close"));
        let ((), closed) = dialog::show_dialog(ctx, id, title, close, width, |ui, opened| {
            ui.add_enabled_ui(!busy, |ui| match dialog {
                HomeDialog::NewProject(form) => form.show(ui, lang, opened, out),
                HomeDialog::Remote(form) => form.show(ui, lang, opened, busy, out),
                HomeDialog::Upgrade(location) => upgrade_choices(ui, lang, location, opened, out),
            });
            if let Some((failure, _)) = &self.failure {
                show_failure(ui, lang, failure, None);
            }
        });
        if closed {
            self.dialog = None;
            self.failure = None;
        }
    }
}

impl NewProjectForm {
    fn show(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        JustOpened(just_opened): JustOpened,
        out: &mut Vec<Action>,
    ) {
        let (name, enter) = labeled_input(ui, lang.tr("new.name"), &mut self.name, "", false);
        if just_opened {
            name.request_focus();
        }
        ui.add_space(6.0);
        let label = widgets::field_label(ui, lang.tr("new.location"));
        let browse = lang.tr("new.browse");
        let path = self.path();
        let mut text = path.display().to_string();
        widgets::row_with_trailing_control(
            ui,
            out,
            110.0,
            |_, ui| {
                let edit = TextEdit::singleline(&mut text);
                let id = ui.scope_id().with("path");
                let response = widgets::text_input(ui, id, edit).labelled_by(label);
                if response.changed() {
                    self.path = Some(PathBuf::from(&text));
                }
            },
            |out, ui| {
                if widgets::button(ui, ButtonStyle::Outline, None, browse).clicked() {
                    out.push(Action::ChooseNewProjectPath(path.clone()));
                }
            },
        );
        widgets::hint(ui, lang.tr("new.help"));
        let ready = !self.name.trim().is_empty();
        dialog::button_row(ui, |ui| {
            let create = ui
                .add_enabled_ui(ready, |ui| {
                    widgets::button(ui, ButtonStyle::Accent, None, lang.tr("new.create"))
                })
                .inner;
            if ready && (create.clicked() || enter) {
                let location = Location::Sqlite(self.path());
                out.push(Action::Create(location, self.name.trim().to_owned()));
            }
        });
    }
}

impl RemoteForm {
    fn show(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        JustOpened(just_opened): JustOpened,
        busy: bool,
        out: &mut Vec<Action>,
    ) {
        let tr = |key| lang.tr(key);
        let mut submit = false;
        if self.only_password_missing {
            ui.label(tr("remote.known"));
        } else {
            let mut creating = self.create.is_some();
            let options = [(false, tr("remote.open")), (true, tr("remote.create"))];
            let id = ui.scope_id().with("remote_purpose");
            if widgets::segmented(ui, id, &mut creating, &options).0 {
                self.create = creating.then(String::new);
            }
        }
        ui.add_space(12.0);
        if let Some(name) = &mut self.create {
            submit |= labeled_input(ui, tr("new.name"), name, "", false).1;
            ui.add_space(4.0);
        }
        let (host, enter) = ui
            .horizontal(|ui| {
                let width = ui.available_width();
                let host = ui
                    .vertical(|ui| {
                        ui.set_width(width - 98.0);
                        labeled_input(
                            ui,
                            tr("remote.host"),
                            &mut self.host,
                            "db.example.com",
                            false,
                        )
                    })
                    .inner;
                let port = ui
                    .vertical(|ui| {
                        ui.set_width(90.0);
                        labeled_input(ui, tr("remote.port"), &mut self.port, "5432", false)
                    })
                    .inner;
                (host.0, host.1 || port.1)
            })
            .inner;
        submit |= enter;
        ui.add_space(4.0);
        let database = &mut self.database;
        submit |= labeled_input(ui, tr("remote.database"), database, "", false).1;
        ui.add_space(4.0);
        submit |= labeled_input(ui, tr("remote.user"), &mut self.user, "", false).1;
        ui.add_space(4.0);
        let (password, enter) =
            labeled_input(ui, tr("remote.password"), &mut self.password, "", true);
        submit |= enter;
        if just_opened {
            if self.only_password_missing {
                &password
            } else {
                &host
            }
            .request_focus();
        }
        widgets::hint(ui, tr("remote.password_help"));
        ui.add_space(4.0);
        widgets::checkbox(ui, &mut self.tls, tr("remote.tls"));
        if !self.tls {
            widgets::alert(ui, tr("remote.no_tls"));
        }
        let config = self.to_config();
        dialog::button_row(ui, |ui| {
            let text = match (busy, &self.create) {
                (true, _) => "remote.connecting",
                (false, Some(_)) => "remote.create_action",
                (false, None) => "remote.open_action",
            };
            let go = ui
                .add_enabled_ui(config.is_ok(), |ui| {
                    widgets::button(ui, ButtonStyle::Accent, None, tr(text))
                })
                .inner;
            match config {
                Ok(config) if go.clicked() || submit => {
                    let location = Location::Postgres(config);
                    out.push(match &self.create {
                        Some(name) => Action::Create(location, name.trim().to_owned()),
                        None => Action::Open(location),
                    });
                }
                Ok(_) => {}
                // Dire ce qui manque plutôt que laisser un bouton grisé sans raison.
                Err(missing) => {
                    ui.label(widgets::small_text(ui, tr(missing)));
                }
            }
        });
    }
}

/// Champ d'une fenêtre, étiquette au-dessus. Renvoie aussi vrai si Entrée l'a validé.
fn labeled_input(
    ui: &mut Ui,
    label: &str,
    text: &mut String,
    hint: &str,
    password: bool,
) -> (egui::Response, bool) {
    let id = ui.scope_id().with(("input", label));
    let label = widgets::field_label(ui, label);
    let edit = TextEdit::singleline(text)
        .hint_text(hint)
        .password(password);
    let response = widgets::text_input(ui, id, edit).labelled_by(label);
    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    (response, enter)
}

/// Fenêtre « Mettre ce projet à jour ? ». Jamais sans accord : après, les versions plus anciennes
/// ne peuvent plus l'ouvrir.
fn upgrade_choices(
    ui: &mut Ui,
    lang: Lang,
    location: &Location,
    JustOpened(just_opened): JustOpened,
    out: &mut Vec<Action>,
) {
    let name = familiar_name(location);
    ui.add(Label::new(lang.tr_with("upgrade.text", &[("name", &name)])).wrap());
    if let Location::Postgres(_) = location {
        ui.add_space(6.0);
        widgets::alert(ui, lang.tr("upgrade.team"));
    }
    ui.add_space(6.0);
    widgets::hint(ui, lang.tr("upgrade.copy_help"));
    dialog::button_row(ui, |ui| {
        let mut upgrade_button = |look, text, copy| {
            let button = widgets::button(ui, look, None, lang.tr(text));
            if button.clicked() {
                let location = location.clone();
                out.push(Action::Upgrade { location, copy });
            }
            button
        };
        let with_copy = upgrade_button(ButtonStyle::Accent, "upgrade.with_copy", true);
        if just_opened {
            with_copy.request_focus();
        }
        upgrade_button(ButtonStyle::Outline, "upgrade.without_copy", false);
    });
    // À part : les deux boutons de mise à jour prennent déjà la largeur de la fenêtre.
    ui.add_space(6.0);
    let row = vec2(ui.available_width(), widgets::CONTROL_HEIGHT + 8.0);
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    ui.allocate_ui_with_layout(row, layout, |ui| {
        if widgets::button(ui, ButtonStyle::Quiet, None, lang.tr("upgrade.read_only")).clicked() {
            out.push(Action::OpenReadOnly(location.clone()));
        }
    });
}

/// Le nom sous lequel l'utilisateur connaît le projet : son fichier, ou sa base.
fn familiar_name(location: &Location) -> String {
    match location {
        Location::Sqlite(path) => path.file_stem().map_or_else(
            || path.display().to_string(),
            |s| s.to_string_lossy().into_owned(),
        ),
        Location::Postgres(config) => config.database.clone(),
    }
}

/// Où proposer de garder la copie d'avant une mise à jour : à côté du fichier, ou dans les
/// documents pour une base distante. Le nom dit de quand elle date.
pub fn backup_path(location: &Location, lang: Lang) -> PathBuf {
    let name = familiar_name(location);
    let stem = file_stem(&lang.tr_with("upgrade.copy_name", &[("name", &name)]));
    let dir = match location {
        Location::Sqlite(path) => path.parent().map(PathBuf::from).unwrap_or_default(),
        Location::Postgres(_) => default_projects_dir(),
    };
    with_project_extension(dir.join(stem))
}

fn show_failure(ui: &mut Ui, lang: Lang, failure: &Failure, location: Option<&str>) {
    ui.add_space(8.0);
    widgets::alert(ui, lang.tr(failure.message_key()));
    let mut details: Vec<&str> = location.into_iter().collect();
    if !failure.detail.is_empty() {
        details.push(&failure.detail);
    }
    widgets::hint(ui, &details.join(" — "));
}

/// Fond quadrillé, comme la table de travail de l'éditeur.
fn paint_drafting_table(ui: &Ui, rect: Rect, palette: &Palette) {
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, palette.canvas_background);
    let stroke = Stroke::new(1.0, palette.grid);
    let step = 32.0;
    let mut x = rect.left() + step;
    while x < rect.right() {
        painter.vline(x.round() + 0.5, rect.y_range(), stroke);
        x += step;
    }
    let mut y = rect.top() + step;
    while y < rect.bottom() {
        painter.hline(rect.x_range(), y.round() + 0.5, stroke);
        y += step;
    }
}

/// Aucun projet récent : une invitation plutôt qu'une liste vide.
fn empty_recents(ui: &mut Ui, text: &str, palette: &Palette) {
    egui::Frame::new()
        .fill(palette.field)
        .stroke(Stroke::new(1.0, palette.separator))
        .corner_radius(theme::RADIUS_CARD)
        .inner_margin(Margin::symmetric(20, 18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                Icon::Folder.paint(ui.painter(), rect, palette.secondary_text);
                ui.add(Label::new(RichText::new(text).color(palette.secondary_text)).wrap());
            });
        });
}

/// Un projet récent : une carte qui se soulève au survol. `(index, arrival)` : rang dans la liste
/// et avancement de son arrivée.
fn recent_card(
    ui: &mut Ui,
    env: &HomeEnv<'_>,
    palette: &Palette,
    (index, arrival): (usize, f32),
    recent: &Recent,
    out: &mut Vec<Action>,
) {
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), RECENT_CARD_HEIGHT),
        Sense::hover(),
    );
    let (main, more) = rect.split_left_right_at_x(rect.right() - widgets::CONTROL_HEIGHT - 14.0);
    let response = ui.interact(main, ui.scope_id().with("open"), Sense::click());
    let name = archibald_export::display_name(env.lang, &recent.name);
    let place = recent.location.readable_address();
    let when = time_text::relative_date_text(env.lang, env.now_ms, recent.opened_at_ms);
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        WidgetInfo::labeled(Role::Button, enabled, format!("{name}, {place}, {when}"))
    });
    let ctx = ui.ctx().clone();
    // Le menu de la carte, retenu à l'image précédente : elle reste soulevée tant qu'il est ouvert.
    let more_id = ui.scope_id().with("more_menu");
    let popup: Option<egui::Id> = ui.data(|d| d.get_temp(more_id));
    let menu_open = popup.is_some_and(|popup| Popup::is_id_open(&ctx, popup));
    let hot = enabled && (ui.rect_contains_pointer(rect) || menu_open);
    let hover = motion::toggle_progress(&ctx, ui.scope_id().with("hover"), hot, QUICK_DURATION);
    let press = motion::press_scale(&ctx, response.id, response.is_pointer_button_down_on());
    let arrive = theme::motion::ease_out(arrival);
    let lift = -2.0 * hover + 10.0 * (1.0 - arrive);
    let transform = egui::emath::TSTransform::from_translation(vec2(0.0, lift))
        * motion::scaled_about(rect.center(), 1.0 - (1.0 - press) * 0.4);

    ui.scope(|ui| {
        ui.multiply_opacity(arrive);
        motion::paint_transformed(ui, transform, |ui| {
            let painter = ui.painter();
            let radius = theme::RADIUS_CARD;
            painter.add(
                palette
                    .soft_shadow(0.35 + 0.9 * hover)
                    .as_shape(rect, radius),
            );
            let border = palette
                .separator
                .lerp_to_gamma(palette.control_outline, 0.6 * hover);
            let fill = palette.card_background;
            painter.rect(
                rect,
                radius,
                fill,
                Stroke::new(1.0, border),
                StrokeKind::Inside,
            );

            let tile =
                Rect::from_center_size(pos2(main.left() + 32.0, main.center().y), vec2(36.0, 36.0));
            let tint = palette
                .canvas_background
                .lerp_to_gamma(palette.selection_halo(), hover);
            painter.rect_filled(tile, theme::RADIUS_CONTROL, tint);
            let icon = match recent.location {
                SavedLocation::Sqlite { .. } => Icon::System,
                SavedLocation::Postgres { .. } => Icon::Database,
            };
            let icon_color = palette.secondary_text.lerp_to_gamma(palette.text, hover);
            icon.paint(painter, tile.shrink(9.0), icon_color);

            let small = TextStyle::Small.resolve(ui.style());
            let left = tile.right() + 14.0;
            let top = main.center().y - 19.0;
            let date = painter.text(
                pos2(main.right() - 6.0, top + 3.0),
                Align2::RIGHT_TOP,
                &when,
                small.clone(),
                palette.secondary_text,
            );
            let paint_text = |at: Pos2, text: &str, font, width: f32, color| {
                let text = WidgetText::from(text);
                let galley = text.into_galley(ui, Some(TextWrapMode::Truncate), width, font);
                ui.painter().galley(at, galley, color);
            };
            let title = FontId::new(15.0, theme::title_font());
            paint_text(
                pos2(left, top),
                &name,
                title,
                date.left() - left - 12.0,
                palette.text,
            );
            let width = main.right() - left - 8.0;
            let shown = elide_path_start(ui, &place, &small, width);
            paint_text(
                pos2(left, top + 22.0),
                &shown,
                small,
                width,
                palette.secondary_text,
            );
        });
    });
    if response.has_focus() {
        widgets::focus_ring(ui, rect, theme::RADIUS_CARD);
    }
    if response.on_hover_text(&place).clicked() {
        out.push(action_to_open(&recent.location));
    }

    let slot = Rect::from_center_size(
        pos2(more.center().x - 4.0, more.center().y + lift),
        vec2(widgets::CONTROL_HEIGHT, widgets::CONTROL_HEIGHT),
    );
    let builder = UiBuilder::new().id_salt("more").max_rect(slot);
    ui.scope_builder(builder, |ui| {
        ui.multiply_opacity(arrive);
        let about = env.lang.tr_with("inspector.more_about", &[("name", &name)]);
        let button = widgets::icon_button(ui, Icon::More, &about);
        let popup = Popup::default_response_id(&button);
        ui.data_mut(|d| d.insert_temp(more_id, popup));
        widgets::show_menu(&button, |ui| {
            if widgets::menu_item(ui, env.lang.tr("home.forget"), None, true) {
                out.push(Action::ForgetRecent(index));
            }
        });
    });
}

fn action_to_open(location: &SavedLocation) -> Action {
    match location {
        SavedLocation::Sqlite { path } => Action::Open(Location::Sqlite(path.clone())),
        SavedLocation::Postgres { .. } => {
            let config = location.postgres_without_password();
            Action::AskRemote(config.map(Location::Postgres))
        }
    }
}

/// Coupe le début d'un chemin trop long : la fin, avec le nom du fichier, est la partie utile.
fn elide_path_start(ui: &Ui, text: &str, font: &FontId, width: f32) -> String {
    let measure = |text: &str| {
        let color = egui::Color32::PLACEHOLDER;
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_owned(), font.clone(), color);
        galley.size().x
    };
    if measure(text) <= width {
        return text.to_owned();
    }
    let starts: Vec<_> = text.char_indices().map(|(i, _)| i).collect();
    let cut = starts.partition_point(|i| measure(&format!("…{}", &text[*i..])) > width);
    format!(
        "…{}",
        &text[starts.get(cut).copied().unwrap_or(text.len())..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_project_path_follows_the_name_until_chosen() {
        let mut new = NewProjectForm {
            name: "Ma boutique".into(),
            path: None,
        };
        assert!(new.path().ends_with("Ma boutique.archibald"));
        new.path = Some("ailleurs/x".into());
        new.name = "Autre".into();
        assert_eq!(new.path(), PathBuf::from("ailleurs/x.archibald"));
    }

    #[test]
    fn remote_settings_say_what_is_missing() {
        let mut remote = RemoteForm::default();
        assert!(remote.tls, "encrypted by default");
        assert_eq!(remote.to_config().err(), Some("remote.missing_host"));
        remote.host = " db ".into();
        remote.database = "specs".into();
        assert_eq!(remote.to_config().err(), Some("remote.missing_user"));
        remote.user = "alice".into();
        remote.port = "99999".into();
        assert_eq!(remote.to_config().err(), Some("remote.bad_port"));
        remote.port = "5433".into();
        let config = remote.to_config().ok().unwrap();
        assert_eq!((config.host.as_str(), config.port), ("db", 5433));
        remote.create = Some("  ".into());
        assert_eq!(remote.to_config().err(), Some("remote.missing_name"));
    }

    #[test]
    fn a_remote_recent_asks_for_its_password() {
        let location = SavedLocation::Postgres {
            host: "db".into(),
            port: 5432,
            database: "specs".into(),
            user: "alice".into(),
            tls: true,
        };
        assert!(matches!(
            action_to_open(&location),
            Action::AskRemote(Some(Location::Postgres(c))) if c.password.is_empty()
        ));
    }
}

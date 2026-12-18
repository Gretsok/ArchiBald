//! Accueil : une feuille posée sur la table, avec les projets récents.

use crate::{
    action::Action,
    dialog::{self, JustOpened},
    export_dialog::file_stem,
    files::{projects_dir, with_project_extension},
    icons::{self, Icon},
    session::backend::Failure,
    settings::{Recent, SavedLocation, Settings},
    shortcuts::keys,
    time_text,
    top_bar::preferences_menu,
    widgets::{self, Look},
};
use archibald_canvas::theme::{self, Palette};
use archibald_i18n::Lang;
use archibald_store::{Location, PostgresConfig};
use egui::{
    Align2, Context, FontId, Key, Label, Margin, Pos2, Rect, RichText, Role, ScrollArea, Sense,
    Stroke, StrokeKind, TextEdit, TextStyle, TextWrapMode, Ui, UiBuilder, WidgetInfo, WidgetText,
    pos2, vec2,
};
use std::path::PathBuf;

const ROW: f32 = 44.0;

#[derive(Default)]
pub struct Home {
    dialog: Option<HomeDialog>,
    /// Échec de la dernière ouverture, et l'emplacement concerné.
    failure: Option<(Failure, String)>,
}

enum HomeDialog {
    New(NewProject),
    Remote(Remote),
}

#[derive(Default)]
struct NewProject {
    name: String,
    /// Chemin choisi à la main ; sinon il suit le nom.
    path: Option<PathBuf>,
}

impl NewProject {
    fn path(&self) -> PathBuf {
        match &self.path {
            Some(path) => with_project_extension(path.clone()),
            None => with_project_extension(projects_dir().join(file_stem(&self.name))),
        }
    }
}

struct Remote {
    host: String,
    port: String,
    database: String,
    user: String,
    /// En mémoire seulement, le temps de se connecter.
    password: String,
    tls: bool,
    /// Nom du projet à créer ; `None` pour ouvrir celui qui s'y trouve.
    create: Option<String>,
    /// Base déjà connue : il ne manque que le mot de passe.
    known: bool,
}

impl Default for Remote {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: "5432".into(),
            database: String::new(),
            user: String::new(),
            password: String::new(),
            tls: true,
            create: None,
            known: false,
        }
    }
}

impl Remote {
    fn from_known(config: PostgresConfig) -> Self {
        Self {
            host: config.host,
            port: config.port.to_string(),
            database: config.database,
            user: config.user,
            password: String::new(),
            tls: config.tls,
            create: None,
            known: true,
        }
    }

    /// Paramètres complets, ou la clé du message qui dit ce qui manque.
    fn config(&self) -> Result<PostgresConfig, &'static str> {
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
}

impl Home {
    pub fn ask_new_project(&mut self) {
        self.failure = None;
        self.dialog = Some(HomeDialog::New(NewProject::default()));
    }

    pub fn ask_remote(&mut self, known: Option<PostgresConfig>) {
        self.failure = None;
        let remote = known.map_or_else(Remote::default, Remote::from_known);
        self.dialog = Some(HomeDialog::Remote(remote));
    }

    pub fn set_new_project_path(&mut self, path: PathBuf) {
        if let Some(HomeDialog::New(new)) = &mut self.dialog {
            new.path = Some(path);
        }
    }

    pub fn set_failure(&mut self, failure: Failure, location: String) {
        self.failure = Some((failure, location));
    }

    /// Projet ouvert : plus rien ne doit rester, surtout pas un mot de passe.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn show(&mut self, ui: &mut Ui, env: &HomeEnv<'_>, out: &mut Vec<Action>) {
        let palette = Palette::of(ui.ctx());
        let full = ui.max_rect();
        drafting_table(ui, full, palette);

        let margin = if full.width() < 760.0 { 12.0 } else { 40.0 };
        let size = vec2(
            (full.width() - 2.0 * margin).min(820.0),
            (full.height() - 2.0 * margin).min(640.0),
        );
        let sheet = Rect::from_center_size(full.center(), size);
        let ink = Stroke::new(1.0, palette.ink);
        ui.painter()
            .rect(sheet, 0, palette.sheet, ink, StrokeKind::Inside);
        let border = sheet.shrink(6.0);
        ui.painter()
            .rect_stroke(border, 0, Stroke::new(2.0, palette.ink), StrokeKind::Inside);

        let (body, block) = border
            .shrink(2.0)
            .split_top_bottom_at_y(border.bottom() - 42.0);
        let padding = if body.width() < 620.0 { 16.0 } else { 36.0 };
        let content = body.shrink2(vec2(
            padding,
            if body.height() < 420.0 { 14.0 } else { 30.0 },
        ));
        let builder = UiBuilder::new().id_salt("home").max_rect(content);
        ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(body);
            ui.visuals_mut().panel_fill = palette.sheet;
            // Le tout défile : en petite fenêtre agrandie, les récents restent accessibles.
            ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| self.content(ui, env, palette, out));
        });
        self.block(ui, block, env, palette, out);
        self.dialogs(ui.ctx(), env, out);
    }

    fn content(&self, ui: &mut Ui, env: &HomeEnv<'_>, palette: &Palette, out: &mut Vec<Action>) {
        let tr = |key| env.lang.tr(key);
        ui.horizontal(|ui| {
            let (mark, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
            icons::paint_mark(ui.painter(), mark, palette);
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let title = RichText::new("ArchiBald").font(FontId::new(24.0, theme::semibold()));
                let title = ui.label(title);
                title.widget_info(|| WidgetInfo::labeled(Role::Heading, true, "ArchiBald"));
                ui.add(
                    Label::new(RichText::new(tr("home.tagline")).color(palette.ink_soft)).wrap(),
                );
            });
        });
        ui.add_space(18.0);

        ui.add_enabled_ui(env.opening.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                let new = widgets::button(ui, Look::Accent, Some(Icon::Plus), tr("home.new"));
                if new
                    .on_hover_text(keys(env.lang, "keys.new_project"))
                    .clicked()
                {
                    out.push(Action::AskNewProject);
                }
                let open = widgets::button(ui, Look::Outline, Some(Icon::Folder), tr("home.open"));
                if open.on_hover_text(keys(env.lang, "keys.open")).clicked() {
                    out.push(Action::AskOpenProject);
                }
                let remote = tr("home.remote");
                if widgets::button(ui, Look::Quiet, Some(Icon::Database), remote).clicked() {
                    out.push(Action::AskRemote(None));
                }
            });
        });
        if let Some(opening) = &env.opening {
            ui.add_space(8.0);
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
        ui.add_space(20.0);
        widgets::heading(ui, tr("home.recents"));
        ui.add_space(2.0);
        widgets::rule(ui);
        if env.settings.recents.is_empty() {
            ui.add_space(12.0);
            ui.add(Label::new(RichText::new(tr("home.no_recent")).color(palette.ink_soft)).wrap());
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_enabled_ui(env.opening.is_none(), |ui| {
            for (index, recent) in env.settings.recents.iter().enumerate() {
                ui.push_id(index, |ui| recent_row(ui, env, palette, index, recent, out));
            }
        });
    }

    /// Cartouche de la feuille : réglages et version.
    fn block(
        &self,
        ui: &mut Ui,
        rect: Rect,
        env: &HomeEnv<'_>,
        palette: &Palette,
        out: &mut Vec<Action>,
    ) {
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(1.0, palette.ink));
        let inner = rect.shrink2(vec2(12.0, 6.0));
        let builder = UiBuilder::new().id_salt("home_block").max_rect(inner);
        ui.scope_builder(builder, |ui| {
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            ui.with_layout(layout, |ui| {
                let version = concat!("ArchiBald ", env!("CARGO_PKG_VERSION"));
                ui.label(widgets::small(ui, version));
                let layout = egui::Layout::right_to_left(egui::Align::Center);
                ui.with_layout(layout, |ui| {
                    let preferences = env.lang.tr("app.preferences");
                    let button = widgets::button(ui, Look::Quiet, Some(Icon::More), preferences);
                    widgets::show_menu(&button, |ui| {
                        preferences_menu(ui, env.lang, env.settings, out);
                        let help = keys(env.lang, "keys.help");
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
        let lang = env.lang;
        let busy = env.opening.is_some();
        let failure = self.failure.as_ref().map(|(failure, _)| failure);
        let close = lang.tr("app.close");
        let closed = match &mut self.dialog {
            None => return,
            Some(HomeDialog::New(new)) => {
                let title = lang.tr("new.title");
                dialog::show(ctx, "new", title, close, 500.0, |ui, opened| {
                    ui.add_enabled_ui(!busy, |ui| new.show(ui, lang, opened, out));
                    failure.inspect(|f| show_failure(ui, lang, f, None));
                })
                .1
            }
            Some(HomeDialog::Remote(remote)) => {
                let title = lang.tr("remote.title");
                dialog::show(ctx, "remote", title, close, 500.0, |ui, opened| {
                    ui.add_enabled_ui(!busy, |ui| remote.show(ui, lang, opened, busy, out));
                    failure.inspect(|f| show_failure(ui, lang, f, None));
                })
                .1
            }
        };
        if closed {
            self.dialog = None;
            self.failure = None;
        }
    }
}

impl NewProject {
    fn show(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        JustOpened(just_opened): JustOpened,
        out: &mut Vec<Action>,
    ) {
        let (name, enter) = input(ui, lang.tr("new.name"), &mut self.name, "", false);
        if just_opened {
            name.request_focus();
        }
        ui.add_space(6.0);
        let label = widgets::field_label(ui, lang.tr("new.location"));
        let browse = lang.tr("new.browse");
        let path = self.path();
        let mut text = path.display().to_string();
        widgets::row(
            ui,
            out,
            96.0,
            |_, ui| {
                let edit = TextEdit::singleline(&mut text)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(7, 5));
                let response = ui.add(edit).labelled_by(label);
                if response.changed() {
                    self.path = Some(PathBuf::from(&text));
                }
            },
            |out, ui| {
                if widgets::button(ui, Look::Outline, None, browse).clicked() {
                    out.push(Action::ChooseNewProjectPath(path.clone()));
                }
            },
        );
        widgets::hint(ui, lang.tr("new.help"));
        let ready = !self.name.trim().is_empty();
        dialog::buttons(ui, |ui| {
            let create = ui
                .add_enabled_ui(ready, |ui| {
                    widgets::button(ui, Look::Accent, None, lang.tr("new.create"))
                })
                .inner;
            if ready && (create.clicked() || enter) {
                let location = Location::Sqlite(self.path());
                out.push(Action::Create(location, self.name.trim().to_owned()));
            }
        });
    }
}

impl Remote {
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
        if self.known {
            ui.label(tr("remote.known"));
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                let open = ui.radio(self.create.is_none(), tr("remote.open"));
                if open.clicked() {
                    self.create = None;
                }
                let create = ui.radio(self.create.is_some(), tr("remote.create"));
                if create.clicked() {
                    self.create.get_or_insert_default();
                }
            });
        }
        ui.add_space(6.0);
        if let Some(name) = &mut self.create {
            submit |= input(ui, tr("new.name"), name, "", false).1;
            ui.add_space(4.0);
        }
        let (host, enter) = ui
            .horizontal(|ui| {
                let width = ui.available_width();
                let host = ui
                    .vertical(|ui| {
                        ui.set_width(width - 98.0);
                        input(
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
                        input(ui, tr("remote.port"), &mut self.port, "5432", false)
                    })
                    .inner;
                (host.0, host.1 || port.1)
            })
            .inner;
        submit |= enter;
        ui.add_space(4.0);
        let database = &mut self.database;
        submit |= input(ui, tr("remote.database"), database, "", false).1;
        ui.add_space(4.0);
        submit |= input(ui, tr("remote.user"), &mut self.user, "", false).1;
        ui.add_space(4.0);
        let (password, enter) = input(ui, tr("remote.password"), &mut self.password, "", true);
        submit |= enter;
        if just_opened {
            if self.known { &password } else { &host }.request_focus();
        }
        widgets::hint(ui, tr("remote.password_help"));
        ui.add_space(4.0);
        ui.checkbox(&mut self.tls, tr("remote.tls"));
        if !self.tls {
            widgets::alert(ui, tr("remote.no_tls"));
        }
        let config = self.config();
        dialog::buttons(ui, |ui| {
            let text = match (busy, &self.create) {
                (true, _) => "remote.connecting",
                (false, Some(_)) => "remote.create_action",
                (false, None) => "remote.open_action",
            };
            let go = ui
                .add_enabled_ui(config.is_ok(), |ui| {
                    widgets::button(ui, Look::Accent, None, tr(text))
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
                    ui.label(widgets::small(ui, tr(missing)));
                }
            }
        });
    }
}

/// Champ d'une fenêtre, étiquette au-dessus. Renvoie aussi vrai si Entrée l'a validé.
fn input(
    ui: &mut Ui,
    label: &str,
    text: &mut String,
    hint: &str,
    password: bool,
) -> (egui::Response, bool) {
    let label = widgets::field_label(ui, label);
    let edit = TextEdit::singleline(text)
        .hint_text(hint)
        .password(password)
        .desired_width(f32::INFINITY)
        .margin(Margin::symmetric(7, 5));
    let response = ui.add(edit).labelled_by(label);
    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    (response, enter)
}

pub fn show_failure(ui: &mut Ui, lang: Lang, failure: &Failure, location: Option<&str>) {
    ui.add_space(8.0);
    widgets::alert(ui, lang.tr(failure.message_key()));
    let mut details: Vec<&str> = location.into_iter().collect();
    if !failure.detail.is_empty() {
        details.push(&failure.detail);
    }
    widgets::hint(ui, &details.join(" — "));
}

/// Fond quadrillé, comme la table de travail de l'éditeur.
fn drafting_table(ui: &Ui, rect: Rect, palette: &Palette) {
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, palette.table);
    let stroke = Stroke::new(1.0, palette.grid);
    let step = 24.0;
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

fn recent_row(
    ui: &mut Ui,
    env: &HomeEnv<'_>,
    palette: &Palette,
    index: usize,
    recent: &Recent,
    out: &mut Vec<Action>,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let (main, more) = rect.split_left_right_at_x(rect.right() - widgets::CONTROL - 4.0);
    let response = ui.interact(main, ui.scope_id().with("open"), Sense::click());
    let name = archibald_export::display_name(env.lang, &recent.name);
    let place = recent.location.display();
    let when = time_text::ago(env.lang, env.now_ms, recent.opened_at_ms);
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        WidgetInfo::labeled(Role::Button, enabled, format!("{name}, {place}, {when}"))
    });
    if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, palette.sheet_alt);
    }
    if response.has_focus() {
        widgets::focus_ring(ui, main.shrink(2.0));
    }
    let line = Stroke::new(1.0, palette.rule);
    ui.painter()
        .hline(rect.x_range(), rect.bottom() - 0.5, line);

    let small = TextStyle::Small.resolve(ui.style());
    let top = main.top() + 5.0;
    let icon = match recent.location {
        SavedLocation::Sqlite { .. } => Icon::System,
        SavedLocation::Postgres { .. } => Icon::Database,
    };
    let at = Rect::from_center_size(pos2(main.left() + 12.0, main.center().y), vec2(16.0, 16.0));
    icon.paint(ui.painter(), at, palette.ink_soft);
    let left = main.left() + 32.0;
    let date = ui.painter().text(
        pos2(main.right() - 8.0, top + 2.0),
        Align2::RIGHT_TOP,
        when,
        small.clone(),
        palette.ink_soft,
    );
    let put = |at: Pos2, text: &str, font, width: f32, color| {
        let text = WidgetText::from(text);
        let galley = text.into_galley(ui, Some(TextWrapMode::Truncate), width, font);
        ui.painter().galley(at, galley, color);
    };
    let button = TextStyle::Button.resolve(ui.style());
    put(
        pos2(left, top),
        &name,
        button,
        date.left() - left - 12.0,
        palette.ink,
    );
    let width = main.right() - left - 8.0;
    let shown = elide_start(ui, &place, &small, width);
    put(
        pos2(left, top + 18.0),
        &shown,
        small,
        width,
        palette.ink_soft,
    );
    if response.on_hover_text(&place).clicked() {
        out.push(open_recent(&recent.location));
    }

    let builder = UiBuilder::new().max_rect(more.shrink2(vec2(2.0, 8.0)));
    ui.scope_builder(builder, |ui| {
        let about = env.lang.tr_with("inspector.more_about", &[("name", &name)]);
        widgets::more_menu(ui, &about, |ui| {
            if widgets::menu_item(ui, env.lang.tr("home.forget"), None, true) {
                out.push(Action::ForgetRecent(index));
            }
        });
    });
}

fn open_recent(location: &SavedLocation) -> Action {
    match (location, location.postgres_without_password()) {
        (_, Some(config)) => Action::AskRemote(Some(Location::Postgres(config))),
        (SavedLocation::Sqlite { path }, None) => Action::Open(Location::Sqlite(path.clone())),
        (SavedLocation::Postgres { .. }, None) => Action::AskRemote(None),
    }
}

/// Coupe le début d'un chemin trop long : la fin, avec le nom du fichier, est la partie utile.
fn elide_start(ui: &Ui, text: &str, font: &FontId, width: f32) -> String {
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
        let mut new = NewProject {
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
        let mut remote = Remote::default();
        assert!(remote.tls, "encrypted by default");
        assert_eq!(remote.config().err(), Some("remote.missing_host"));
        remote.host = " db ".into();
        remote.database = "specs".into();
        assert_eq!(remote.config().err(), Some("remote.missing_user"));
        remote.user = "alice".into();
        remote.port = "99999".into();
        assert_eq!(remote.config().err(), Some("remote.bad_port"));
        remote.port = "5433".into();
        let config = remote.config().ok().unwrap();
        assert_eq!((config.host.as_str(), config.port), ("db", 5433));
        remote.create = Some("  ".into());
        assert_eq!(remote.config().err(), Some("remote.missing_name"));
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
            open_recent(&location),
            Action::AskRemote(Some(Location::Postgres(c))) if c.password.is_empty()
        ));
    }
}

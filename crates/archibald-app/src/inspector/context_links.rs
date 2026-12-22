//! Liens de contexte d'un nœud (« prises de références ») : des URL et, dans un projet SQLite,
//! des chemins relatifs à son dossier.

use super::{InspectorView, ListEdit};
use crate::{
    draft::{EditedProperty, FieldKey, with_links},
    icons::Icon,
    text_field::{Field, Label},
    widgets::{self, ButtonStyle, CONTROL_HEIGHT},
};
use archibald_canvas::theme::Palette;
use archibald_core::{ContextLink, EntityId, LinkKind, LinkReach};
use archibald_store::Location;
use egui::{Color32, Id, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::path::{Path, PathBuf};

/// Dossier auquel se rapportent les chemins locaux du projet ouvert, gardé dans le contexte egui.
#[derive(Clone, Default)]
struct ProjectFolder(Option<PathBuf>);

fn folder_id() -> Id {
    Id::unique("inspector_project_folder")
}

/// Le seul endroit qui sait quel moteur admet les chemins locaux : un fichier SQLite a un
/// dossier, une base PostgreSQL partagée n'en a pas (chacun la lit depuis sa machine).
fn local_paths_folder(location: &Location) -> Option<PathBuf> {
    if !location.supports_local_paths() {
        return None;
    }
    match location {
        Location::Sqlite(path) => Some(path.parent().map_or_else(PathBuf::new, Path::to_path_buf)),
        Location::Postgres(_) => None,
    }
}

/// À appeler par l'écran qui ouvre un projet : dit à l'inspecteur où mènent les chemins locaux.
pub fn set_project_location(ctx: &egui::Context, location: &Location) {
    let folder = ProjectFolder(local_paths_folder(location));
    ctx.data_mut(|d| d.insert_temp(folder_id(), folder));
}

fn project_folder(ctx: &egui::Context) -> Option<PathBuf> {
    ctx.data(|d| d.get_temp::<ProjectFolder>(folder_id()))
        .and_then(|f| f.0)
}

/// URL à ouvrir pour ce lien ; `None` si elle n'a pas de sens ici, ou si elle pourrait lancer
/// un programme.
fn url_to_open(link: &ContextLink, folder: Option<&Path>) -> Option<String> {
    let target = link.target.trim();
    match link.kind {
        LinkKind::Url if link.reach() == LinkReach::Unsupported => None,
        LinkKind::Url => Some(target.to_owned()),
        LinkKind::LocalPath => {
            let path = folder?.join(target);
            let text = path.to_string_lossy().replace('\\', "/");
            let text = text.trim_start_matches('/');
            Some(format!("file:///{}", encode_path(text)))
        }
    }
}

/// Un `%2e%2e` laissé tel quel serait relu `..` à l'ouverture, et sortirait du dossier sans
/// avertissement ; un `#` ou un `?` couperait le chemin.
fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/:".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Ce qu'il faut savoir avant d'ouvrir ce lien.
fn caution(link: &ContextLink) -> Option<&'static str> {
    match link.reach() {
        LinkReach::Expected => None,
        LinkReach::LocalFile => Some("inspecting.link_to_file"),
        LinkReach::OutsideProject => Some("inspecting.link_outside"),
        LinkReach::Unsupported => Some("inspecting.link_unsupported"),
    }
}

impl InspectorView<'_> {
    /// Section « Liens de contexte » d'un système ou d'une classe.
    pub(super) fn context_links_section(
        &mut self,
        ui: &mut Ui,
        target: EntityId,
        links: &[ContextLink],
    ) {
        widgets::section(ui, self.tr("inspecting.links"));
        widgets::hint(ui, self.tr("inspecting.links_help"));
        ui.add_space(6.0);
        let folder = project_folder(ui.ctx());
        for (index, link) in links.iter().enumerate() {
            ui.push_id(link.id, |ui| {
                self.context_link_row(ui, target, links, index, folder.as_deref());
            });
        }
        let adding_id = Id::unique(("adding_link", target));
        let mut adding: Option<LinkKind> = ui.data(|d| d.get_temp(adding_id)).flatten();
        if let Some(kind) = adding {
            let key = FieldKey::new(target, EditedProperty::NewLink(kind));
            let (name, hint) = match kind {
                LinkKind::Url => ("inspecting.new_url", "inspecting.url_hint"),
                LinkKind::LocalPath => ("inspecting.new_path", "inspecting.path_hint"),
            };
            let response = Field::new(key, "", Label::Named(self.tr(name)))
                .hint(self.tr(hint))
                .show(ui, &mut self.fields);
            // Le champ d'ajout disparaît quand on le quitte, écrit ou non.
            if response.lost_focus() {
                adding = None;
            }
        }
        ui.add_space(4.0);
        let lang = self.lang;
        ui.horizontal_wrapped(|ui| {
            let mut add = |ui: &mut Ui, text, kind| {
                let text = lang.tr(text);
                if widgets::button(ui, ButtonStyle::Outline, Some(Icon::Plus), text).clicked() {
                    adding = Some(kind);
                    *self.fields.focus = Some(FieldKey::new(target, EditedProperty::NewLink(kind)));
                }
            };
            add(ui, "inspecting.add_url", LinkKind::Url);
            if folder.is_some() {
                add(ui, "inspecting.add_path", LinkKind::LocalPath);
            }
        });
        let note = match folder {
            Some(_) => "inspecting.paths_sqlite_only",
            None => "inspecting.paths_unavailable",
        };
        widgets::hint(ui, self.tr(note));
        ui.data_mut(|d| d.insert_temp(adding_id, adding));
    }

    fn context_link_row(
        &mut self,
        ui: &mut Ui,
        target: EntityId,
        links: &[ContextLink],
        index: usize,
        folder: Option<&Path>,
    ) {
        let link = &links[index];
        let shown = match link.label.trim() {
            "" => link.target.clone(),
            label => label.to_owned(),
        };
        let open_id = ui.scope_id().with("open");
        let mut open: bool = ui.data(|d| d.get_temp(open_id)).unwrap_or(false);
        let more = self.tr_about("inspector.more_about", &shown);
        let url = url_to_open(link, folder);
        let palette = self.palette;
        let followed = widgets::row_with_trailing_control(
            ui,
            self,
            CONTROL_HEIGHT,
            |view, ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if view.unfold_button(ui, open, &shown) {
                    open = !open;
                }
                let (icon, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                paint_link_kind(ui, icon, link.kind, palette);
                let kind = match link.kind {
                    LinkKind::Url => view.tr("inspecting.web_link"),
                    LinkKind::LocalPath => view.tr("inspecting.local_path"),
                };
                let name = view
                    .lang
                    .tr_with("inspecting.open_link", &[("kind", kind), ("name", &shown)]);
                let text = egui::RichText::new(&shown).color(palette.project_type);
                let response = ui.add_enabled(
                    url.is_some(),
                    egui::Label::new(text).truncate().sense(Sense::click()),
                );
                let response = response.on_hover_text(&link.target);
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::accesskit::Role::Link, url.is_some(), &name)
                });
                response.clicked()
            },
            |view, ui| {
                widgets::more_menu(ui, &more, |ui| {
                    view.context_link_menu(ui, target, links, index, url.as_deref());
                });
            },
        );
        if followed && let Some(url) = &url {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
        // La cible en toutes lettres : le libellé, choisi par l'auteur du projet, peut mentir.
        if let Some(caution) = caution(link) {
            let text = format!("{} ({})", self.tr(caution), link.target.trim());
            widgets::caution(ui, &text);
        }
        if open {
            self.indented(ui, |view, ui| {
                let (field, hint) = match link.kind {
                    LinkKind::Url => ("inspecting.url", "inspecting.url_hint"),
                    LinkKind::LocalPath => ("inspecting.path", "inspecting.path_hint"),
                };
                widgets::field_label(ui, view.tr(field));
                let name = view.tr_about("inspecting.target_of_link", &shown);
                let slot = EditedProperty::LinkTarget(link.id);
                view.line_field(ui, target, slot, &link.target, (&name, hint));
                ui.add_space(4.0);
                widgets::field_label(ui, view.tr("inspecting.link_label"));
                let name = view.tr_about("inspecting.label_of_link", &shown);
                let (slot, hint) = (
                    EditedProperty::LinkLabel(link.id),
                    "inspecting.link_label_hint",
                );
                view.line_field(ui, target, slot, &link.label, (&name, hint));
            });
        }
        ui.data_mut(|d| d.insert_temp(open_id, open));
    }

    fn context_link_menu(
        &mut self,
        ui: &mut Ui,
        target: EntityId,
        links: &[ContextLink],
        index: usize,
        url: Option<&str>,
    ) {
        if widgets::menu_item(ui, self.tr("inspecting.open"), None, url.is_some())
            && let Some(url) = url
        {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
        ui.separator();
        if let Some(edit) = self.list_edit_menu(ui, index, links.len()) {
            self.execute(with_links(self.project, target, |links| {
                let link = links.remove(index);
                if let ListEdit::MoveTo(to) = edit {
                    links.insert(to, link);
                }
            }));
        }
    }
}

/// Globe pour une URL, dossier pour un chemin : le genre se lit sans la couleur.
fn paint_link_kind(ui: &Ui, rect: Rect, kind: LinkKind, palette: &Palette) {
    let color = palette.secondary_text;
    match kind {
        LinkKind::LocalPath => Icon::Folder.paint(ui.painter(), rect, color),
        LinkKind::Url => paint_globe(ui, rect, color),
    }
}

fn paint_globe(ui: &Ui, rect: Rect, color: Color32) {
    let unit = rect.width().min(rect.height()) / 16.0;
    let center = rect.center();
    let stroke = Stroke::new((1.35 * unit).max(1.0), color);
    let painter = ui.painter();
    painter.circle_stroke(center, 5.5 * unit, stroke);
    painter.line_segment(
        [
            pos2(center.x - 5.5 * unit, center.y),
            pos2(center.x + 5.5 * unit, center.y),
        ],
        stroke,
    );
    painter.add(egui::epaint::EllipseShape {
        center,
        radius: vec2(2.4, 5.5) * unit,
        fill: Color32::TRANSPARENT,
        stroke,
        angle: 0.0,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::ContextLinkId;

    fn link(kind: LinkKind, target: &str) -> ContextLink {
        ContextLink {
            id: ContextLinkId::new(),
            kind,
            target: target.into(),
            label: String::new(),
        }
    }

    #[test]
    fn only_sqlite_projects_have_a_folder_for_local_paths() {
        let file = PathBuf::from("dossier").join("Boutique.archibald");
        let folder = local_paths_folder(&Location::Sqlite(file));
        assert_eq!(folder, Some(PathBuf::from("dossier")));
        let config = archibald_store::PostgresConfig {
            host: "h".into(),
            port: 5432,
            database: "d".into(),
            user: "u".into(),
            password: String::new(),
            tls: false,
        };
        assert_eq!(local_paths_folder(&Location::Postgres(config)), None);
    }

    #[test]
    fn links_open_as_urls_and_local_paths_need_a_folder() {
        let web = link(LinkKind::Url, " https://exemple.fr ");
        assert_eq!(
            url_to_open(&web, None).as_deref(),
            Some("https://exemple.fr")
        );
        let path = link(LinkKind::LocalPath, "docs/a.md");
        assert_eq!(url_to_open(&path, None), None);
        let folder = Path::new("/projets");
        let opened = url_to_open(&path, Some(folder)).unwrap();
        assert!(opened.starts_with("file:///projets"), "{opened}");
        assert!(opened.ends_with("docs/a.md"), "{opened}");
    }

    #[test]
    fn only_harmless_addresses_open_without_a_word() {
        let refused = link(LinkKind::Url, "ms-msdt:/id PCWDiagnostic");
        assert_eq!(url_to_open(&refused, None), None);
        assert!(caution(&refused).is_some());
        let file = link(LinkKind::Url, "file:///C:/x.exe");
        assert_eq!(
            url_to_open(&file, None).as_deref(),
            Some("file:///C:/x.exe")
        );
        assert!(caution(&file).is_some());
        assert_eq!(caution(&link(LinkKind::Url, "https://exemple.fr")), None);
    }

    #[test]
    fn an_encoded_path_cannot_climb_out_of_the_project() {
        let path = link(LinkKind::LocalPath, "docs/%2e%2e/%2e%2e/a b#c.md");
        let opened = url_to_open(&path, Some(Path::new("/projets"))).unwrap();
        assert_eq!(
            opened,
            "file:///projets/docs/%252e%252e/%252e%252e/a%20b%23c.md"
        );
    }
}

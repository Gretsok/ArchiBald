//! Liens de contexte d'un nœud (« prises de références ») : des URL et, dans un projet SQLite,
//! des chemins relatifs à son dossier.

use super::View;
use crate::{
    draft::{FieldKey, Slot, with_links},
    icons::Icon,
    text_field::{Field, Label},
    widgets::{self, CONTROL, Look},
};
use archibald_canvas::theme::Palette;
use archibald_core::{ContextLink, EntityId, LinkKind};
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
#[cfg_attr(not(test), expect(dead_code, reason = "branché par l'écran d'édition"))]
pub fn local_paths_folder(location: &Location) -> Option<PathBuf> {
    match location {
        Location::Sqlite(path) => Some(path.parent().map_or_else(PathBuf::new, Path::to_path_buf)),
        Location::Postgres(_) => None,
    }
}

/// À appeler par l'écran qui ouvre un projet : dit à l'inspecteur où mènent les chemins locaux.
#[cfg_attr(not(test), expect(dead_code, reason = "branché par l'écran d'édition"))]
pub fn set_location(ctx: &egui::Context, location: &Location) {
    let folder = ProjectFolder(local_paths_folder(location));
    ctx.data_mut(|d| d.insert_temp(folder_id(), folder));
}

fn project_folder(ctx: &egui::Context) -> Option<PathBuf> {
    ctx.data(|d| d.get_temp::<ProjectFolder>(folder_id()))
        .and_then(|f| f.0)
}

/// Adresse à ouvrir pour ce lien ; `None` si elle n'a pas de sens ici.
fn address(link: &ContextLink, folder: Option<&Path>) -> Option<String> {
    let target = link.target.trim();
    match link.kind {
        LinkKind::Url if target.is_empty() => None,
        LinkKind::Url => Some(target.to_owned()),
        LinkKind::LocalPath => {
            let path = folder?.join(target);
            let text = path.to_string_lossy().replace('\\', "/");
            let text = text.trim_start_matches('/');
            Some(format!("file:///{text}"))
        }
    }
}

impl View<'_> {
    /// Section « Liens de contexte » d'un système ou d'une classe.
    pub(super) fn context_links(&mut self, ui: &mut Ui, target: EntityId, links: &[ContextLink]) {
        widgets::section(ui, self.tr("inspecting.links"));
        widgets::hint(ui, self.tr("inspecting.links_help"));
        ui.add_space(6.0);
        let folder = project_folder(ui.ctx());
        for (index, link) in links.iter().enumerate() {
            ui.push_id(link.id, |ui| {
                self.context_link(ui, target, links, index, folder.as_deref());
            });
        }
        let adding_id = Id::unique(("adding_link", target));
        let mut adding: Option<LinkKind> = ui.data(|d| d.get_temp(adding_id)).flatten();
        if let Some(kind) = adding {
            let key = FieldKey::new(target, Slot::NewLink(kind));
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
        ui.horizontal_wrapped(|ui| {
            let url = self.tr("inspecting.add_url");
            if widgets::button(ui, Look::Outline, Some(Icon::Plus), url).clicked() {
                adding = Some(LinkKind::Url);
                *self.fields.focus = Some(FieldKey::new(target, Slot::NewLink(LinkKind::Url)));
            }
            if folder.is_some() {
                let path = self.tr("inspecting.add_path");
                if widgets::button(ui, Look::Outline, Some(Icon::Plus), path).clicked() {
                    adding = Some(LinkKind::LocalPath);
                    let key = FieldKey::new(target, Slot::NewLink(LinkKind::LocalPath));
                    *self.fields.focus = Some(key);
                }
            }
        });
        let note = match folder {
            Some(_) => "inspecting.paths_sqlite_only",
            None => "inspecting.paths_unavailable",
        };
        widgets::hint(ui, self.tr(note));
        ui.data_mut(|d| d.insert_temp(adding_id, adding));
    }

    fn context_link(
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
        let more = self
            .lang
            .tr_with("inspector.more_about", &[("name", &shown)]);
        let address = address(link, folder);
        let palette = self.palette;
        let row = widgets::row(
            ui,
            self,
            CONTROL,
            |view, ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let key = if open {
                    "inspector.collapse"
                } else {
                    "inspector.expand"
                };
                let name = view.lang.tr_with(key, &[("name", &shown)]);
                let disclosure = widgets::disclosure(ui, open, &name);
                ui.ctx()
                    .accesskit_node_builder(disclosure.id, |node| node.set_expanded(open));
                if disclosure.clicked() {
                    open = !open;
                }
                let (icon, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                paint_kind(ui, icon, link.kind, palette);
                let kind = match link.kind {
                    LinkKind::Url => view.tr("inspecting.web_link"),
                    LinkKind::LocalPath => view.tr("inspecting.local_path"),
                };
                let name = view
                    .lang
                    .tr_with("inspecting.open_link", &[("kind", kind), ("name", &shown)]);
                let text = egui::RichText::new(&shown).color(palette.pencil);
                let response = ui.add_enabled(
                    address.is_some(),
                    egui::Label::new(text).truncate().sense(Sense::click()),
                );
                let response = response.on_hover_text(&link.target);
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::accesskit::Role::Link, address.is_some(), &name)
                });
                response.clicked()
            },
            |view, ui| {
                widgets::more_menu(ui, &more, |ui| {
                    view.link_menu(ui, target, links, index, address.as_deref());
                });
            },
        );
        if row && let Some(address) = &address {
            ui.ctx().open_url(egui::OpenUrl::new_tab(address));
        }
        if open {
            self.indented(ui, |view, ui| {
                let (field, hint) = match link.kind {
                    LinkKind::Url => ("inspecting.url", "inspecting.url_hint"),
                    LinkKind::LocalPath => ("inspecting.path", "inspecting.path_hint"),
                };
                widgets::field_label(ui, view.tr(field));
                let name = view
                    .lang
                    .tr_with("inspecting.target_of_link", &[("name", &shown)]);
                Field::new(
                    FieldKey::new(target, Slot::LinkTarget(link.id)),
                    &link.target,
                    Label::Named(&name),
                )
                .hint(view.tr(hint))
                .show(ui, &mut view.fields);
                ui.add_space(4.0);
                widgets::field_label(ui, view.tr("inspecting.link_label"));
                let name = view
                    .lang
                    .tr_with("inspecting.label_of_link", &[("name", &shown)]);
                Field::new(
                    FieldKey::new(target, Slot::LinkLabel(link.id)),
                    &link.label,
                    Label::Named(&name),
                )
                .hint(view.tr("inspecting.link_label_hint"))
                .show(ui, &mut view.fields);
            });
        }
        ui.data_mut(|d| d.insert_temp(open_id, open));
    }

    fn link_menu(
        &mut self,
        ui: &mut Ui,
        target: EntityId,
        links: &[ContextLink],
        index: usize,
        address: Option<&str>,
    ) {
        if widgets::menu_item(ui, self.tr("inspecting.open"), None, address.is_some())
            && let Some(address) = address
        {
            ui.ctx().open_url(egui::OpenUrl::new_tab(address));
        }
        ui.separator();
        let last = links.len().saturating_sub(1);
        let moved = |to: usize| {
            move |links: &mut Vec<ContextLink>| {
                if index < links.len() {
                    let link = links.remove(index);
                    links.insert(to.min(links.len()), link);
                }
            }
        };
        if widgets::menu_item(ui, self.tr("inspector.move_up"), None, index > 0)
            && let Some(command) = with_links(self.project, target, moved(index - 1))
        {
            self.execute(command);
        }
        if widgets::menu_item(ui, self.tr("inspector.move_down"), None, index < last)
            && let Some(command) = with_links(self.project, target, moved(index + 1))
        {
            self.execute(command);
        }
        ui.separator();
        let id = links[index].id;
        if widgets::menu_item(ui, self.tr("inspector.delete"), None, true)
            && let Some(command) =
                with_links(self.project, target, |links| links.retain(|l| l.id != id))
        {
            self.execute(command);
        }
    }
}

/// Globe pour une URL, dossier pour un chemin : le genre se lit sans la couleur.
fn paint_kind(ui: &Ui, rect: Rect, kind: LinkKind, palette: &Palette) {
    let color = palette.ink_soft;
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
        assert_eq!(address(&web, None).as_deref(), Some("https://exemple.fr"));
        let path = link(LinkKind::LocalPath, "docs/a.md");
        assert_eq!(address(&path, None), None);
        let folder = Path::new("/projets");
        let opened = address(&path, Some(folder)).unwrap();
        assert!(opened.starts_with("file:///projets"), "{opened}");
        assert!(opened.ends_with("docs/a.md"), "{opened}");
    }
}

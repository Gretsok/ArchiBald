//! Fenêtre « Modèles de données » : toutes les structures de données du projet (classes, structures,
//! énumérations, interfaces et traits), rangées par système et filtrables au clavier, avec le
//! contenu de celle qu'on désigne à côté de la liste.
//!
//! La liste est calculée une fois à l'ouverture : la fenêtre est modale. Le détail ne l'est que
//! lorsqu'on change de modèle.

use crate::{
    dialog::{self, JustOpened, ListKeys},
    elements::Element,
    icons::Icon,
    kinds::{CLASS_KINDS, class_kind_key},
    marked_text::append_marked,
    motion,
    rank::{fold_case_and_accents, rank_folded},
    types::ClassLabels,
    widgets::{self, ButtonStyle},
};
use archibald_canvas::theme::{self, Palette};
use archibald_core::{Class, ClassId, ClassKind, EntityId, Project, TypeRef};
use archibald_export::{display_name, path_label};
use archibald_i18n::Lang;
use egui::{
    Align2, FontId, Key, Label, Modifiers, Rect, Response, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, TextFormat, TextStyle, Ui, UiBuilder,
    accesskit::{self, Role},
    pos2,
    text::LayoutJob,
    vec2,
};
use std::collections::BTreeSet;

const ROW: f32 = 34.0;
const WIDTH: f32 = 860.0;
/// Usages montrés pour un modèle : un identifiant peut servir partout.
const MAX_SHOWN_USERS: usize = 12;

/// Une structure de données, et de quoi la ranger et la retrouver.
struct Model {
    id: ClassId,
    kind: ClassKind,
    name: String,
    /// Rang de son système dans [`ModelIndex::places`].
    place: usize,
    /// Sans casse ni accent : son nom, puis son chemin et le nom de ses membres.
    searched_name: String,
    searched_rest: String,
}

impl Model {
    /// Chaque mot de `query`, déjà passée par `fold_case_and_accents`, se trouve quelque part.
    fn matches_query(&self, query: &str) -> bool {
        query.split_whitespace().all(|word| {
            rank_folded(word, &self.searched_name).is_some() || self.searched_rest.contains(word)
        })
    }
}

struct ModelIndex {
    /// Dans l'ordre du projet, puis par nom dans chaque système.
    models: Vec<Model>,
    /// Chemins des systèmes qui ont au moins un modèle.
    places: Vec<String>,
}

impl ModelIndex {
    fn new(project: &Project, lang: Lang) -> Self {
        let (mut models, mut places) = (Vec::new(), Vec::new());
        for system in project.in_hierarchical_order(|kind| kind.accepts_classes()) {
            let mut classes: Vec<_> = project.classes_of(system).collect();
            if classes.is_empty() {
                continue;
            }
            classes.sort_by_cached_key(|c| (fold_case_and_accents(&c.name), c.id));
            let place = path_label(project, system, lang);
            for class in classes {
                let mut rest = place.clone();
                let attributes = project.attributes_of(class.id);
                let methods = project.methods_of(class.id);
                let members = attributes.iter().map(|a| &a.name);
                for name in members.chain(methods.iter().map(|m| &m.name)) {
                    rest.push(' ');
                    rest.push_str(name);
                }
                models.push(Model {
                    id: class.id,
                    kind: class.kind,
                    name: display_name(lang, &class.name),
                    place: places.len(),
                    searched_name: fold_case_and_accents(&class.name),
                    searched_rest: fold_case_and_accents(&rest),
                });
            }
            places.push(place);
        }
        Self { models, places }
    }

    fn count(&self, kind: Option<ClassKind>) -> usize {
        let accepted = |m: &&Model| kind.is_none_or(|kind| m.kind == kind);
        self.models.iter().filter(accepted).count()
    }

    /// Modèles à montrer et lignes de la liste : chaque système précède les siens.
    fn visible(&self, kind: Option<ClassKind>, query: &str) -> (Vec<usize>, Vec<Row>) {
        let query = fold_case_and_accents(query);
        let (mut shown, mut rows) = (Vec::new(), Vec::new());
        let mut place = None;
        for (index, model) in self.models.iter().enumerate() {
            if kind.is_some_and(|kind| model.kind != kind) || !model.matches_query(&query) {
                continue;
            }
            if place.replace(model.place) != Some(model.place) {
                rows.push(Row::Place(model.place));
            }
            rows.push(Row::Model(shown.len()));
            shown.push(index);
        }
        (shown, rows)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    /// Rang dans [`ModelIndex::places`].
    Place(usize),
    /// Rang parmi les modèles montrés.
    Model(usize),
}

/// Un attribut, une variante ou une méthode, en toutes lettres.
struct MemberText {
    name: String,
    /// « : Montant » ou « (moyen: Carte) → Reçu ».
    rest: String,
    /// Son type vise une structure du projet.
    of_project: bool,
    description: String,
}

struct MemberList {
    title: &'static str,
    exhaustive: bool,
    members: Vec<MemberText>,
}

/// Le contenu du modèle désigné, prêt à montrer.
struct Detail {
    id: ClassId,
    kind: ClassKind,
    name: String,
    place: String,
    description: String,
    comment: String,
    /// « Implémente » ou « Étend », et ce qu'il implémente ; vide si rien.
    implements: (&'static str, String),
    lists: Vec<MemberList>,
    implemented_by: Vec<Element>,
    used_by: Vec<Element>,
    hidden_users: usize,
}

impl Detail {
    fn new(project: &Project, labels: &ClassLabels, lang: Lang, class: &Class) -> Self {
        let from = class.system;
        let shown_type = |ty: &TypeRef| labels.display(project, ty, from);
        let attributes = project.attributes_of(class.id).into_iter().map(|a| {
            let ty = shown_type(&a.spec.ty);
            MemberText {
                name: display_name(lang, &a.name),
                rest: if ty.is_empty() { ty } else { format!(": {ty}") },
                of_project: !a.spec.classes().is_empty(),
                description: a.description.trim().to_owned(),
            }
        });
        let methods = project
            .methods_of(class.id)
            .into_iter()
            .map(|m| MemberText {
                name: display_name(lang, &m.name),
                rest: labels.signature(project, lang, m),
                of_project: false,
                description: m.description.trim().to_owned(),
            });
        let lists = [
            MemberList {
                title: match class.kind {
                    ClassKind::Enumeration => "inspecting.variants",
                    _ => "inspector.attributes",
                },
                exhaustive: class.attributes_exhaustive,
                members: attributes.collect(),
            },
            MemberList {
                title: "inspector.methods",
                exhaustive: class.methods_exhaustive,
                members: methods.collect(),
            },
        ];
        let is_silent = |list: &MemberList| list.members.is_empty() && !list.exhaustive;
        let users: BTreeSet<_> = project.users_of(class.id).into_iter().collect();
        let (implementers, users): (Vec<_>, Vec<_>) = users
            .into_iter()
            .partition(|id| matches!(id, EntityId::Class(_)));
        let named = |ids: Vec<EntityId>| {
            let ids = ids.into_iter().take(MAX_SHOWN_USERS);
            ids.map(|id| Element::new(project, lang, id)).collect()
        };
        let hidden = |ids: &[EntityId]| ids.len().saturating_sub(MAX_SHOWN_USERS);
        let implements: Vec<_> = class.implements.iter().map(shown_type).collect();
        Self {
            id: class.id,
            kind: class.kind,
            name: display_name(lang, &class.name),
            place: path_label(project, class.system, lang),
            description: class.description.trim().to_owned(),
            comment: class.comment.trim().to_owned(),
            implements: (
                if class.kind.is_contract() {
                    "inspecting.extends"
                } else {
                    "inspecting.implements"
                },
                implements.join(", "),
            ),
            lists: lists.into_iter().filter(|list| !is_silent(list)).collect(),
            hidden_users: hidden(&implementers) + hidden(&users),
            implemented_by: named(implementers),
            used_by: named(users),
        }
    }
}

pub type Outcome = dialog::Outcome<EntityId>;

pub struct ModelsDialog {
    index: ModelIndex,
    kind: Option<ClassKind>,
    query: String,
    /// Rangs, dans l'index, des modèles montrés.
    shown: Vec<usize>,
    rows: Vec<Row>,
    /// Rang du modèle désigné, parmi ceux montrés.
    highlighted: usize,
    detail: Option<Detail>,
}

impl ModelsDialog {
    pub fn new(project: &Project, lang: Lang) -> Self {
        let index = ModelIndex::new(project, lang);
        let (shown, rows) = index.visible(None, "");
        Self {
            index,
            kind: None,
            query: String::new(),
            shown,
            rows,
            highlighted: 0,
            detail: None,
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        project: &Project,
        labels: &ClassLabels,
        lang: Lang,
    ) -> Outcome {
        let title = lang.tr("models.title");
        let close = lang.tr("app.close");
        Outcome::new(dialog::show_dialog(
            ctx,
            "models",
            title,
            close,
            WIDTH,
            |ui, just_opened| self.show_content(ui, (project, labels), lang, just_opened),
        ))
    }

    fn highlighted_id(&self) -> Option<ClassId> {
        let index = *self.shown.get(self.highlighted)?;
        Some(self.index.models[index].id)
    }

    /// Après un changement du filtre ; garde le modèle désigné s'il est toujours là.
    fn rebuild_rows(&mut self) {
        let current = self.highlighted_id();
        (self.shown, self.rows) = self.index.visible(self.kind, &self.query);
        let models = &self.index.models;
        let kept = (self.shown.iter()).position(|i| Some(models[*i].id) == current);
        self.highlighted = kept.unwrap_or(0);
    }

    fn show_content(
        &mut self,
        ui: &mut Ui,
        (project, labels): (&Project, &ClassLabels),
        lang: Lang,
        JustOpened(just_opened): JustOpened,
    ) -> Option<EntityId> {
        let search = ui.scope_id().with("filter");
        // Dans la liste des genres ou sur un bouton du détail, les touches leur appartiennent.
        let in_list = ui.memory(|m| m.focused()).is_none_or(|id| id == search);
        let keys = in_list.then(|| ListKeys::take(ui));
        let mut moved = false;
        let mut picked = None;
        if let Some(keys) = &keys {
            self.highlighted = keys.next_index(self.highlighted, self.shown.len());
            moved = keys.moves();
            if keys.enter {
                picked = self.highlighted_id().map(EntityId::Class);
            }
        }

        self.show_filters(ui, lang, search, just_opened);
        ui.add_space(10.0);
        if self.shown.is_empty() {
            let empty = if self.index.models.is_empty() {
                "models.none"
            } else {
                "models.no_result"
            };
            ui.add_space(8.0);
            widgets::hint(ui, lang.tr(empty));
            ui.add_space(8.0);
        } else {
            let height = (ui.ctx().content_rect().height() - 250.0).clamp(ROW * 4.0, 520.0);
            let width = ui.available_width();
            let list_width = (width * 0.42).min(360.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.allocate_ui(vec2(list_width, height), |ui| {
                    ui.set_width(list_width);
                    self.show_list(ui, lang, height, moved);
                });
                ui.add_space(20.0);
                ui.vertical(|ui| {
                    ui.set_width(width - list_width - 20.0);
                    let found = self.show_detail(ui, (project, labels), lang, height);
                    picked = picked.or(found);
                });
            });
        }
        ui.add_space(10.0);
        widgets::hint(ui, lang.tr("models.help"));
        picked
    }

    /// Le genre voulu, puis la recherche.
    fn show_filters(&mut self, ui: &mut Ui, lang: Lang, search: egui::Id, just_opened: bool) {
        let mut filtered = false;
        let texts: Vec<_> = std::iter::once(None)
            .chain(CLASS_KINDS.map(Some))
            .map(|kind| {
                let name = lang.tr(kind.map_or("models.all", class_kind_key));
                (kind, format!("{name} · {}", self.index.count(kind)))
            })
            .collect();
        let options: Vec<_> = texts.iter().map(|(k, text)| (*k, text.as_str())).collect();
        let current = options.iter().find(|(kind, _)| *kind == self.kind);
        ui.horizontal(|ui| {
            // Aussi haute que la recherche, à côté d'elle.
            ui.spacing_mut().interact_size.y = widgets::SEARCH_HEIGHT;
            let combo = widgets::combo("model_kind")
                .selected_text(current.map_or("", |(_, text)| text))
                .width(170.0);
            let (response, chosen) = widgets::combo_choice(ui, combo, self.kind, &options);
            response.accessible_name(lang.tr("models.shown"));
            if let Some(kind) = chosen {
                self.kind = kind;
                filtered = true;
            }
            let (hint, name) = (lang.tr("models.filter_hint"), lang.tr("models.filter"));
            let field = widgets::search_field(ui, search, &mut self.query, hint, name);
            if just_opened || filtered {
                field.request_focus();
            }
            filtered |= field.changed();
        });
        if filtered {
            self.rebuild_rows();
        }
    }

    /// Seules les lignes à l'écran sont dessinées : un grand projet a des milliers de modèles.
    fn show_list(&mut self, ui: &mut Ui, lang: Lang, height: f32, moved: bool) {
        let list_id = ui.scope_id().with("list");
        let highlighted = self.highlighted;
        let row_id = |shown: usize| list_id.with(self.index.models[self.shown[shown]].id);
        let active = row_id(highlighted).accesskit_id();
        let mut clicked = None;
        let scrolled = dialog::scrolled_list("model_rows", height);
        scrolled.show_viewport(ui, |ui, viewport| {
            let size = vec2(ui.available_width(), ROW * self.rows.len() as f32);
            let (whole, _) = ui.allocate_exact_size(size, Sense::hover());
            let list = ui.interact(whole, list_id, Sense::hover());
            ui.ctx().accesskit_node_builder(list.id, |node| {
                node.set_role(Role::ListBox);
                node.set_label(lang.tr("models.list"));
                node.set_active_descendant(active);
            });
            let at = |position: usize| {
                let min = whole.min + vec2(0.0, ROW * position as f32);
                Rect::from_min_size(min, vec2(whole.width(), ROW))
            };
            let first = (viewport.top() / ROW).floor().max(0.0) as usize;
            let last = (viewport.bottom() / ROW).ceil().max(0.0) as usize;
            let designated = self.rows.iter().position(|r| *r == Row::Model(highlighted));
            // La ligne désignée existe toujours pour un lecteur d'écran, même hors de vue.
            let hidden = designated.filter(|d| !(first..last).contains(d));
            if moved && let Some(position) = designated {
                ui.scroll_to_rect(at(position), None);
            }
            let inside = UiBuilder::new()
                .id_salt("model_items")
                .max_rect(whole)
                .accessibility_parent(list_id);
            ui.scope_builder(inside, |ui| {
                for position in (first..last.min(self.rows.len())).chain(hidden) {
                    match self.rows[position] {
                        Row::Place(place) => {
                            paint_place(ui, at(position), &self.index.places[place]);
                        }
                        Row::Model(shown) => {
                            let id = row_id(shown);
                            let response = ui.interact(at(position), id, Sense::click());
                            self.describe_model(&response, shown, lang);
                            self.paint_model(ui, &response, shown, lang);
                            if response.clicked() {
                                clicked = Some(shown);
                            }
                        }
                    }
                }
            });
        });
        if let Some(shown) = clicked {
            self.highlighted = shown;
        }
    }

    /// Ce qu'un lecteur d'écran dit de la ligne : genre, nom et emplacement.
    fn describe_model(&self, response: &Response, shown: usize, lang: Lang) {
        let model = &self.index.models[self.shown[shown]];
        let kind = lang.tr(class_kind_key(model.kind));
        let place = &self.index.places[model.place];
        response.ctx.accesskit_node_builder(response.id, |node| {
            node.set_role(Role::ListBoxOption);
            node.set_label(format!("{kind} {}, {place}", model.name));
            node.set_selected(shown == self.highlighted);
            node.set_position_in_set(shown + 1);
            node.set_size_of_set(self.shown.len());
            node.add_action(accesskit::Action::Click);
        });
    }

    fn paint_model(&self, ui: &Ui, response: &Response, shown: usize, lang: Lang) {
        let rect = response.rect;
        if !ui.is_rect_visible(rect) {
            return;
        }
        let model = &self.index.models[self.shown[shown]];
        let palette = Palette::of(ui.ctx());
        let painter = ui.painter();
        let radius = theme::RADIUS_CONTROL - 2;
        let hover = motion::hover_progress(response);
        if shown == self.highlighted {
            // Fond allégé et anneau : la ligne active se voit sans dépendre de la seule teinte.
            painter.rect_filled(rect, radius, palette.selection_halo());
            let ring = Stroke::new(2.0, palette.accent);
            painter.rect_stroke(rect, radius, ring, StrokeKind::Inside);
        } else if hover > 0.0 {
            let fill = palette.alternate_card_background.gamma_multiply(hover);
            painter.rect_filled(rect, radius, fill);
        }
        let icon =
            Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(16.0, 16.0));
        Icon::of_class(model.kind).paint(painter, icon, palette.text);
        let kind = painter.text(
            rect.right_center() - vec2(10.0, 0.0),
            Align2::RIGHT_CENTER,
            lang.tr(class_kind_key(model.kind)),
            TextStyle::Small.resolve(ui.style()),
            palette.secondary_text,
        );
        let left = icon.right() + 9.0;
        let mut job = LayoutJob::default();
        let font = FontId::proportional(13.5);
        let bold = FontId::new(13.5, theme::semibold_font());
        append_marked(
            &mut job,
            &model.name,
            &self.query,
            (&font, &bold),
            palette.text,
        );
        job.wrap.max_width = (kind.left() - 8.0 - left).max(20.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = painter.layout_job(job);
        let at = pos2(left, rect.center().y - galley.size().y / 2.0);
        painter.galley(at, galley, palette.text);
    }

    /// Le modèle désigné ; renvoie l'élément où aller.
    fn show_detail(
        &mut self,
        ui: &mut Ui,
        (project, labels): (&Project, &ClassLabels),
        lang: Lang,
        height: f32,
    ) -> Option<EntityId> {
        let id = self.highlighted_id()?;
        if self.detail.as_ref().is_none_or(|detail| detail.id != id) {
            let class = project.class(id);
            self.detail = class.map(|class| Detail::new(project, labels, lang, class));
        }
        let Some(detail) = &self.detail else {
            // Supprimé ailleurs pendant que la fenêtre est ouverte.
            widgets::hint(ui, lang.tr("command.not_found"));
            return None;
        };
        // Au clavier, sans quitter la recherche : un long modèle dépasse la fenêtre.
        let page = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let pages =
            f32::from(u8::from(page(Key::PageUp))) - f32::from(u8::from(page(Key::PageDown)));
        ScrollArea::vertical()
            .id_salt(("model", id))
            .max_height(height)
            .auto_shrink(false)
            .show(ui, |ui| {
                if pages != 0.0 {
                    ui.scroll_with_delta(vec2(0.0, pages * height * 0.8));
                }
                // Les anneaux de focus ne sont pas rognés, ni couverts par la barre.
                let margin = egui::Margin {
                    left: 4,
                    right: 14,
                    top: 4,
                    bottom: 4,
                };
                let frame = egui::Frame::new().inner_margin(margin);
                frame.show(ui, |ui| detail.show(ui, lang)).inner
            })
            .inner
    }
}

fn paint_place(ui: &Ui, rect: Rect, place: &str) {
    let palette = Palette::of(ui.ctx());
    let font = FontId::new(12.0, theme::semibold_font());
    let galley = widgets::elided_line(ui, place, rect.width() - 20.0, font);
    let at = pos2(rect.left() + 10.0, rect.bottom() - 6.0 - galley.size().y);
    ui.painter().galley(at, galley, palette.secondary_text);
}

impl Detail {
    fn show(&self, ui: &mut Ui, lang: Lang) -> Option<EntityId> {
        let palette = Palette::of(ui.ctx());
        let kind = lang.tr(class_kind_key(self.kind));
        ui.horizontal(|ui| widgets::eyebrow(ui, Icon::of_class(self.kind), kind, palette));
        ui.add_space(4.0);
        widgets::title_text(ui, &self.name, 18.0);
        widgets::hint(ui, &self.place);
        for text in [&self.description, &self.comment] {
            if !text.is_empty() {
                ui.add_space(6.0);
                ui.label(text);
            }
        }
        let (title, implements) = &self.implements;
        if !implements.is_empty() {
            ui.add_space(8.0);
            widgets::field_label(ui, lang.tr(title));
            ui.label(RichText::new(implements).text_style(TextStyle::Monospace));
        }
        ui.add_space(10.0);
        let go = lang.tr("models.go_to");
        let go = widgets::button(ui, ButtonStyle::Outline, Some(Icon::ArrowRight), go).clicked();
        let mut picked = go.then_some(EntityId::Class(self.id));
        if self.lists.is_empty() {
            ui.add_space(10.0);
            widgets::hint(ui, lang.tr("models.empty"));
        }
        for list in &self.lists {
            list.show(ui, lang);
        }
        for (title, elements) in [
            ("inspecting.implemented_by", &self.implemented_by),
            ("models.used_by", &self.used_by),
        ] {
            if elements.is_empty() {
                continue;
            }
            widgets::section(ui, lang.tr(title));
            for element in elements {
                let tile = ui.push_id(element.id, |ui| element.tile(ui, &element.name));
                if tile.inner.clicked() {
                    picked = Some(element.id);
                }
            }
        }
        if self.hidden_users > 0 {
            let (one, many) = ("inspecting.more_uses_one", "inspecting.more_uses_many");
            widgets::hint(ui, &widgets::count_text(lang, self.hidden_users, one, many));
        }
        picked
    }
}

impl MemberList {
    fn show(&self, ui: &mut Ui, lang: Lang) {
        let palette = Palette::of(ui.ctx());
        widgets::section(ui, lang.tr(self.title));
        if self.exhaustive {
            widgets::hint(ui, lang.tr("common.exhaustive"));
        }
        let mono = TextStyle::Monospace.resolve(ui.style());
        for member in &self.members {
            let mut job = LayoutJob::default();
            let color = if member.of_project {
                palette.project_type
            } else {
                palette.secondary_text
            };
            for (text, color) in [(&member.name, palette.text), (&member.rest, color)] {
                job.append(text, 0.0, TextFormat::simple(mono.clone(), color));
            }
            ui.add(Label::new(job).wrap());
            if !member.description.is_empty() {
                ui.indent("description", |ui| widgets::hint(ui, &member.description));
            }
            ui.add_space(2.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{
        Attribute, AttributeId, Change, ChangeSet, Entity, Position, System, SystemId, TypeSpec,
    };

    fn add(project: &mut Project, entity: impl Into<Entity>) {
        project.apply(&ChangeSet(vec![Change::created(entity)]));
    }

    fn class(p: &mut Project, system: SystemId, name: &str, kind: ClassKind) -> ClassId {
        let mut class = Class::new(system, name, Position::default());
        class.kind = kind;
        let id = class.id;
        add(p, class);
        id
    }

    /// Boutique : `Client` ; Boutique / Ventes : `Commande` (attribut « état ») et `État`.
    fn shop() -> Project {
        let mut p = Project::new("Boutique");
        let root = p.root();
        let sales = System::new(Some(root), "Ventes", Position::default());
        let sales_id = sales.id;
        add(&mut p, sales);
        let status = class(&mut p, sales_id, "État", ClassKind::Enumeration);
        let order = class(&mut p, sales_id, "Commande", ClassKind::Struct);
        class(&mut p, root, "Client", ClassKind::Class);
        add(
            &mut p,
            Attribute {
                id: AttributeId::new(),
                class: order,
                name: "suivi".into(),
                description: String::new(),
                spec: TypeSpec {
                    ty: TypeRef::Class(status),
                    ..TypeSpec::default()
                },
                order: 0,
                comment: String::new(),
            },
        );
        p
    }

    fn shape(index: &ModelIndex, kind: Option<ClassKind>, query: &str) -> Vec<String> {
        let (shown, rows) = index.visible(kind, query);
        let text = |row: Row| match row {
            Row::Place(place) => format!("[{}]", index.places[place]),
            Row::Model(i) => index.models[shown[i]].name.clone(),
        };
        rows.into_iter().map(text).collect()
    }

    #[test]
    fn models_are_listed_under_their_system() {
        let index = ModelIndex::new(&shop(), Lang::Fr);
        assert_eq!(
            shape(&index, None, ""),
            [
                "[Boutique]",
                "Client",
                "[Boutique / Ventes]",
                "Commande",
                "État"
            ]
        );
        assert_eq!(index.count(None), 3);
        assert_eq!(index.count(Some(ClassKind::Struct)), 1);
        assert_eq!(index.count(Some(ClassKind::Trait)), 0);
    }

    #[test]
    fn a_model_is_found_by_its_name_kind_place_or_members() {
        let index = ModelIndex::new(&shop(), Lang::Fr);
        assert_eq!(shape(&index, None, "etat"), ["[Boutique / Ventes]", "État"]);
        assert_eq!(
            shape(&index, None, "SUIVI"),
            ["[Boutique / Ventes]", "Commande"]
        );
        assert_eq!(shape(&index, None, "ventes").len(), 3);
        assert_eq!(shape(&index, None, "ventes suivi").len(), 2);
        let structures = Some(ClassKind::Struct);
        assert_eq!(shape(&index, structures, "").len(), 2);
        assert!(shape(&index, structures, "client").is_empty());
    }
}

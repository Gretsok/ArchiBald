//! Panneau de droite : tout ce qu'on peut lire et modifier de la sélection.

#[cfg(test)]
mod bench;
mod class;
mod context_links;
mod dependencies;
mod dependency;
mod fields;
mod io;
mod kind;
mod members;
mod metadata;
mod removed;
mod several_nodes;
mod system;

// Appelé par l'écran d'édition dès qu'un projet est ouvert : sans cela, l'inspecteur ne
// propose pas de chemin local.
pub use context_links::set_project_location;
// Le choix de la cible d'un nouveau renvoi suit les mêmes règles que l'inspecteur.
pub(crate) use kind::{TargetRefusal, refusal_key, target_refusal};

use crate::{
    action::{Action, PickerPurpose},
    draft::{EditedProperty, FieldKey},
    icons::Icon,
    motion,
    text_field::{Field, FieldEditing, Label},
    types::ClassLabels,
    widgets,
};
use archibald_canvas::theme::motion::ease_out;
use archibald_canvas::{Selection, theme::Palette};
use archibald_core::{
    ClassId, Command, DependencyId, Entity, EntityId, NodeId, Project, SystemId, Use,
};
use archibald_export::display_name;
use archibald_i18n::Lang;
use egui::{Margin, ScrollArea, Ui, collapsing_header::CollapsingState, emath::TSTransform, vec2};
use std::collections::{BTreeSet, HashSet};

/// Fondu d'un élément à l'autre.
const SWITCH: f32 = 0.18;

pub struct InspectorView<'a> {
    pub project: &'a Project,
    /// Le même, avec ce que la transaction ouverte a supprimé.
    pub shown: &'a Project,
    pub labels: &'a ClassLabels,
    pub lang: Lang,
    pub palette: &'a Palette,
    pub fields: FieldEditing<'a>,
    /// Membres et champs dépliés.
    pub expanded: &'a mut HashSet<EntityId>,
    /// Ce qui explique la dépendance montrée, déduit du projet ; vide pour tout autre sujet.
    pub uses: &'a [Use],
    pub out: &'a mut Vec<Action>,
}

/// Ce que montre l'inspecteur pour cette sélection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InspectedSubject {
    /// Rien n'est sélectionné : le système dont le graphe est ouvert.
    Open(SystemId),
    System(SystemId),
    Class(ClassId),
    Dependency(DependencyId),
    Several(BTreeSet<NodeId>),
    /// Seulement des éléments supprimés par la transaction ouverte.
    Removed(Selection),
}

impl InspectedSubject {
    pub fn from_selection(selection: &Selection, open: SystemId) -> Self {
        if let Some(dependency) = selection.dependency {
            return Self::Dependency(dependency);
        }
        match selection.nodes.first() {
            None => Self::Open(open),
            Some(_) if selection.nodes.len() > 1 => Self::Several(selection.nodes.clone()),
            Some(NodeId::System(id)) => Self::System(*id),
            Some(NodeId::Class(id)) => Self::Class(*id),
        }
    }
}

impl<'a> InspectorView<'a> {
    pub fn show(&mut self, ui: &mut Ui, subject: &InspectedSubject) {
        let key = format!("{subject:?}");
        // Passer d'un élément à l'autre : le nouveau monte un peu en fondu. Rien n'attend la fin.
        let arrival =
            motion::appearance_progress(ui.ctx(), ui.scope_id().with(("subject", &key)), SWITCH);
        let eased = ease_out(arrival);
        ScrollArea::vertical()
            // Chaque élément garde sa propre position de défilement.
            .id_salt(key)
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.multiply_opacity(eased);
                let rise = TSTransform::from_translation(vec2(0.0, 6.0 * (1.0 - eased)));
                motion::paint_transformed(ui, rise, |ui| {
                    egui::Frame::new()
                        .inner_margin(Margin {
                            left: 20,
                            right: 20,
                            top: 16,
                            bottom: 28,
                        })
                        .show(ui, |ui| match subject {
                            InspectedSubject::Open(id) => self.show_system(ui, *id, true),
                            InspectedSubject::System(id) => self.show_system(ui, *id, false),
                            InspectedSubject::Class(id) => self.show_class(ui, *id),
                            InspectedSubject::Dependency(id) => self.show_dependency(ui, *id),
                            InspectedSubject::Several(nodes) => self.show_several_nodes(ui, nodes),
                            InspectedSubject::Removed(selection) => {
                                self.show_removed(ui, selection)
                            }
                        });
                });
            });
    }

    fn tr(&self, key: &'static str) -> &'static str {
        self.lang.tr(key)
    }

    /// Texte traduit qui parle de l'élément `name`.
    fn tr_about(&self, key: &'static str, name: &str) -> String {
        self.lang.tr_with(key, &[("name", name)])
    }

    fn shown_name(&self, name: &str) -> String {
        display_name(self.lang, name)
    }

    fn system_name(&self, id: SystemId) -> String {
        self.shown_name(self.project.system(id).map_or("", |s| &s.name))
    }

    /// Rien n'est demandé quand la modification ne changerait rien (`None`).
    fn execute(&mut self, command: impl Into<Option<Command>>) {
        self.out.extend(command.into().map(Action::Execute));
    }

    /// Demande la mise à jour de `entity`, modifié par `edit` : le projet affiché, lui, ne change
    /// qu'en passant par une commande.
    fn update<E: Clone + Into<Entity>>(&mut self, entity: &E, edit: impl FnOnce(&mut E)) {
        let mut edited = entity.clone();
        edit(&mut edited);
        self.execute(Command::Update(edited.into()));
    }

    /// Genre de l'élément, sous son icône, et menu de ses actions secondaires.
    fn show_header(
        &mut self,
        ui: &mut Ui,
        kind: &str,
        icon: Icon,
        menu: impl FnOnce(&mut Self, &mut Ui),
    ) {
        let more = self.tr("inspector.more");
        let palette = self.palette;
        widgets::row_with_trailing_control(
            ui,
            self,
            widgets::CONTROL_HEIGHT,
            |_, ui| {
                widgets::eyebrow(ui, icon, kind, palette);
            },
            |view, ui| {
                widgets::more_menu(ui, more, |ui| menu(view, ui));
            },
        );
        ui.add_space(6.0);
    }

    /// Le nom de l'élément affiché, en grand. `hint` : ce qu'il vaut quand il est vide.
    fn name_field(&mut self, ui: &mut Ui, target: EntityId, name: &str, hint: &str) {
        let label = Label::Visible(widgets::field_label(ui, self.tr("common.name")));
        Field::new(FieldKey::new(target, EditedProperty::Name), name, label)
            .hint(hint)
            .strong()
            .show(ui, &mut self.fields);
    }

    fn description_field(
        &mut self,
        ui: &mut Ui,
        target: EntityId,
        text: &str,
        label: &'static str,
        hint: &'static str,
    ) {
        ui.add_space(8.0);
        let label = Label::Visible(widgets::field_label(ui, self.tr(label)));
        self.paragraph_field(
            ui,
            FieldKey::new(target, EditedProperty::Description),
            text,
            label,
            hint,
        );
    }

    /// Commentaire d'un nœud : notes libres pour l'IA, plus longues que la description.
    fn comment_section(&mut self, ui: &mut Ui, target: EntityId, text: &str, owner: &str) {
        widgets::section(ui, self.tr("inspecting.comment"));
        widgets::hint(ui, self.tr("inspecting.comment_help"));
        ui.add_space(4.0);
        let name = self.tr_about("inspecting.comment_of", owner);
        let (key, label) = (
            FieldKey::new(target, EditedProperty::Comment),
            Label::Named(&name),
        );
        self.paragraph_field(ui, key, text, label, "inspecting.comment_hint");
    }

    /// Description et commentaire d'une ligne dépliée. Plusieurs peuvent l'être à la fois : le nom
    /// accessible de chaque champ dit donc de quel élément, `owner`, il parle.
    fn member_texts(
        &mut self,
        ui: &mut Ui,
        target: EntityId,
        (description, comment): (&str, &str),
        owner: &str,
    ) {
        ui.add_space(4.0);
        widgets::field_label(ui, self.tr("common.description"));
        let name = self.tr_about("inspector.description_of", owner);
        let (key, label) = (
            FieldKey::new(target, EditedProperty::Description),
            Label::Named(&name),
        );
        self.paragraph_field(ui, key, description, label, "inspector.member_hint");
        self.member_comment(ui, target, comment, owner);
    }

    fn member_comment(&mut self, ui: &mut Ui, target: EntityId, text: &str, owner: &str) {
        ui.add_space(4.0);
        widgets::field_label(ui, self.tr("inspecting.comment"));
        let name = self.tr_about("inspecting.comment_of", owner);
        let (key, label) = (
            FieldKey::new(target, EditedProperty::Comment),
            Label::Named(&name),
        );
        self.paragraph_field(ui, key, text, label, "inspecting.comment_help");
    }

    fn paragraph_field(
        &mut self,
        ui: &mut Ui,
        key: FieldKey,
        text: &str,
        label: Label<'_>,
        hint: &'static str,
    ) {
        Field::new(key, text, label)
            .hint(self.tr(hint))
            .multiline()
            .show(ui, &mut self.fields);
    }

    /// Champ d'une ligne sans étiquette propre : `name` est son nom accessible.
    fn line_field(
        &mut self,
        ui: &mut Ui,
        target: EntityId,
        slot: EditedProperty,
        text: &str,
        (name, hint): (&str, &'static str),
    ) {
        Field::new(FieldKey::new(target, slot), text, Label::Named(name))
            .hint(self.tr(hint))
            .show(ui, &mut self.fields);
    }

    /// Champ d'ajout rapide : Entrée crée l'élément et reste prête pour le suivant.
    fn quick_add(
        &mut self,
        ui: &mut Ui,
        target: EntityId,
        slot: EditedProperty,
        name: &'static str,
        hint: &'static str,
    ) {
        Field::new(FieldKey::new(target, slot), "", Label::Named(self.tr(name)))
            .hint(self.tr(hint))
            .repeat()
            .show(ui, &mut self.fields);
    }

    /// Case à cocher ; renvoie sa nouvelle valeur si elle vient de changer.
    fn changed_checkbox(
        &self,
        ui: &mut Ui,
        mut value: bool,
        text: &'static str,
        explanation: &'static str,
    ) -> Option<bool> {
        let response = widgets::checkbox(ui, &mut value, self.tr(text));
        let response = response.on_hover_text(self.tr(explanation));
        response.changed().then_some(value)
    }

    /// Entrées de menu communes : déplacer, supprimer.
    fn node_menu(&mut self, ui: &mut Ui, nodes: &[NodeId]) {
        if widgets::menu_item(ui, self.tr("inspector.move_to"), None, true) {
            let nodes = nodes.to_vec();
            self.out.push(Action::Pick(PickerPurpose::Move { nodes }));
        }
        if widgets::menu_item(ui, self.tr("inspector.delete"), None, true) {
            let ids = nodes.iter().map(|n| EntityId::from(*n)).collect();
            self.execute(Command::Delete(ids));
        }
    }

    /// Entrées de menu d'un élément d'une liste ordonnée ; renvoie ce qu'on a choisi d'en faire.
    fn list_edit_menu(&self, ui: &mut Ui, index: usize, count: usize) -> Option<ListEdit> {
        let mut edit = None;
        if widgets::menu_item(ui, self.tr("inspector.move_up"), None, index > 0) {
            edit = Some(ListEdit::MoveTo(index - 1));
        }
        let is_last = index + 1 >= count;
        if widgets::menu_item(ui, self.tr("inspector.move_down"), None, !is_last) {
            edit = Some(ListEdit::MoveTo(index + 1));
        }
        ui.separator();
        if widgets::menu_item(ui, self.tr("inspector.delete"), None, true) {
            edit = Some(ListEdit::Delete);
        }
        edit
    }

    /// Ligne d'une liste ordonnée d'éléments nommés `name` : chevron qui la déplie, `content`, et
    /// menu « ⋯ ». Renvoie vrai si l'élément est déplié.
    fn unfoldable_row(
        &mut self,
        ui: &mut Ui,
        (ids, index): (&[EntityId], usize),
        name: &str,
        content: impl FnOnce(&mut Self, &mut Ui),
    ) -> bool {
        let id = ids[index];
        let open = self.expanded.contains(&id);
        let more = self.tr_about("inspector.more_about", name);
        widgets::row_with_trailing_control(
            ui,
            self,
            widgets::CONTROL_HEIGHT,
            |view, ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if view.unfold_button(ui, open, name) && !view.expanded.remove(&id) {
                    view.expanded.insert(id);
                }
                content(view, ui);
            },
            |view, ui| {
                widgets::more_menu(ui, &more, |ui| {
                    let command = match view.list_edit_menu(ui, index, ids.len()) {
                        Some(ListEdit::MoveTo(to)) => reorder(view.project, ids, index, to),
                        Some(ListEdit::Delete) => Command::Delete(vec![id]),
                        None => return,
                    };
                    view.execute(command);
                });
            },
        );
        open
    }

    /// Chevron qui déplie l'élément `name` ; vrai si on vient de le presser.
    fn unfold_button(&self, ui: &mut Ui, open: bool, name: &str) -> bool {
        let key = if open {
            "inspector.collapse"
        } else {
            "inspector.expand"
        };
        let response = widgets::disclosure(ui, open, &self.tr_about(key, name));
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_expanded(open));
        response.clicked()
    }

    /// Contenu déplié, en retrait le long d'un filet ; il s'ouvre et se referme en glissant.
    fn unfolding_content(
        &mut self,
        ui: &mut Ui,
        id: EntityId,
        open: bool,
        content: impl FnOnce(&mut Self, &mut Ui),
    ) {
        let key = ui.scope_id().with(("unfold", id));
        let mut state = CollapsingState::load_with_default_open(ui.ctx(), key, open);
        state.set_open(open);
        state.show_body_unindented(ui, |ui| self.indented(ui, content));
    }

    fn indented(&mut self, ui: &mut Ui, content: impl FnOnce(&mut Self, &mut Ui)) {
        let left = ui.cursor().left() + 15.0;
        let frame = egui::Frame::new().inner_margin(Margin {
            left: 28,
            right: 0,
            top: 2,
            bottom: 8,
        });
        let shown = frame.show(ui, |ui| content(self, ui));
        let range = shown.response.rect.y_range();
        let stroke = egui::Stroke::new(1.5, self.palette.separator);
        ui.painter()
            .vline(left, range.min + 2.0..=range.max - 8.0, stroke);
    }
}

/// Ce qu'on peut faire d'un élément depuis le menu de sa ligne.
enum ListEdit {
    MoveTo(usize),
    Delete,
}

/// Place l'élément `from` au rang `to` et renumérote la liste en une étape d'annulation.
fn reorder(project: &Project, ids: &[EntityId], from: usize, to: usize) -> Command {
    let mut ids = ids.to_vec();
    let moved = ids.remove(from);
    ids.insert(to.min(ids.len()), moved);
    let updates = ids.iter().zip(0..).filter_map(|(id, rank)| {
        let mut entity = project.entity(*id)?;
        let order = match &mut entity {
            Entity::MetadataField(e) => &mut e.order,
            Entity::Attribute(e) => &mut e.order,
            Entity::Method(e) => &mut e.order,
            Entity::Parameter(e) => &mut e.order,
            Entity::IoValue(e) => &mut e.order,
            _ => return None,
        };
        *order = rank;
        Some(Command::Update(entity))
    });
    Command::Batch(updates.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{
        Attribute, AttributeId, Change, ChangeSet, Class, Position, TypeSpec, Workspace,
    };

    #[test]
    fn reordering_renumbers_the_whole_list_in_one_step() {
        let mut project = Project::new("P");
        let class = Class::new(project.root(), "C", Position::default());
        let class_id = class.id;
        project.apply(&ChangeSet(vec![Change::created(class)]));
        for name in ["a", "b", "c"] {
            // Même rang partout : cas d'une base écrite par un autre outil.
            project.apply(&ChangeSet(vec![Change::created(Attribute {
                id: AttributeId::new(),
                class: class_id,
                name: name.into(),
                description: String::new(),
                spec: TypeSpec::default(),
                order: 0,
                comment: String::new(),
            })]));
        }
        let mut workspace = Workspace::new(project);
        let names = |w: &Workspace| -> Vec<String> {
            let all = w.project().attributes_of(class_id);
            all.iter().map(|a| a.name.clone()).collect()
        };
        let before = names(&workspace);
        let ids: Vec<_> = workspace
            .project()
            .attributes_of(class_id)
            .iter()
            .map(|a| EntityId::Attribute(a.id))
            .collect();
        let command = reorder(workspace.project(), &ids, 2, 0);
        workspace.execute(command).unwrap();
        assert_eq!(names(&workspace), [&*before[2], &*before[0], &*before[1]]);
        workspace.undo();
        assert!(!workspace.can_undo());
    }

    #[test]
    fn the_subject_follows_the_selection() {
        let open = SystemId::new();
        let mut selection = Selection::default();
        assert_eq!(
            InspectedSubject::from_selection(&selection, open),
            InspectedSubject::Open(open)
        );
        let class = ClassId::new();
        selection.nodes.insert(NodeId::Class(class));
        assert_eq!(
            InspectedSubject::from_selection(&selection, open),
            InspectedSubject::Class(class)
        );
        selection.nodes.insert(NodeId::System(SystemId::new()));
        assert!(matches!(
            InspectedSubject::from_selection(&selection, open),
            InspectedSubject::Several(nodes) if nodes.len() == 2
        ));
    }
}

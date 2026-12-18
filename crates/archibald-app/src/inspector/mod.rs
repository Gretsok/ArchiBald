//! Panneau de droite : tout ce qu'on peut lire et modifier de la sélection.

mod class;
mod dependency;
mod fields;
mod links;
mod members;
mod metadata;
mod multi;
mod removed;
mod system;

use crate::{
    action::{Action, PickerPurpose},
    draft::{FieldKey, Slot},
    text_field::{Field, FieldState, Label},
    types::ClassLabels,
    widgets,
};
use archibald_canvas::{Selection, theme::Palette};
use archibald_core::{
    ClassId, Command, DependencyId, Entity, EntityId, NodeId, Passing, Project, SystemId,
};
use archibald_export::display_name;
use archibald_i18n::Lang;
use egui::{ComboBox, Margin, ScrollArea, Ui};
use std::collections::{BTreeSet, HashSet};

pub struct View<'a> {
    pub project: &'a Project,
    /// Le même, avec ce que la transaction ouverte a supprimé.
    pub shown: &'a Project,
    pub labels: &'a ClassLabels,
    pub lang: Lang,
    pub palette: &'a Palette,
    pub fields: FieldState<'a>,
    /// Membres et champs dépliés.
    pub expanded: &'a mut HashSet<EntityId>,
    pub out: &'a mut Vec<Action>,
}

/// Ce que montre l'inspecteur pour cette sélection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    /// Rien n'est sélectionné : le système dont le graphe est ouvert.
    Open(SystemId),
    System(SystemId),
    Class(ClassId),
    Dependency(DependencyId),
    Several(BTreeSet<NodeId>),
    /// Seulement des éléments supprimés par la transaction ouverte.
    Removed(Selection),
}

impl Subject {
    pub fn of(selection: &Selection, open: SystemId) -> Self {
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

impl<'a> View<'a> {
    pub fn show(&mut self, ui: &mut Ui, subject: &Subject) {
        ScrollArea::vertical()
            // Chaque élément garde sa propre position de défilement.
            .id_salt(format!("{subject:?}"))
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin {
                        left: 14,
                        right: 16,
                        top: 8,
                        bottom: 24,
                    })
                    .show(ui, |ui| match subject {
                        Subject::Open(id) => self.system(ui, *id, true),
                        Subject::System(id) => self.system(ui, *id, false),
                        Subject::Class(id) => self.class(ui, *id),
                        Subject::Dependency(id) => self.dependency(ui, *id),
                        Subject::Several(nodes) => self.several(ui, nodes),
                        Subject::Removed(selection) => self.removed(ui, selection),
                    });
            });
    }

    fn tr(&self, key: &'static str) -> &'static str {
        self.lang.tr(key)
    }

    fn name(&self, name: &str) -> String {
        display_name(self.lang, name)
    }

    fn system_name(&self, id: SystemId) -> String {
        self.name(self.project.system(id).map_or("", |s| &s.name))
    }

    fn execute(&mut self, command: Command) {
        self.out.push(Action::Execute(command));
    }

    fn update(&mut self, entity: impl Into<Entity>) {
        self.execute(Command::Update(entity.into()));
    }

    /// Genre de l'élément et menu de ses actions secondaires.
    fn header(&mut self, ui: &mut Ui, kind: &str, menu: impl FnOnce(&mut Self, &mut Ui)) {
        let more = self.tr("inspector.more");
        widgets::row(
            ui,
            self,
            widgets::CONTROL,
            |_, ui| ui.label(widgets::small(ui, kind)),
            |view, ui| {
                widgets::more_menu(ui, more, |ui| menu(view, ui));
            },
        );
    }

    /// Le nom de l'élément affiché, en grand.
    fn name_field(&mut self, ui: &mut Ui, target: EntityId, name: &str) {
        let label = widgets::field_label(ui, self.tr("common.name"));
        Field::new(
            FieldKey::new(target, Slot::Name),
            name,
            Label::Visible(label),
        )
        .hint(self.tr("common.unnamed"))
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
        ui.add_space(4.0);
        let label = widgets::field_label(ui, self.tr(label));
        Field::new(
            FieldKey::new(target, Slot::Description),
            text,
            Label::Visible(label),
        )
        .hint(self.tr(hint))
        .multiline()
        .show(ui, &mut self.fields);
    }

    /// Description d'une ligne d'une liste : plusieurs peuvent être dépliées à la fois, son nom
    /// accessible dit donc de quel élément elle parle.
    fn member_description(&mut self, ui: &mut Ui, target: EntityId, text: &str, owner: &str) {
        ui.add_space(4.0);
        widgets::field_label(ui, self.tr("common.description"));
        let name = self
            .lang
            .tr_with("inspector.description_of", &[("name", owner)]);
        Field::new(
            FieldKey::new(target, Slot::Description),
            text,
            Label::Named(&name),
        )
        .hint(self.tr("inspector.member_hint"))
        .multiline()
        .show(ui, &mut self.fields);
    }

    /// Champ d'ajout rapide : Entrée crée l'élément et reste prête pour le suivant.
    fn quick_add(&mut self, ui: &mut Ui, target: EntityId, slot: Slot, name: &'static str) {
        let name = self.tr(name);
        Field::new(FieldKey::new(target, slot), "", Label::Named(name))
            .hint(name)
            .repeat()
            .show(ui, &mut self.fields);
    }

    fn check(&self, ui: &mut Ui, value: bool, text: &str, explanation: &str) -> Option<bool> {
        let mut value = value;
        let response = ui.checkbox(&mut value, text).on_hover_text(explanation);
        response.changed().then_some(value)
    }

    fn passing_choice(
        &mut self,
        ui: &mut Ui,
        id: EntityId,
        passing: Passing,
        name: &str,
        width: f32,
    ) -> Option<Passing> {
        let text = |p| match p {
            Passing::Unspecified => self.tr("inspector.passing_none"),
            Passing::Copy => self.tr("common.copy"),
            Passing::Reference => self.tr("common.reference"),
        };
        let mut chosen = passing;
        let combo = ComboBox::from_id_salt(("passing", id))
            .selected_text(text(passing))
            .width(width)
            .truncate()
            .show_ui(ui, |ui| {
                for p in [Passing::Unspecified, Passing::Copy, Passing::Reference] {
                    ui.selectable_value(&mut chosen, p, text(p));
                }
            });
        combo.response.accessible_name(name);
        (chosen != passing).then_some(chosen)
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

    /// Monter, descendre, supprimer un élément d'une liste ordonnée.
    fn list_menu(&mut self, ui: &mut Ui, ids: &[EntityId], index: usize) {
        let last = ids.len().saturating_sub(1);
        if widgets::menu_item(ui, self.tr("inspector.move_up"), None, index > 0) {
            let command = reorder(self.project, ids, index, index - 1);
            self.execute(command);
        }
        if widgets::menu_item(ui, self.tr("inspector.move_down"), None, index < last) {
            let command = reorder(self.project, ids, index, index + 1);
            self.execute(command);
        }
        ui.separator();
        if widgets::menu_item(ui, self.tr("inspector.delete"), None, true) {
            self.execute(Command::Delete(vec![ids[index]]));
        }
    }

    /// Chevron qui déplie un élément de liste. Renvoie vrai si l'élément est déplié.
    fn disclosure(&mut self, ui: &mut Ui, id: EntityId, name: &str) -> bool {
        let open = self.expanded.contains(&id);
        let (icon, key) = if open {
            (crate::icons::Icon::ChevronDown, "inspector.collapse")
        } else {
            (crate::icons::Icon::ChevronRight, "inspector.expand")
        };
        let name = self.lang.tr_with(key, &[("name", name)]);
        let response = widgets::icon_button(ui, icon, &name);
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_expanded(open));
        if response.clicked() && !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        open
    }

    /// Contenu déplié, en retrait le long d'un filet.
    fn indented(&mut self, ui: &mut Ui, content: impl FnOnce(&mut Self, &mut Ui)) {
        let left = ui.cursor().left() + 13.0;
        let frame = egui::Frame::new().inner_margin(Margin {
            left: 24,
            right: 0,
            top: 0,
            bottom: 6,
        });
        let shown = frame.show(ui, |ui| content(self, ui));
        let range = shown.response.rect.y_range();
        let stroke = egui::Stroke::new(1.0, self.palette.rule);
        ui.painter()
            .vline(left, range.min..=range.max - 6.0, stroke);
    }
}

/// Place l'élément `from` au rang `to` et renumérote la liste en une étape d'annulation.
fn reorder(project: &Project, ids: &[EntityId], from: usize, to: usize) -> Command {
    let mut ids = ids.to_vec();
    let moved = ids.remove(from);
    ids.insert(to.min(ids.len()), moved);
    let updates = ids.iter().zip(0..).filter_map(|(id, rank)| {
        let mut entity = project.get(*id)?;
        let order = match &mut entity {
            Entity::MetadataField(e) => &mut e.order,
            Entity::Attribute(e) => &mut e.order,
            Entity::Method(e) => &mut e.order,
            Entity::Parameter(e) => &mut e.order,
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
        assert_eq!(Subject::of(&selection, open), Subject::Open(open));
        let class = ClassId::new();
        selection.nodes.insert(NodeId::Class(class));
        assert_eq!(Subject::of(&selection, open), Subject::Class(class));
        selection.nodes.insert(NodeId::System(SystemId::new()));
        assert!(matches!(
            Subject::of(&selection, open),
            Subject::Several(nodes) if nodes.len() == 2
        ));
    }
}

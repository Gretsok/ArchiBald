//! Panneau de droite : tout ce qu'on peut lire et modifier de la sélection.

#[cfg(test)]
mod bench;
mod class;
mod context_links;
mod dependency;
mod fields;
mod io;
mod kind;
mod links;
mod members;
mod metadata;
mod multi;
mod removed;
mod system;

// Appelé par l'écran d'édition dès qu'un projet est ouvert : sans cela, l'inspecteur ne
// propose pas de chemin local.
pub use context_links::set_location;
// Le choix de la cible d'un nouveau renvoi suit les mêmes règles que l'inspecteur.
pub(crate) use kind::{Refusal, refusal, refusal_key};

use crate::{
    action::{Action, PickerPurpose},
    draft::{FieldKey, Slot},
    icons::Icon,
    motion,
    text_field::{Field, FieldState, Label},
    types::ClassLabels,
    widgets,
};
use archibald_canvas::theme::motion::ease_out;
use archibald_canvas::{Selection, theme::Palette};
use archibald_core::{
    ClassId, Command, DependencyId, Entity, EntityId, NodeId, Passing, Project, SystemId,
};
use archibald_export::display_name;
use archibald_i18n::Lang;
use egui::{Margin, ScrollArea, Ui, collapsing_header::CollapsingState, emath::TSTransform, vec2};
use std::collections::{BTreeSet, HashSet};

/// Fondu d'un élément à l'autre.
const SWITCH: f32 = 0.18;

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
        let key = format!("{subject:?}");
        // Passer d'un élément à l'autre : le nouveau monte un peu en fondu. Rien n'attend la fin.
        let arrival = motion::appear(ui.ctx(), ui.scope_id().with(("subject", &key)), SWITCH);
        let eased = ease_out(arrival);
        ScrollArea::vertical()
            // Chaque élément garde sa propre position de défilement.
            .id_salt(key)
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.multiply_opacity(eased);
                let rise = TSTransform::from_translation(vec2(0.0, 6.0 * (1.0 - eased)));
                motion::painted(ui, rise, |ui| {
                    egui::Frame::new()
                        .inner_margin(Margin {
                            left: 20,
                            right: 20,
                            top: 16,
                            bottom: 28,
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

    /// Genre de l'élément, sous son icône, et menu de ses actions secondaires.
    fn header(
        &mut self,
        ui: &mut Ui,
        kind: &str,
        icon: Icon,
        menu: impl FnOnce(&mut Self, &mut Ui),
    ) {
        let more = self.tr("inspector.more");
        let palette = self.palette;
        widgets::row(
            ui,
            self,
            widgets::CONTROL,
            |_, ui| {
                widgets::eyebrow(ui, icon, kind, palette);
            },
            |view, ui| {
                widgets::more_menu(ui, more, |ui| menu(view, ui));
            },
        );
        ui.add_space(6.0);
    }

    /// Le nom de l'élément affiché, en grand.
    fn name_field(&mut self, ui: &mut Ui, target: EntityId, name: &str) {
        self.name_field_hinted(ui, target, name, self.tr("common.unnamed"));
    }

    /// Le nom, avec ce qu'il vaut quand il est vide (un renvoi porte le nom de sa cible).
    fn name_field_hinted(&mut self, ui: &mut Ui, target: EntityId, name: &str, hint: &str) {
        let label = widgets::field_label(ui, self.tr("common.name"));
        Field::new(
            FieldKey::new(target, Slot::Name),
            name,
            Label::Visible(label),
        )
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

    /// Commentaire d'un nœud : notes libres pour l'IA, plus longues que la description.
    fn comment_field(&mut self, ui: &mut Ui, target: EntityId, text: &str, owner: &str) {
        widgets::section(ui, self.tr("inspecting.comment"));
        widgets::hint(ui, self.tr("inspecting.comment_help"));
        ui.add_space(4.0);
        let name = self
            .lang
            .tr_with("inspecting.comment_of", &[("name", owner)]);
        Field::new(
            FieldKey::new(target, Slot::Comment),
            text,
            Label::Named(&name),
        )
        .hint(self.tr("inspecting.comment_hint"))
        .multiline()
        .show(ui, &mut self.fields);
    }

    /// Commentaire d'un membre déplié : son nom accessible dit de quel membre il parle.
    fn member_comment(&mut self, ui: &mut Ui, target: EntityId, text: &str, owner: &str) {
        ui.add_space(4.0);
        widgets::field_label(ui, self.tr("inspecting.comment"));
        let name = self
            .lang
            .tr_with("inspecting.comment_of", &[("name", owner)]);
        Field::new(
            FieldKey::new(target, Slot::Comment),
            text,
            Label::Named(&name),
        )
        .hint(self.tr("inspecting.comment_help"))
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
        let response = widgets::checkbox(ui, &mut value, text).on_hover_text(explanation);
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
        let combo = widgets::combo(("passing", id))
            .selected_text(text(passing))
            .width(width)
            .truncate()
            .show_ui(ui, |ui| {
                for p in [Passing::Unspecified, Passing::Copy, Passing::Reference] {
                    if widgets::menu_choice(ui, text(p), chosen == p) {
                        chosen = p;
                    }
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
        let key = if open {
            "inspector.collapse"
        } else {
            "inspector.expand"
        };
        let name = self.lang.tr_with(key, &[("name", name)]);
        let response = widgets::disclosure(ui, open, &name);
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_expanded(open));
        if response.clicked() && !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        open
    }

    /// Contenu déplié, en retrait le long d'un filet ; il s'ouvre et se referme en glissant.
    fn unfold(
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
        let stroke = egui::Stroke::new(1.5, self.palette.rule);
        ui.painter()
            .vline(left, range.min + 2.0..=range.max - 8.0, stroke);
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

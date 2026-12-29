//! Une classe : identité, attributs et méthodes.

use super::InspectorView;
use crate::{
    action::Action,
    draft::{EditedProperty, FieldKey},
    icons::Icon,
    kinds::class_kind_key,
    rank::fold_case_and_accents,
    type_field::TypeField,
    types::SuggestedClasses,
    widgets,
};
use archibald_core::{Class, ClassId, ClassKind, EntityId, NodeId, TypeRef};
use egui::{TextStyle, Ui};

impl InspectorView<'_> {
    pub(super) fn show_class(&mut self, ui: &mut Ui, id: ClassId) {
        let Some(class) = self.project.class(id) else {
            return;
        };
        let target = EntityId::Class(id);
        self.show_header(
            ui,
            self.tr(class_kind_key(class.kind)),
            Icon::of_class(class.kind),
            |view, ui| {
                let owner = EntityId::System(class.system);
                if widgets::menu_item(ui, view.tr("inspector.show_owner"), None, true) {
                    view.out.push(Action::Reveal(owner));
                }
                view.node_menu(ui, &[NodeId::Class(id)]);
            },
        );
        self.name_field(ui, target, &class.name, self.tr("common.unnamed"));
        self.description_field(
            ui,
            target,
            &class.description,
            "common.description",
            "inspector.class_hint",
        );
        self.class_kind_choice(ui, class);
        self.implements_section(ui, class);

        let (exhaustive, help) = ("common.exhaustive", "inspector.exhaustive_help");
        // Les attributs d'une énumération sont ses variantes.
        let enumeration = class.kind == ClassKind::Enumeration;
        let (title, add) = match enumeration {
            true => ("inspecting.variants", "inspecting.add_variant"),
            false => ("inspector.attributes", "inspector.add_attribute"),
        };
        widgets::section(ui, self.tr(title));
        if enumeration {
            widgets::hint(ui, self.tr("inspecting.variants_help"));
        }
        let checked = class.attributes_exhaustive;
        if let Some(checked) = self.changed_checkbox(ui, checked, exhaustive, help) {
            self.update(class, |c| c.attributes_exhaustive = checked);
        }
        let attributes = self.project.attributes_of(id);
        let ids: Vec<_> = attributes
            .iter()
            .map(|a| EntityId::Attribute(a.id))
            .collect();
        self.typed_member_list(ui, &ids);
        self.quick_add(ui, target, EditedProperty::NewAttribute, add, add);

        // Une structure ou une énumération n'a pas de comportement : la section n'apparaît que
        // pour montrer des méthodes déjà là.
        let has_methods = !self.project.methods_of(id).is_empty();
        if class.kind != ClassKind::Class && !class.kind.is_contract() && !has_methods {
            self.comment_and_links(ui, class);
            return;
        }

        // Deux cases au même libellé : un identifiant distinct les sépare.
        ui.push_id("methods", |ui| {
            widgets::section(ui, self.tr("inspector.methods"));
            let checked = class.methods_exhaustive;
            if let Some(checked) = self.changed_checkbox(ui, checked, exhaustive, help) {
                self.update(class, |c| c.methods_exhaustive = checked);
            }
            let methods = self.project.methods_of(id);
            let ids: Vec<_> = methods.iter().map(|m| EntityId::Method(m.id)).collect();
            for (index, method) in methods.iter().enumerate() {
                self.method_row(ui, method, &ids, index);
            }
            let add = "inspector.add_method";
            self.quick_add(ui, target, EditedProperty::NewMethod, add, add);
        });
        self.comment_and_links(ui, class);
    }

    /// Ce qu'elle implémente, ou étend si elle est elle-même à implémenter, et qui l'implémente.
    fn implements_section(&mut self, ui: &mut Ui, class: &Class) {
        let title = if class.kind.is_contract() {
            "inspecting.extends"
        } else {
            "inspecting.implements"
        };
        widgets::section(ui, self.tr(title));
        for (index, ty) in class.implements.iter().enumerate() {
            ui.push_id(("implements", index), |ui| {
                self.implemented_row(ui, class, ty);
            });
        }
        let add = self.tr("inspecting.add_implemented");
        TypeField {
            key: FieldKey::new(NodeId::Class(class.id), EditedProperty::NewImplemented),
            value: &TypeRef::Unspecified,
            from: class.system,
            name: add,
            hint: add,
            suggested: SuggestedClasses::ToImplement(class.id),
        }
        .show(ui, self.project, self.labels, &mut self.fields);

        let mut implementations: Vec<_> = self.project.implementations_of(class.id).collect();
        if implementations.is_empty() && !class.kind.is_contract() {
            return;
        }
        implementations.sort_by_cached_key(|c| fold_case_and_accents(&c.name));
        ui.add_space(8.0);
        widgets::field_label(ui, self.tr("inspecting.implemented_by"));
        if implementations.is_empty() {
            widgets::hint(ui, self.tr("inspecting.not_implemented"));
        }
        for by in implementations {
            ui.push_id(by.id, |ui| self.class_tile(ui, by));
        }
    }

    fn implemented_row(&mut self, ui: &mut Ui, class: &Class, ty: &TypeRef) {
        let name = self.labels.display(self.project, ty, class.system);
        let target = ty.classes().first().and_then(|id| self.project.class(*id));
        let remove = self.tr_about("inspecting.stop_implementing", &name);
        widgets::row_with_trailing_control(
            ui,
            self,
            widgets::CONTROL_HEIGHT,
            |view, ui| match target {
                Some(target) => view.class_tile(ui, target),
                None => {
                    ui.add_space(8.0);
                    let text = egui::RichText::new(&name).text_style(TextStyle::Monospace);
                    ui.add(egui::Label::new(text).truncate());
                }
            },
            |view, ui| {
                if widgets::icon_button(ui, Icon::Close, &remove).clicked() {
                    view.update(class, |c| c.implements.retain(|other| other != ty));
                }
            },
        );
    }

    /// Une classe, sur laquelle on clique pour y aller.
    fn class_tile(&mut self, ui: &mut Ui, class: &Class) {
        let name = self.shown_name(&class.name);
        let path = archibald_export::path_label(self.project, class.system, self.lang);
        let tile = widgets::tile_button(ui, Icon::of_class(class.kind), &name, None);
        if tile.on_hover_text(path).clicked() {
            self.out.push(Action::Reveal(EntityId::Class(class.id)));
        }
    }

    fn comment_and_links(&mut self, ui: &mut Ui, class: &Class) {
        let target = EntityId::Class(class.id);
        let shown = self.shown_name(&class.name);
        self.comment_section(ui, target, &class.comment, &shown);
        self.context_links_section(ui, target, &class.links);
    }
}

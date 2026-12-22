//! Une classe : identité, attributs et méthodes.

use super::{InspectorView, kind::class_kind_key};
use crate::{action::Action, draft::EditedProperty, icons::Icon, widgets};
use archibald_core::{ClassId, ClassKind, EntityId, Method, NodeId};
use egui::Ui;

impl InspectorView<'_> {
    pub(super) fn show_class(&mut self, ui: &mut Ui, id: ClassId) {
        let Some(class) = self.project.class(id) else {
            return;
        };
        let target = EntityId::Class(id);
        self.show_header(
            ui,
            self.tr(class_kind_key(class.kind)),
            Icon::Class,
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
        if class.kind != ClassKind::Class && !has_methods {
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

    fn comment_and_links(&mut self, ui: &mut Ui, class: &archibald_core::Class) {
        let target = EntityId::Class(class.id);
        let shown = self.shown_name(&class.name);
        self.comment_section(ui, target, &class.comment, &shown);
        self.context_links_section(ui, target, &class.links);
    }

    /// `(ligne: LigneCommande) → Montant`.
    pub(super) fn signature(&self, method: &Method) -> String {
        let from = crate::draft::system_of(self.project, EntityId::Method(method.id));
        let from = from.unwrap_or_else(|| self.project.root());
        let typed = |spec: &archibald_core::TypeSpec| {
            let text = self.labels.display(self.project, &spec.ty, from);
            // Seul le nom compte ici : le chemin complet est dans le champ déplié.
            text.rsplit(" / ").next().unwrap_or_default().to_owned()
        };
        let parameters = self.project.parameters_of(method.id);
        let parameters: Vec<_> = parameters
            .iter()
            .map(|p| match typed(&p.spec) {
                ty if ty.is_empty() => self.shown_name(&p.name),
                ty => format!("{}: {ty}", self.shown_name(&p.name)),
            })
            .collect();
        let mut text = format!("({})", parameters.join(", "));
        if let Some(value) = self.project.return_value(method.id) {
            let ty = typed(&value.spec);
            text.push_str(" → ");
            text.push_str(if ty.is_empty() { "?" } else { &ty });
        }
        text
    }
}

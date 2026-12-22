//! Une classe : identité, attributs et méthodes.

use super::{View, kind::class_kind_key};
use crate::{action::Action, draft::Slot, icons::Icon, widgets};
use archibald_core::{ClassId, ClassKind, EntityId, Method, NodeId};
use egui::Ui;

impl View<'_> {
    pub(super) fn class(&mut self, ui: &mut Ui, id: ClassId) {
        let Some(class) = self.project.class(id) else {
            return;
        };
        let target = EntityId::Class(id);
        self.header(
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
        self.name_field(ui, target, &class.name);
        self.description_field(
            ui,
            target,
            &class.description,
            "common.description",
            "inspector.class_hint",
        );
        self.class_kind(ui, class);

        let exhaustive = self.tr("common.exhaustive");
        let help = self.tr("inspector.exhaustive_help");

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
        if let Some(value) = self.check(ui, class.attributes_exhaustive, exhaustive, help) {
            let mut class = class.clone();
            class.attributes_exhaustive = value;
            self.update(class);
        }
        let attributes = self.project.attributes_of(id);
        let ids: Vec<_> = attributes
            .iter()
            .map(|a| EntityId::Attribute(a.id))
            .collect();
        for index in 0..ids.len() {
            self.typed_member(ui, &ids, index);
        }
        self.quick_add(ui, target, Slot::NewAttribute, add);

        // Une structure ou une énumération n'a pas de comportement : la section n'apparaît que
        // pour montrer des méthodes déjà là.
        let has_methods = !self.project.methods_of(id).is_empty();
        if class.kind != ClassKind::Class && !has_methods {
            self.notes(ui, class);
            return;
        }

        // Deux cases au même libellé : un identifiant distinct les sépare.
        ui.push_id("methods", |ui| {
            widgets::section(ui, self.tr("inspector.methods"));
            if let Some(value) = self.check(ui, class.methods_exhaustive, exhaustive, help) {
                let mut class = class.clone();
                class.methods_exhaustive = value;
                self.update(class);
            }
            let methods = self.project.methods_of(id);
            let ids: Vec<_> = methods.iter().map(|m| EntityId::Method(m.id)).collect();
            for (index, method) in methods.iter().enumerate() {
                self.method(ui, method, &ids, index);
            }
            self.quick_add(ui, target, Slot::NewMethod, "inspector.add_method");
        });
        self.notes(ui, class);
    }

    fn notes(&mut self, ui: &mut Ui, class: &archibald_core::Class) {
        let target = EntityId::Class(class.id);
        let shown = self.name(&class.name);
        self.comment_field(ui, target, &class.comment, &shown);
        self.context_links(ui, target, &class.links);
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
                ty if ty.is_empty() => self.name(&p.name),
                ty => format!("{}: {ty}", self.name(&p.name)),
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

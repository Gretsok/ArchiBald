//! Ce que la transaction ouverte a supprimé : à lire, jamais à modifier.

use super::InspectorView;
use crate::{icons::Icon, widgets};
use archibald_canvas::Selection;
use archibald_core::{DependencyId, NodeId};
use egui::{Label, Ui};

impl InspectorView<'_> {
    pub(super) fn show_removed(&mut self, ui: &mut Ui, selection: &Selection) {
        let palette = self.palette;
        ui.horizontal(|ui| {
            widgets::eyebrow(ui, Icon::Close, self.tr("inspector.removed"), palette)
        });
        ui.add_space(6.0);
        widgets::hint(ui, self.tr("inspector.removed_help"));
        ui.add_space(10.0);
        let nodes = selection.nodes.iter().map(|n| self.removed_node(*n));
        let link = selection.dependency.map(|d| self.removed_dependency(d));
        let elements: Vec<_> = nodes.chain(link).flatten().collect();
        for (name, description) in elements {
            widgets::title_text(ui, &name, 17.0);
            if !description.is_empty() {
                ui.add(Label::new(description).wrap());
            }
            ui.add_space(6.0);
        }
    }

    fn removed_node(&self, node: NodeId) -> Option<(String, String)> {
        let (name, description) = match node {
            NodeId::System(id) => self.shown.system(id).map(|s| (&s.name, &s.description)),
            NodeId::Class(id) => self.shown.class(id).map(|c| (&c.name, &c.description)),
        }?;
        Some((self.shown_name(name), description.clone()))
    }

    fn removed_dependency(&self, id: DependencyId) -> Option<(String, String)> {
        let link = self.shown.dependency(id)?;
        let name = |id| self.shown_name(self.shown.system(id).map_or("", |s| &s.name));
        let title = format!("{} → {}", name(link.from), name(link.to));
        Some((title, link.description.clone()))
    }
}

//! Un système : identité et genre, ce qui est propre à son genre (entrée, sortie, route,
//! destination, cible…), métadonnées, dépendances, commentaire et liens de contexte.

use super::{InspectorView, kind::system_kind_key};
use crate::{action::Action, icons::Icon, widgets};
use archibald_core::{EntityId, IoDirection, NodeId, SystemId, SystemKind};
use egui::Ui;

impl InspectorView<'_> {
    pub(super) fn show_system(&mut self, ui: &mut Ui, id: SystemId, open: bool) {
        let Some(system) = self.project.system(id) else {
            return;
        };
        let is_root = id == self.project.root();
        let header = match (is_root, open) {
            (true, _) => self.tr("inspector.project").to_owned(),
            (false, true) => self.tr("inspector.open_system").to_owned(),
            (false, false) => self.tr(system_kind_key(system.kind)).to_owned(),
        };
        let kind = system.kind;
        // L'icône du genre, comme sur le graphe ; la racine reste un système.
        let icon = if is_root {
            Icon::System
        } else {
            Icon::of_kind(kind)
        };
        self.show_header(ui, &header, icon, |view, ui| {
            if !open
                && !kind.is_leaf()
                && widgets::menu_item(ui, view.tr("inspector.open"), None, true)
            {
                view.out.push(Action::OpenGraph(id));
            }
            if is_root {
                if widgets::menu_item(ui, view.tr("bar.export"), None, true) {
                    view.out.push(Action::ShowExport);
                }
            } else {
                view.node_menu(ui, &[NodeId::System(id)]);
            }
        });
        let target = EntityId::System(id);
        let target_name = system
            .target
            .and_then(|t| self.project.system(t))
            .map(|t| self.shown_name(&t.name));
        // Sans nom propre, un renvoi porte celui de sa cible.
        let hint = target_name.as_deref().unwrap_or(self.tr("common.unnamed"));
        self.name_field(ui, target, &system.name, hint);
        let shown = self.shown_name(&system.name);
        if kind == SystemKind::Reference {
            self.system_kind_choice(ui, system);
            // Un renvoi ne porte que sa cible : le reste se lit sur le système visé.
            self.comment_section(ui, target, &system.comment, &shown);
            self.context_links_section(ui, target, &system.links);
            return;
        }
        self.boundary_details(ui, system);
        self.description_field(
            ui,
            target,
            &system.description,
            "inspector.responsibility",
            "inspector.responsibility_hint",
        );
        // Après la description : on change de genre bien moins souvent qu'on ne décrit.
        if !is_root {
            self.system_kind_choice(ui, system);
        }
        for direction in [IoDirection::Input, IoDirection::Output] {
            if kind.accepts_io(direction) {
                self.io_section(ui, system, direction);
            }
        }
        if !is_root {
            self.inherited_values_section(ui, id);
        }
        self.own_fields_section(ui, id);
        if !is_root {
            self.dependencies_section(ui, system);
        }
        self.comment_section(ui, target, &system.comment, &shown);
        self.context_links_section(ui, target, &system.links);
        // Une feuille n'a pas de contenu à qui transmettre des champs ; on montre quand même
        // ceux qu'elle définirait encore.
        if !kind.is_leaf() || !self.project.fields_transmitted_by(id).is_empty() {
            self.transmitted_fields_section(ui, id);
        }
    }
}

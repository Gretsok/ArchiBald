//! Un système : identité et genre, ce qui est propre à son genre (entrée, sortie, route, destination, cible…),
//! métadonnées, dépendances, commentaire et liens de contexte.

use super::{View, kind::system_kind_key};
use crate::{action::Action, icons::Icon, widgets};
use archibald_core::{EntityId, IoDirection, NodeId, SystemId, SystemKind};
use egui::Ui;

impl View<'_> {
    pub(super) fn system(&mut self, ui: &mut Ui, id: SystemId, open: bool) {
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
        self.header(ui, &header, icon, |view, ui| {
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
            .map(|t| self.name(&t.name));
        match &target_name {
            Some(hint) => self.name_field_hinted(ui, target, &system.name, hint),
            None => self.name_field(ui, target, &system.name),
        }
        let shown = self.name(&system.name);
        if kind == SystemKind::Reference {
            self.system_kind(ui, system);
            // Un renvoi ne porte que sa cible : le reste se lit sur le système visé.
            self.comment_field(ui, target, &system.comment, &shown);
            self.context_links(ui, target, &system.links);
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
            self.system_kind(ui, system);
        }
        for direction in [IoDirection::Input, IoDirection::Output] {
            if kind.accepts_io(direction) {
                self.io_section(ui, system, direction);
            }
        }
        if !is_root {
            self.inherited_metadata(ui, id);
        }
        self.own_metadata(ui, id);
        if !is_root {
            self.links(ui, system);
        }
        self.comment_field(ui, target, &system.comment, &shown);
        self.context_links(ui, target, &system.links);
        // Une feuille n'a pas de contenu à qui transmettre des champs ; on montre quand même
        // ceux qu'elle définirait encore.
        if !kind.is_leaf() || !self.project.fields_defined_by(id).is_empty() {
            self.defined_fields(ui, id);
        }
    }
}

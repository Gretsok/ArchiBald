//! Aller à un élément : ouvrir son graphe, le sélectionner, le cadrer.

use super::{Editor, displayed_project};
use crate::{
    diff::node_containing,
    draft::{FieldKey, Slot},
};
use archibald_canvas::Selection;
use archibald_core::{Dependency, EntityId, NodeId, Project, SystemId};
use archibald_i18n::Lang;
use archibald_sound::{Cue, Sound};
use std::collections::BTreeSet;

impl Editor {
    pub(super) fn open_graph(&mut self, id: SystemId) {
        if id == self.graph || self.current_project().system(id).is_none() {
            return;
        }
        let previous = self.path_of_open_graph();
        self.graph = id;
        self.canvas.selection = Selection::default();
        // En remontant, garder sous les yeux le système d'où l'on vient.
        if let Some(at) = previous.iter().position(|s| *s == id)
            && at > 0
        {
            let from = NodeId::System(previous[at - 1]);
            self.canvas.selection.nodes = BTreeSet::from([from]);
            self.sound.offer(Sound::new(Cue::Leave));
        } else {
            self.sound.offer(Sound::new(Cue::Enter));
        }
    }

    /// Donne le clavier au graphe, sauf si un champ l'attend déjà.
    pub fn focus_graph(&mut self) {
        if self.focus.is_none() {
            self.canvas.request_focus();
        }
    }

    pub(super) fn reveal(&mut self, target: EntityId, lang: Lang) {
        let project = displayed_project(&self.replay, &self.session);
        if project.get(target).is_none() {
            // Par exemple un élément de l'historique, supprimé depuis.
            self.notices.refuse(lang.tr("command.not_found"));
            return;
        }
        self.focus = match target {
            EntityId::Attribute(_) | EntityId::Method(_) | EntityId::Parameter(_) => {
                Some(FieldKey::new(target, Slot::Name))
            }
            EntityId::ReturnValue(_) => Some(FieldKey::new(target, Slot::Type)),
            EntityId::MetadataValue(..) => Some(FieldKey::new(target, Slot::Value)),
            EntityId::MetadataField(_) => Some(FieldKey::new(target, Slot::Name)),
            _ => None,
        };
        // Un paramètre ou un retour n'est visible que dans sa méthode dépliée.
        match target {
            EntityId::Parameter(id) => {
                let method = project.parameter(id).map(|p| p.method);
                self.expanded.extend(method.map(EntityId::Method));
            }
            EntityId::ReturnValue(method) => drop(self.expanded.insert(EntityId::Method(method))),
            _ => {}
        }
        if target != EntityId::System(project.root()) {
            self.inspector_open = true;
        }
        if let EntityId::Dependency(id) = target {
            if let Some(graph) = project
                .dependency(id)
                .map(|d| graph_showing_dependency(project, d))
            {
                self.open_graph(graph);
                self.canvas.reveal_dependency(graph, id);
            }
            return;
        }
        match node_containing(project, target) {
            Some((graph, node)) => {
                self.open_graph(graph);
                self.canvas.reveal(graph, node);
                self.canvas.selection = Selection {
                    nodes: BTreeSet::from([node]),
                    dependency: None,
                };
                self.focus_graph();
            }
            // La racine n'est un nœud nulle part : l'inspecteur la montre quand rien n'est choisi.
            None if project.get(target).is_some() => {
                let root = project.root();
                self.open_graph(root);
                self.canvas.selection = Selection::default();
                self.inspector_open = true;
            }
            None => {}
        }
    }

    /// Double-clic sur un renvoi : son système visé, dans son graphe, sélectionné et cadré.
    pub(super) fn go_to_target(&mut self, reference: SystemId, lang: Lang) {
        let project = self.displayed_project();
        let target = project.resolve(reference);
        if target == reference || project.system(target).is_none() {
            self.notices.refuse(lang.tr("references.broken"));
            return;
        }
        self.reveal(EntityId::System(target), lang);
    }
}

/// Plus petit système qui contient les deux bouts de la dépendance : son graphe la montre.
fn graph_showing_dependency(project: &Project, link: &Dependency) -> SystemId {
    project
        .ancestors_or_self(link.from)
        .skip(1)
        .map(|s| s.id)
        .find(|id| project.is_ancestor_or_self(*id, link.to))
        .unwrap_or_else(|| project.root())
}

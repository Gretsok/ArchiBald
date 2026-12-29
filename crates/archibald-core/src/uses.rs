//! Ce qui explique une dépendance, déduit du projet : qui, d'un côté, se sert de quoi, de l'autre.

use crate::*;
use std::collections::BTreeSet;

/// `by`, du côté du départ, se sert de `of`, du côté de l'arrivée.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Use {
    /// Attribut, méthode, structure de données ou nœud (une référence y est un renvoi vers `of`).
    pub by: EntityId,
    /// Structure de données ou nœud.
    pub of: EntityId,
}

impl Project {
    /// Usages que le projet décrit déjà entre les deux bouts de cette dépendance, contenu compris :
    /// types, interfaces implémentées, dépendances plus précises et références. Sans doublon, dans
    /// un ordre stable.
    ///
    /// Parcourt tout ce que contient l'arrivée : à garder d'une image à l'autre plutôt qu'à
    /// redemander.
    pub fn uses_behind(&self, dependency: &Dependency) -> Vec<Use> {
        let inside = |system| self.is_ancestor_or_self(dependency.from, system);
        let mut uses = BTreeSet::new();
        for system in self.subtree(dependency.to) {
            for class in self.classes_of(system).map(|c| c.id) {
                let users = self.typed_by(class);
                let users = users.filter(|id| self.system_using_type(*id).is_some_and(inside));
                uses.extend(users.map(|id| Use {
                    by: self.shown_user_of_type(id),
                    of: EntityId::Class(class),
                }));
            }
            let of = EntityId::System(system);
            let closer = self.dependencies_touching(system);
            let closer = closer.filter(|d| d.to == system && d.id != dependency.id);
            let closer = closer.map(|d| d.from).filter(|from| inside(*from));
            let references = self.references_to(system).into_iter();
            let references = references.filter(|id| inside(*id));
            uses.extend(closer.chain(references).map(|id| Use {
                by: EntityId::System(id),
                of,
            }));
        }
        uses.into_iter().collect()
    }

    /// Qui se sert de cette classe : attributs, méthodes, actions et, pour ce qui l'implémente,
    /// classes. Sans doublon, dans un ordre stable.
    pub fn users_of(&self, class: ClassId) -> Vec<EntityId> {
        let users = self.typed_by(class).map(|id| self.shown_user_of_type(id));
        users.collect::<BTreeSet<_>>().into_iter().collect()
    }

    /// Une entrée ou une sortie se désigne par son action, un paramètre ou un retour par sa
    /// méthode : c'est ce qu'on lit et ce qu'on ouvre.
    fn shown_user_of_type(&self, id: EntityId) -> EntityId {
        match id {
            EntityId::IoValue(value) => {
                (self.io_value(value)).map_or(id, |value| EntityId::System(value.owner))
            }
            EntityId::Parameter(parameter) => (self.parameter(parameter))
                .map_or(id, |parameter| EntityId::Method(parameter.method)),
            EntityId::ReturnValue(method) => EntityId::Method(method),
            _ => id,
        }
    }
}

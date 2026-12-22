//! Index de [`Project`](crate::Project) : qui contient quoi, qui vise quoi. Évite de balayer
//! toutes les entités à chaque requête, dont certaines sont faites par nœud et par image.

use crate::*;
use std::collections::{BTreeSet, HashMap};
use std::hash::Hash;

/// Les valeurs sortent triées, donc dans un ordre stable.
#[derive(Clone, Debug)]
pub(crate) struct OneToMany<K, V>(HashMap<K, BTreeSet<V>>);

impl<K, V> Default for OneToMany<K, V> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<K: Copy + Eq + Hash, V: Copy + Ord> OneToMany<K, V> {
    pub fn of(&self, key: K) -> impl Iterator<Item = V> {
        self.0.get(&key).into_iter().flatten().copied()
    }

    fn set_present(&mut self, key: K, value: V, present: bool) {
        if present {
            self.0.entry(key).or_default().insert(value);
        } else if let Some(values) = self.0.get_mut(&key) {
            values.remove(&value);
            if values.is_empty() {
                self.0.remove(&key);
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Index {
    pub child_systems: OneToMany<SystemId, SystemId>,
    pub classes: OneToMany<SystemId, ClassId>,
    pub attributes: OneToMany<ClassId, AttributeId>,
    pub methods: OneToMany<ClassId, MethodId>,
    pub parameters: OneToMany<MethodId, ParameterId>,
    pub fields: OneToMany<SystemId, MetadataFieldId>,
    pub values_by_system: OneToMany<SystemId, MetadataFieldId>,
    pub values_by_field: OneToMany<MetadataFieldId, SystemId>,
    /// Système de départ → (système d'arrivée, dépendance).
    pub outgoing: OneToMany<SystemId, (SystemId, DependencyId)>,
    /// Système d'arrivée → dépendance.
    pub incoming: OneToMany<SystemId, DependencyId>,
    /// Classe → attributs, paramètres, retours et entrées / sorties dont le type la vise.
    pub typed_by: OneToMany<ClassId, EntityId>,
    /// Système → références qui le visent.
    pub references: OneToMany<SystemId, SystemId>,
    pub io_values: OneToMany<SystemId, IoValueId>,
}

impl Index {
    pub fn add(&mut self, entity: &Entity) {
        self.set_present(entity, true);
    }

    pub fn remove(&mut self, entity: &Entity) {
        self.set_present(entity, false);
    }

    /// Un seul parcours pour l'ajout et le retrait : un lien ajouté ne peut pas être oublié au
    /// retrait.
    fn set_present(&mut self, entity: &Entity, present: bool) {
        match entity {
            Entity::System(e) => {
                if let Some(parent) = e.parent {
                    self.child_systems.set_present(parent, e.id, present);
                }
                if let Some(target) = e.target {
                    self.references.set_present(target, e.id, present);
                }
            }
            Entity::MetadataField(e) => self.fields.set_present(e.owner, e.id, present),
            Entity::MetadataValue(e) => {
                self.values_by_system
                    .set_present(e.system, e.field, present);
                self.values_by_field.set_present(e.field, e.system, present);
            }
            Entity::Dependency(e) => {
                self.outgoing.set_present(e.from, (e.to, e.id), present);
                self.incoming.set_present(e.to, e.id, present);
            }
            Entity::Class(e) => self.classes.set_present(e.system, e.id, present),
            Entity::Attribute(e) => self.attributes.set_present(e.class, e.id, present),
            Entity::Method(e) => self.methods.set_present(e.class, e.id, present),
            Entity::Parameter(e) => self.parameters.set_present(e.method, e.id, present),
            Entity::ReturnValue(_) => {}
            Entity::IoValue(e) => self.io_values.set_present(e.owner, e.id, present),
        }
        for class in entity.typed_classes() {
            self.typed_by.set_present(class, entity.id(), present);
        }
    }
}

//! Index de [`Project`](crate::Project) : qui contient quoi, qui vise quoi. Évite de balayer
//! toutes les entités à chaque requête, dont certaines sont faites par nœud et par image.

use crate::*;
use std::collections::{BTreeSet, HashMap};
use std::hash::Hash;

/// Un vers plusieurs. Les valeurs sortent triées, donc dans un ordre stable.
#[derive(Clone, Debug)]
pub(crate) struct Links<K, V>(HashMap<K, BTreeSet<V>>);

impl<K, V> Default for Links<K, V> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<K: Copy + Eq + Hash, V: Copy + Ord> Links<K, V> {
    pub fn of(&self, key: K) -> impl Iterator<Item = V> {
        self.0.get(&key).into_iter().flatten().copied()
    }

    fn set(&mut self, key: K, value: V, present: bool) {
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
    pub child_systems: Links<SystemId, SystemId>,
    pub classes: Links<SystemId, ClassId>,
    pub attributes: Links<ClassId, AttributeId>,
    pub methods: Links<ClassId, MethodId>,
    pub parameters: Links<MethodId, ParameterId>,
    pub fields: Links<SystemId, MetadataFieldId>,
    pub values_by_system: Links<SystemId, MetadataFieldId>,
    pub values_by_field: Links<MetadataFieldId, SystemId>,
    /// Système de départ → (système d'arrivée, dépendance).
    pub outgoing: Links<SystemId, (SystemId, DependencyId)>,
    /// Système d'arrivée → dépendance.
    pub incoming: Links<SystemId, DependencyId>,
    /// Classe → attributs, paramètres et retours de ce type.
    pub typed_by: Links<ClassId, EntityId>,
}

impl Index {
    pub fn add(&mut self, entity: &Entity) {
        self.set(entity, true);
    }

    pub fn remove(&mut self, entity: &Entity) {
        self.set(entity, false);
    }

    fn set(&mut self, entity: &Entity, present: bool) {
        match entity {
            Entity::System(e) => {
                if let Some(parent) = e.parent {
                    self.child_systems.set(parent, e.id, present);
                }
            }
            Entity::MetadataField(e) => self.fields.set(e.owner, e.id, present),
            Entity::MetadataValue(e) => {
                self.values_by_system.set(e.system, e.field, present);
                self.values_by_field.set(e.field, e.system, present);
            }
            Entity::Dependency(e) => {
                self.outgoing.set(e.from, (e.to, e.id), present);
                self.incoming.set(e.to, e.id, present);
            }
            Entity::Class(e) => self.classes.set(e.system, e.id, present),
            Entity::Attribute(e) => self.attributes.set(e.class, e.id, present),
            Entity::Method(e) => self.methods.set(e.class, e.id, present),
            Entity::Parameter(e) => self.parameters.set(e.method, e.id, present),
            Entity::ReturnValue(_) => {}
        }
        if let Some(class) = entity.type_spec().and_then(TypeSpec::class) {
            self.typed_by.set(class, entity.id(), present);
        }
    }
}

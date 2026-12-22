use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

macro_rules! ids {
    ($($name:ident),* $(,)?) => {$(
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            /// Identifiant unique, ordonné dans le temps (UUID v7) : deux postes peuvent créer
            /// des entités en même temps sans collision.
            #[allow(clippy::new_without_default)]
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), self.0)
            }
        }
    )*};
}

ids! {
    SystemId,
    MetadataFieldId,
    MetadataOptionId,
    DependencyId,
    ClassId,
    AttributeId,
    MethodId,
    ParameterId,
    IoValueId,
    ContextLinkId,
}

/// Désigne n'importe quelle entité du projet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EntityId {
    System(SystemId),
    MetadataField(MetadataFieldId),
    /// Une valeur est identifiée par le système qui la porte et le champ qu'elle renseigne.
    MetadataValue(SystemId, MetadataFieldId),
    Dependency(DependencyId),
    Class(ClassId),
    Attribute(AttributeId),
    Method(MethodId),
    Parameter(ParameterId),
    /// Une méthode a au plus une valeur de retour : l'identifiant est celui de la méthode.
    ReturnValue(MethodId),
    /// Valeur d'entrée ou de sortie d'une action ou d'un point d'entrée.
    IoValue(IoValueId),
}

/// Ce qui se place sur un graphe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum NodeId {
    System(SystemId),
    Class(ClassId),
}

impl From<NodeId> for EntityId {
    fn from(node: NodeId) -> Self {
        match node {
            NodeId::System(id) => Self::System(id),
            NodeId::Class(id) => Self::Class(id),
        }
    }
}

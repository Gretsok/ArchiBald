use crate::{Entity, EntityId, MetadataContent, MetadataFieldId, NodeId, Position, SystemId};
use thiserror::Error;

/// Intention de l'utilisateur. L'appelant fournit les identifiants des entités créées.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Create(Entity),
    /// Remplace une entité existante. Changer `System::parent` ou `Class::system` la déplace.
    Update(Entity),
    /// Supprime avec tout ce qui en dépend ; les types qui visaient une classe supprimée
    /// deviennent `External(nom de la classe)`.
    Delete(Vec<EntityId>),
    MoveNodes(Vec<(NodeId, Position)>),
    /// Crée la valeur, la remplace, ou l'efface si le contenu est `None`.
    SetMetadata {
        system: SystemId,
        field: MetadataFieldId,
        content: Option<MetadataContent>,
    },
    /// Plusieurs commandes en une seule étape d'annulation : tout passe ou rien.
    Batch(Vec<Command>),
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum CommandError {
    #[error("entity not found: {0:?}")]
    NotFound(EntityId),
    #[error("entity already exists: {0:?}")]
    AlreadyExists(EntityId),
    #[error("the root system cannot be moved, deleted or duplicated")]
    RootIsFixed,
    #[error("a system cannot be placed inside itself")]
    CyclicHierarchy,
    /// Voir [`MAX_DEPTH`](crate::MAX_DEPTH).
    #[error("systems cannot be nested more than {max} levels deep", max = crate::MAX_DEPTH)]
    TooDeep,
    #[error("a system cannot depend on itself")]
    SelfDependency,
    #[error("a system cannot depend on one of its ancestors or descendants")]
    DependencyAcrossHierarchy,
    #[error("this dependency already exists")]
    DuplicateDependency,
    #[error("this metadata field does not apply to this system")]
    MetadataNotApplicable,
    #[error("this value does not match the metadata field")]
    MetadataTypeMismatch,
    #[error("an entity cannot change owner this way")]
    OwnerIsFixed,
}

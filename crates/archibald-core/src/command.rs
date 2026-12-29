use crate::{Entity, EntityId, MetadataContent, MetadataFieldId, NodeId, Position, SystemId};
use thiserror::Error;

/// Intention de l'utilisateur. L'appelant fournit les identifiants des entités créées.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Create(Entity),
    /// Remplace une entité existante. Changer `System::parent` ou `Class::system` la déplace.
    Update(Entity),
    /// Supprime avec tout ce qui en dépend (les références d'un système supprimé comprises) ; les
    /// types qui visaient une classe supprimée deviennent `External(nom de la classe)`, à toute
    /// profondeur.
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
    /// Voir [`SystemKind::accepts_child`](crate::SystemKind::accepts_child) : enfant, classe ou
    /// entrée refusés par le genre de leur parent, ou contenu qu'un nouveau genre n'accepte plus.
    #[error("this kind of node is not allowed here")]
    KindNotAllowedHere,
    /// Référence sans cible, cible hors d'une référence, cible racine ou elle-même référence.
    #[error("a reference must target an existing system other than the root or a reference")]
    InvalidReference,
    #[error("a reference cannot be placed above its target in the hierarchy")]
    ReferenceAboveTarget,
    #[error("a reference cannot be the end of a dependency")]
    ReferenceNotAnEndpoint,
    /// Voir [`MAX_TYPE_DEPTH`](crate::MAX_TYPE_DEPTH).
    #[error("types cannot be nested more than {max} levels deep", max = crate::MAX_TYPE_DEPTH)]
    TypeTooDeep,
    /// Directement ou par une autre.
    #[error("a data structure cannot implement itself, even through another one")]
    SelfImplementation,
    /// Voir [`Dependency::linked`](crate::Dependency::linked).
    #[error("a dependency can only be linked to nodes, attributes and methods")]
    NotLinkable,
}

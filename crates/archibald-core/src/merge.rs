//! Fusion à trois voies : applique sur un projet des changements calculés à partir d'un état plus
//! ancien. Sert à appliquer une transaction et à annuler un commit de l'historique (fusion de son
//! inverse).
//!
//! Chaque [`Change`](crate::Change) porte son état d'origine (`before`) : la base de la fusion est
//! donc dans les changements eux-mêmes, entité par entité.

mod engine;
mod fields;

use crate::{ChangeSet, CommandError, Entity, EntityId, Project};
use std::collections::HashMap;

/// Champ d'une entité, pour nommer précisément un désaccord.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Field {
    Name,
    Description,
    /// Système parent, ou système qui contient la classe.
    Owner,
    Position,
    StrictDependencies,
    /// Genre d'un système ou d'une classe ; type et options d'un champ de métadonnées.
    Kind,
    Required,
    /// Portée d'un champ de métadonnées : transmis au contenu ou propre.
    Scope,
    Order,
    /// Valeur d'une métadonnée.
    Content,
    From,
    To,
    AttributesExhaustive,
    MethodsExhaustive,
    Type,
    Passing,
    /// Notes libres en langage naturel.
    Comment,
    /// Liens de contexte, fusionnés en bloc.
    Links,
    /// Cible d'une référence.
    Target,
    Input,
    Output,
    Schedule,
    Recurrence,
    HttpMethod,
    Route,
    /// Où va ce qui sort d'un point de sortie.
    Destination,
    /// Entrée ou sortie.
    Direction,
    /// Interfaces et traits d'une classe, réunis des deux côtés.
    Implements,
    /// Éléments liés à une dépendance, réunis des deux côtés.
    Linked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConflictKind {
    /// Les deux côtés ont donné une valeur différente aux mêmes champs.
    BothChanged(Vec<Field>),
    /// Supprimée dans le projet, modifiée par les changements.
    DeletedInTarget,
    /// Modifiée dans le projet, supprimée par les changements.
    DeletedInChanges,
    /// Le résultat enfreindrait une règle du modèle (parent disparu, cycle, dépendance en double…).
    Invalid(CommandError),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    pub entity: EntityId,
    pub kind: ConflictKind,
    /// État commun d'origine, état dans le projet, état voulu par les changements.
    pub base: Option<Entity>,
    pub target: Option<Entity>,
    pub incoming: Option<Entity>,
}

/// Quel côté garder pour une entité en conflit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Resolution {
    KeepTarget,
    /// Pour une entité supprimée dans le projet : la recrée. Pour un conflit `Invalid`, sans effet
    /// possible : seul `KeepTarget` le résout.
    TakeIncoming,
}

pub type Resolutions = HashMap<EntityId, Resolution>;

/// Changements à appliquer à `target` pour y intégrer `changes`, dans un ordre applicable en base
/// et aussi sûrs que ceux de `Workspace::execute`. Ce qui est déjà en place est ignoré.
///
/// Deux modifications du même élément se combinent champ par champ ; seuls les vrais désaccords
/// sont renvoyés, tous à la fois. `target` n'est jamais modifié.
///
/// - Régler un désaccord ne tranche que les champs en cause : le reste se combine toujours.
/// - Une suppression contestée est signalée sur l'entité supprimée la plus haute : la garder garde
///   tout son contenu, la supprimer emporte aussi ce que le projet y a ajouté.
/// - Ce qui ne peut exister sans une entité écartée par `KeepTarget` est écarté avec elle. Répondre
///   `KeepTarget` à tous les conflits renvoyés aboutit donc toujours ; `TakeIncoming` peut en
///   révéler d'autres.
pub fn merge(
    target: &Project,
    changes: &ChangeSet,
    resolutions: &Resolutions,
) -> Result<ChangeSet, Vec<Conflict>> {
    engine::compute_merge(target, changes, resolutions)
}

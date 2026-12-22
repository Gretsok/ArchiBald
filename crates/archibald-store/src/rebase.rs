//! Écriture d'un poste qui n'a pas forcément vu les dernières modifications.
//!
//! - Des champs différents d'une même entité se combinent ; sur le même champ, le dernier gagne.
//! - Une suppression emporte ce que d'autres ont ajouté dedans, et l'historique en garde la trace :
//!   l'annuler rend tout.
//! - Modifier ce qu'un autre a supprimé, ou enfreindre à deux une règle du modèle (boucle, parent
//!   disparu…) : [`StoreError::Conflict`], rien n'est écrit.

use crate::StoreError;
use crate::sql::Result;
use archibald_core::{
    Change, ChangeSet, ConflictKind, Entity, EntityId, Project, Resolution, Resolutions, merge,
};
use std::collections::HashMap;

/// Rejoue `changes`, faits sur une version peut-être ancienne, sur la version principale actuelle.
/// Ce qu'il faut écrire sur `main` à la place de `changes` ; `None` si personne d'autre n'est passé
/// par là et qu'ils conviennent tels quels.
pub(crate) fn rebase_changes(main: &Project, changes: &ChangeSet) -> Result<Option<ChangeSet>> {
    let mut resolutions = Resolutions::new();
    let merged = loop {
        let conflicts = match merge(main, changes, &resolutions) {
            Ok(merged) => break merged,
            Err(conflicts) => conflicts,
        };
        for conflict in conflicts {
            let last_wins = matches!(
                conflict.kind,
                ConflictKind::BothChanged(_) | ConflictKind::DeletedInChanges
            );
            let choice = Resolution::TakeIncoming;
            if !last_wins || resolutions.insert(conflict.entity, choice).is_some() {
                let (entity, kind) = (conflict.entity, conflict.kind);
                return Err(StoreError::Conflict(format!("{entity:?}: {kind:?}")));
            }
        }
    };
    let faithful = starts_from(main, changes) && merged.net_effect() == changes.net_effect();
    Ok((!faithful).then_some(merged))
}

/// Chaque `before` est-il l'état réel de l'entité au moment du changement ? Sinon l'historique
/// garderait un état que personne n'a vu, et annuler ce commit le ferait apparaître.
fn starts_from(main: &Project, changes: &ChangeSet) -> bool {
    let mut seen: HashMap<EntityId, Option<&Entity>> = HashMap::new();
    changes.0.iter().all(|change @ Change { before, after }| {
        let Some(id) = change.entity_id() else {
            return false;
        };
        let exact = match seen.get(&id) {
            Some(current) => *current == before.as_ref(),
            None => main.entity(id) == *before,
        };
        seen.insert(id, after.as_ref());
        exact
    })
}

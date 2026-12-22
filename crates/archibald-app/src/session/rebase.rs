//! Reporte des changements locaux sur une version qui a avancé sans eux.

use archibald_core::{ChangeSet, ConflictKind, Project, Resolution, Resolutions, merge};

/// Adapte chaque étape en attente à `target`, dans l'ordre. En cas de désaccord, la saisie locale
/// l'emporte : c'est la plus récente, et l'autre version reste dans l'historique. Seul ce qui
/// enfreindrait une règle du modèle est laissé de côté ; le second résultat est alors vrai.
pub fn rebase_pending<'a>(
    target: &Project,
    pending: impl IntoIterator<Item = &'a ChangeSet>,
) -> (Vec<ChangeSet>, bool) {
    let mut project = target.clone();
    let mut out = Vec::new();
    let mut dropped = false;
    for changes in pending {
        let (changes, was_dropped) = merge_preferring_local(&project, changes);
        project.apply(&changes);
        out.push(changes);
        dropped |= was_dropped;
    }
    (out, dropped)
}

fn merge_preferring_local(target: &Project, changes: &ChangeSet) -> (ChangeSet, bool) {
    let mut resolutions = Resolutions::new();
    // Chaque tour règle au moins un conflit : le nombre de tours est borné.
    for _ in 0..=2 * changes.0.len() {
        let conflicts = match merge(target, changes, &resolutions) {
            Ok(merged) => {
                let dropped = resolutions.values().any(|r| *r == Resolution::KeepTarget);
                return (merged, dropped);
            }
            Err(conflicts) => conflicts,
        };
        for conflict in conflicts {
            let invalid = matches!(conflict.kind, ConflictKind::Invalid(_));
            let seen = resolutions.contains_key(&conflict.entity);
            let resolution = if invalid || seen {
                Resolution::KeepTarget
            } else {
                Resolution::TakeIncoming
            };
            resolutions.insert(conflict.entity, resolution);
        }
    }
    (ChangeSet::default(), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Change, Position, System, SystemId};

    fn renamed(project: &Project, id: SystemId, name: &str) -> ChangeSet {
        let before = project.system(id).unwrap().clone();
        let after = System {
            name: name.into(),
            ..before.clone()
        };
        ChangeSet(vec![Change::updated(before, after)])
    }

    #[test]
    fn local_changes_survive_what_happened_elsewhere() {
        let mut base = Project::new("P");
        let system = System::new(Some(base.root()), "A", Position::default());
        let id = system.id;
        base.apply(&ChangeSet(vec![Change::created(system)]));

        // Deux étapes locales qui se suivent, pendant que l'autre côté change le même nom.
        let first = renamed(&base, id, "Local");
        let mut local = base.clone();
        local.apply(&first);
        let second = renamed(&local, id, "Local 2");
        let mut changed_elsewhere = base.clone();
        changed_elsewhere.apply(&renamed(&base, id, "Ailleurs"));

        let mut result = changed_elsewhere.clone();
        let (rebased, dropped) = rebase_pending(&changed_elsewhere, [&first, &second]);
        assert!(!dropped);
        for changes in rebased {
            result.apply(&changes);
        }
        assert_eq!(result.system(id).unwrap().name, "Local 2");
    }

    #[test]
    fn a_change_that_is_no_longer_possible_is_left_out() {
        let mut base = Project::new("P");
        let parent = System::new(Some(base.root()), "A", Position::default());
        base.apply(&ChangeSet(vec![Change::created(parent.clone())]));
        let child = System::new(Some(parent.id), "Enfant", Position::default());
        let pending = ChangeSet(vec![Change::created(child)]);
        let mut changed_elsewhere = base.clone();
        changed_elsewhere.apply(&ChangeSet(vec![Change::deleted(parent)]));
        let (rebased, dropped) = rebase_pending(&changed_elsewhere, [&pending]);
        assert!(dropped);
        assert!(rebased[0].is_empty());
    }
}

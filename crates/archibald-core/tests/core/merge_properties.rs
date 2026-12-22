//! Deux suites de commandes aléatoires à partir d'une même base, puis fusion.

use crate::generator::{Ids, Step, check_integrity, resolve, step};
use archibald_core::*;
use proptest::prelude::*;
use std::collections::BTreeSet;

/// Exécute les étapes valides et rend le journal complet.
fn play(ws: &mut Workspace, steps: &[Step], ids: &mut Ids) -> ChangeSet {
    let mut log = ChangeSet::default();
    for step in steps {
        if let Some(command) = resolve(step, ws.project(), ids)
            && let Ok(changes) = ws.execute(command)
        {
            log.0.extend(changes.0);
        }
    }
    log
}

fn owners(entity: &Entity) -> Vec<EntityId> {
    match entity {
        Entity::System(e) => e.parent.map(EntityId::System).into_iter().collect(),
        Entity::MetadataField(e) => vec![EntityId::System(e.owner)],
        Entity::MetadataValue(e) => {
            vec![EntityId::System(e.system), EntityId::MetadataField(e.field)]
        }
        Entity::Dependency(e) => vec![EntityId::System(e.from), EntityId::System(e.to)],
        Entity::Class(e) => vec![EntityId::System(e.system)],
        Entity::Attribute(e) => vec![EntityId::Class(e.class)],
        Entity::Method(e) => vec![EntityId::Class(e.class)],
        Entity::Parameter(e) => vec![EntityId::Method(e.method)],
        Entity::ReturnValue(e) => vec![EntityId::Method(e.method)],
        Entity::IoValue(e) => vec![EntityId::System(e.owner)],
    }
}

fn all(p: &Project) -> Vec<Entity> {
    let mut out: Vec<Entity> = p.systems().cloned().map(Entity::from).collect();
    out.extend(p.metadata_fields().cloned().map(Entity::from));
    out.extend(p.metadata_values().cloned().map(Entity::from));
    out.extend(p.dependencies().cloned().map(Entity::from));
    out.extend(p.classes().cloned().map(Entity::from));
    out.extend(p.attributes().cloned().map(Entity::from));
    out.extend(p.methods().cloned().map(Entity::from));
    out.extend(p.parameters().cloned().map(Entity::from));
    out.extend(p.return_values().cloned().map(Entity::from));
    out
}

/// Joue les changements un à un en exigeant à chaque pas ce qu'exige la base : clés étrangères et
/// unicité du couple d'une dépendance. `pairs` : contrôler aussi cette unicité.
fn apply_like_database(start: &Project, changes: &ChangeSet, pairs: bool) -> Project {
    let mut project = start.clone();
    for change in &changes.0 {
        let id = change.entity_id().expect("changement non vide");
        assert_eq!(
            project.entity(id),
            change.before,
            "état d'origine de {id:?}"
        );
        assert_ne!(change.before, change.after);
        project.apply(&ChangeSet(vec![change.clone()]));
        for entity in all(&project) {
            let classes = entity.type_spec().map(TypeSpec::classes);
            for id in owners(&entity)
                .into_iter()
                .chain(classes.unwrap_or_default().into_iter().map(EntityId::Class))
            {
                assert!(
                    project.entity(id).is_some(),
                    "{entity:?} vise {id:?}, absent"
                );
            }
        }
        if pairs {
            let unique: BTreeSet<_> = project.dependencies().map(|d| (d.from, d.to)).collect();
            assert_eq!(unique.len(), project.dependencies().count());
        }
    }
    project
}

/// Un échange de couples entre dépendances n'a aucun ordre possible à un changement par entité.
fn swaps_pairs(changes: &ChangeSet) -> bool {
    let moved = changes.0.iter().filter(|c| {
        matches!((&c.before, &c.after), (Some(Entity::Dependency(a)), Some(Entity::Dependency(b)))
            if (a.from, a.to) != (b.from, b.to))
    });
    moved.count() > 1
}

pub(crate) fn check_merged(target: &Project, changes: &ChangeSet) -> Project {
    let merged = apply_like_database(target, changes, true);
    // Même en chemin, aucun système ne se retrouve dans une boucle, hors d'atteinte de la racine.
    let mut step = target.clone();
    for change in &changes.0 {
        step.apply(&ChangeSet(vec![change.clone()]));
        let reachable = step.entities().into_iter();
        let reachable = reachable.filter(|e| matches!(e, Entity::System(_)));
        assert_eq!(reachable.count(), step.systems().count());
    }
    check_integrity(&merged);
    let back = apply_like_database(&merged, &changes.inverse(), true);
    assert_eq!(&back, target);
    merged
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, failure_persistence: None, ..Default::default() })]

    #[test]
    fn merges_are_safe(
        common in prop::collection::vec(step(), 0..50),
        ours in prop::collection::vec(step(), 0..30),
        theirs in prop::collection::vec(step(), 1..30),
        choices in prop::collection::vec(any::<bool>(), 32),
    ) {
        let mut ids = Ids(100);
        let mut ws = Workspace::new(Project::new("Projet"));
        play(&mut ws, &common, &mut ids);
        let base = ws.project().clone();
        let mut target = Workspace::new(base.clone());
        play(&mut target, &ours, &mut ids);
        let target = target.project().clone();
        let mut transaction = Workspace::new(base.clone());
        let log = play(&mut transaction, &theirs, &mut ids);
        let transaction = transaction.project().clone();

        // Effet net : équivalent à la suite, une seule fois chaque entité.
        let net = log.net_effect();
        let pairs = !swaps_pairs(&net);
        prop_assert_eq!(&apply_like_database(&base, &net, pairs), &transaction);
        prop_assert_eq!(&apply_like_database(&transaction, &net.inverse(), pairs), &base);
        let touched: BTreeSet<_> = net.0.iter().map(Change::entity_id).collect();
        prop_assert_eq!(touched.len(), net.0.len());
        prop_assert_eq!(log.net_effect().net_effect(), net.clone());

        // Sans divergence : avance rapide, dans les deux sens, sans conflit.
        let none = Resolutions::new();
        let forward = merge(&base, &net, &none).expect("aucune divergence");
        prop_assert_eq!(&check_merged(&base, &forward), &transaction);
        let back = merge(&transaction, &log.inverse(), &none).expect("aucune divergence");
        prop_assert_eq!(&check_merged(&transaction, &back), &base);
        prop_assert!(merge(&transaction, &log, &none).expect("déjà en place").is_empty());

        // Avec divergence.
        match merge(&target, &net, &none) {
            Ok(changes) => {
                let merged = check_merged(&target, &changes);
                let again = merge(&merged, &net, &none).expect("déjà en place");
                prop_assert!(again.is_empty(), "{again:?}");
            }
            Err(conflicts) => {
                let order: Vec<_> = conflicts.iter().map(|c| c.entity).collect();
                prop_assert!(!order.is_empty() && order.is_sorted());
                prop_assert_eq!(merge(&target, &net, &none), Err(conflicts.clone()));
                let keep = order.iter().map(|id| (*id, Resolution::KeepTarget)).collect();
                let kept = merge(&target, &net, &keep);
                prop_assert!(kept.is_ok(), "{conflicts:#?}\n{kept:#?}");
                check_merged(&target, &kept.unwrap_or_default());
            }
        }

        // Réponses quelconques : on finit toujours par aboutir.
        let mut choices = choices.into_iter().cycle();
        let mut resolutions = Resolutions::new();
        let mut rounds = 0;
        let changes = loop {
            match merge(&target, &net, &resolutions) {
                Ok(changes) => break changes,
                Err(conflicts) => for c in conflicts {
                    let invalid = matches!(c.kind, ConflictKind::Invalid(_));
                    // Déjà tranché : seul `Invalid` peut redemander, et seulement `KeepTarget`.
                    let known = resolutions.get(&c.entity);
                    prop_assert!(known.is_none() || invalid && known == Some(&Resolution::TakeIncoming));
                    let take = !invalid && choices.next() == Some(true);
                    let choice = if take { Resolution::TakeIncoming } else { Resolution::KeepTarget };
                    resolutions.insert(c.entity, choice);
                },
            }
            rounds += 1;
            prop_assert!(rounds < 100);
        };
        check_merged(&target, &changes);
    }
}

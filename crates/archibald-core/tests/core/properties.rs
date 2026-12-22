//! Suites de commandes aléatoires : annulation, rejeu, intégrité à chaque changement intermédiaire.

use crate::generator::{Ids, Step, check_integrity, resolve, step};
use archibald_core::*;
use proptest::prelude::*;

/// Intention abstraite : les sélecteurs sont résolus selon l'état du projet à ce moment-là.
#[derive(Clone, Debug)]
enum Op {
    One(Step),
    Batch(Vec<Step>),
    Undo,
    Redo,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        12 => step().prop_map(Op::One),
        3 => prop::collection::vec(step(), 0..6).prop_map(Op::Batch),
        1 => Just(Op::Undo),
        1 => Just(Op::Redo),
    ]
}

/// Une dépendance automatique reçoit un nouvel id à chaque exécution : une commande qui vise
/// celle d'un essai ne veut rien dire dans le lot réel.
fn targets_only_known(command: &Command, trial: &Project, real: &Project) -> bool {
    let known = |id: &EntityId| match id {
        EntityId::Dependency(d) => {
            real.dependency(*d).is_some()
                || d.0.get_version_num() == 0
                || trial.entity(*id).is_none()
        }
        _ => true,
    };
    match command {
        Command::Update(e) => known(&e.id()),
        Command::Delete(ids) => ids.iter().all(known),
        _ => true,
    }
}

/// Les requêtes indexées donnent ce que donnerait un balayage complet.
fn check_queries(p: &Project) {
    for s in p.systems() {
        let children: Vec<_> = p.child_systems(s.id).collect();
        let scan: Vec<_> = p.systems().filter(|c| c.parent == Some(s.id)).collect();
        assert_eq!(children, scan);
        let classes: Vec<_> = p.classes_of(s.id).collect();
        let scan: Vec<_> = p.classes().filter(|c| c.system == s.id).collect();
        assert_eq!(classes, scan);
        for (scope, listed) in [
            (MetadataScope::Descendants, p.fields_transmitted_by(s.id)),
            (MetadataScope::Own, p.own_fields(s.id)),
        ] {
            let mine = |f: &&MetadataField| f.owner == s.id && f.scope == scope;
            let mut scan: Vec<_> = p.metadata_fields().filter(mine).collect();
            scan.sort_by_key(|f| (f.order, f.id));
            assert_eq!(listed, scan);
        }
        for to in p.systems() {
            let scan = p.is_ancestor_or_self(s.id, to.id)
                || p.is_ancestor_or_self(to.id, s.id)
                || p.dependencies().any(|d| {
                    p.is_ancestor_or_self(d.from, s.id) && p.is_ancestor_or_self(d.to, to.id)
                });
            assert_eq!(p.can_use_types_of(s.id, to.id), scan);
        }
    }
    for c in p.classes() {
        let mut scan: Vec<_> = p.attributes().filter(|a| a.class == c.id).collect();
        scan.sort_by_key(|a| (a.order, a.id));
        assert_eq!(p.attributes_of(c.id), scan);
        let mut scan: Vec<_> = p.methods().filter(|m| m.class == c.id).collect();
        scan.sort_by_key(|m| (m.order, m.id));
        assert_eq!(p.methods_of(c.id), scan);
    }
    for m in p.methods() {
        let mut scan: Vec<_> = p.parameters().filter(|x| x.method == m.id).collect();
        scan.sort_by_key(|x| (x.order, x.id));
        assert_eq!(p.parameters_of(m.id), scan);
    }
}

/// Rejoue changement par changement, comme la base : chaque état intermédiaire doit être intègre
/// et chaque `before` décrire l'état réel.
fn replay(copy: &mut Project, changes: &ChangeSet) {
    for change in &changes.0 {
        let id = change.entity_id().expect("changement non vide");
        assert_eq!(copy.entity(id), change.before);
        assert_ne!(change.before, change.after);
        copy.apply(&ChangeSet(vec![change.clone()]));
        check_integrity(copy);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, failure_persistence: None, ..Default::default() })]

    #[test]
    fn random_sequences_stay_consistent(ops in prop::collection::vec(op(), 1..120)) {
        let mut ids = Ids(100);
        let initial = Project::new("Projet");
        let mut ws = Workspace::new(initial.clone());
        let mut copy = initial.clone();

        for op in &ops {
            let before = ws.project().clone();
            let command = match op {
                Op::Undo | Op::Redo => {
                    let undo = matches!(op, Op::Undo);
                    let changes = if undo { ws.undo() } else { ws.redo() };
                    replay(&mut copy, &changes.unwrap_or_default());
                    prop_assert_eq!(&copy, ws.project());
                    continue;
                }
                Op::One(step) => resolve(step, ws.project(), &mut ids),
                Op::Batch(steps) => {
                    // Le lot doit réussir ou échouer comme les mêmes commandes une à une.
                    let mut single = ws.clone();
                    let mut commands = Vec::new();
                    let mut failure = None;
                    for step in steps {
                        let Some(command) = resolve(step, single.project(), &mut ids) else {
                            continue;
                        };
                        if !targets_only_known(&command, single.project(), ws.project()) {
                            continue;
                        }
                        commands.push(command.clone());
                        if let Err(error) = single.execute(command) {
                            failure = Some(error);
                            break;
                        }
                    }
                    let outcome = ws.clone().execute(Command::Batch(commands.clone()));
                    prop_assert_eq!(outcome.err(), failure);
                    Some(Command::Batch(commands))
                }
            };
            let Some(command) = command else { continue };
            match ws.execute(command) {
                Ok(changes) => {
                    prop_assert_eq!(changes.is_empty(), ws.project() == &before);
                    replay(&mut copy, &changes);
                    let mut back = copy.clone();
                    replay(&mut back, &changes.inverse());
                    prop_assert_eq!(&back, &before);
                }
                Err(_) => prop_assert_eq!(ws.project(), &before),
            }
            prop_assert_eq!(&copy, ws.project());
            check_queries(ws.project());
        }

        while ws.redo().is_some() {}
        let last = ws.project().clone();
        prop_assert_eq!(Project::from_entities(last.entities()), Some(last.clone()));
        prop_assert!(diagnose(&last).is_sorted_by_key(|d| std::cmp::Reverse(d.severity)));
        copy = last.clone();
        while let Some(changes) = ws.undo() {
            replay(&mut copy, &changes);
        }
        prop_assert_eq!(ws.project(), &initial);
        prop_assert_eq!(&copy, &initial);
        while ws.redo().is_some() {}
        prop_assert_eq!(ws.project(), &last);
    }
}

//! Commandes aléatoires avec des genres de nœuds, des références et des entrées / sorties, puis
//! fusion : les règles des genres tiennent toujours. Séparé de `generator.rs`, que
//! `archibald-store` inclut.

use crate::generator::{Ids, Step, check_integrity, resolve};
use crate::merge_properties::check_merged;
use archibald_core::*;
use proptest::prelude::*;
use uuid::Uuid;

const KINDS: [SystemKind; 11] = [
    SystemKind::Standard,
    SystemKind::Application,
    SystemKind::External,
    SystemKind::Action,
    SystemKind::Task,
    SystemKind::HttpEndpoint,
    SystemKind::HttpCall,
    SystemKind::File,
    SystemKind::Message,
    SystemKind::Notification,
    SystemKind::Reference,
];

fn step() -> impl Strategy<Value = Step> {
    (0u8..32, 0usize..64, 0usize..64, 0usize..64).prop_map(|(kind, a, b, c)| Step { kind, a, b, c })
}

fn pick<T>(items: impl IntoIterator<Item = T>, index: usize) -> Option<T> {
    let items: Vec<_> = items.into_iter().collect();
    let len = items.len().max(1);
    items.into_iter().nth(index % len)
}

fn resolve_kinds(step: &Step, p: &Project, ids: &mut Ids) -> Option<Command> {
    let Step { kind: op, a, b, c } = *step;
    if op < 22 {
        return resolve(step, p, ids);
    }
    let system = |i| pick(p.systems().map(|s| s.id), i);
    let class = |i| pick(p.classes().map(|c| c.id), i);
    let mut next = || {
        ids.0 += 1;
        Uuid::from_u128(ids.0)
    };
    Some(match op {
        22..=25 => {
            let mut s = System::new(Some(system(a)?), "N", Position::default());
            s.id = SystemId(next());
            s.kind = KINDS[b % KINDS.len()];
            if s.kind == SystemKind::Reference {
                s.target = system(c);
            }
            Command::Create(s.into())
        }
        26 => {
            let ty = match (c % 3, class(b)) {
                (0, _) | (_, None) => TypeRef::Unspecified,
                (1, Some(k)) => TypeRef::Class(k),
                (_, Some(k)) => TypeRef::List(Box::new(TypeRef::Class(k))),
            };
            Command::Create(
                IoValue {
                    id: IoValueId(next()),
                    owner: system(a)?,
                    direction: [IoDirection::Input, IoDirection::Output][c % 2],
                    name: "v".into(),
                    description: String::new(),
                    comment: String::new(),
                    spec: TypeSpec {
                        ty,
                        passing: Passing::Unspecified,
                    },
                    order: 0,
                }
                .into(),
            )
        }
        27..=29 => {
            let mut s = p.system(system(a)?)?.clone();
            s.kind = KINDS[b % KINDS.len()];
            s.target = match s.kind {
                SystemKind::Reference => system(c),
                _ => None,
            };
            Command::Update(s.into())
        }
        _ => {
            let references = p.systems().filter(|s| s.kind == SystemKind::Reference);
            let mut s = pick(references.cloned(), a)?;
            s.target = system(b);
            Command::Update(s.into())
        }
    })
}

/// Les règles des genres, en plus de celles de [`check_integrity`].
fn check_kinds(p: &Project) {
    check_integrity(p);
    assert!(p.is_valid());
    let kind = |id| p.system(id).expect("système").kind;
    for s in p.systems() {
        match s.parent {
            Some(parent) => assert!(kind(parent).accepts_child(s.kind), "{s:?}"),
            None => assert_eq!(s.kind, SystemKind::Standard),
        }
        assert_eq!(s.kind == SystemKind::Reference, s.target.is_some(), "{s:?}");
        if let Some(target) = s.target {
            let aim = p.system(target).expect("cible");
            assert_ne!(aim.kind, SystemKind::Reference);
            let place = s.parent.expect("parent");
            let aim_place = aim.parent.expect("pas la racine");
            assert!(
                !p.is_ancestor_or_self(place, aim_place),
                "{s:?} au-dessus de {aim:?}"
            );
            assert!(p.references_to(target).contains(&s.id));
        }
    }
    for c in p.classes() {
        assert!(kind(c.system).accepts_classes());
    }
    for v in p.all_io_values() {
        assert!(kind(v.owner).accepts_io(v.direction));
    }
    for d in p.dependencies() {
        assert_ne!(kind(d.from), SystemKind::Reference);
        assert_ne!(kind(d.to), SystemKind::Reference);
    }
    for f in p.metadata_fields() {
        assert_ne!(kind(f.owner), SystemKind::Reference);
    }
    for v in p.metadata_values() {
        assert_ne!(kind(v.system), SystemKind::Reference);
    }
}

fn play(ws: &mut Workspace, steps: &[Step], ids: &mut Ids) -> ChangeSet {
    let mut log = ChangeSet::default();
    for step in steps {
        if let Some(command) = resolve_kinds(step, ws.project(), ids)
            && let Ok(changes) = ws.execute(command)
        {
            log.0.extend(changes.0);
        }
    }
    log
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..Default::default() })]

    #[test]
    fn kind_rules_survive_commands_and_merges(
        common in prop::collection::vec(step(), 0..60),
        ours in prop::collection::vec(step(), 0..30),
        theirs in prop::collection::vec(step(), 1..30),
        choices in prop::collection::vec(any::<bool>(), 32),
    ) {
        let mut ids = Ids(100);
        let mut ws = Workspace::new(Project::new("Projet"));
        play(&mut ws, &common, &mut ids);
        let base = ws.project().clone();
        check_kinds(&base);
        let entities = base.entities();
        let read_back = Project::from_entities(entities);
        prop_assert_eq!(read_back.as_ref(), Some(&base));

        let mut target = Workspace::new(base.clone());
        play(&mut target, &ours, &mut ids);
        let target = target.project().clone();
        check_kinds(&target);
        let mut transaction = Workspace::new(base.clone());
        let log = play(&mut transaction, &theirs, &mut ids);
        check_kinds(transaction.project());

        let none = Resolutions::new();
        let forward = merge(&base, &log.net_effect(), &none).expect("aucune divergence");
        prop_assert_eq!(&check_merged(&base, &forward), transaction.project());

        let net = log.net_effect();
        let mut choices = choices.into_iter().cycle();
        let mut resolutions = Resolutions::new();
        let mut rounds = 0;
        let changes = loop {
            match merge(&target, &net, &resolutions) {
                Ok(changes) => break changes,
                Err(conflicts) => for c in conflicts {
                    let invalid = matches!(c.kind, ConflictKind::Invalid(_));
                    let take = !invalid && choices.next() == Some(true);
                    let choice = if take { Resolution::TakeIncoming } else { Resolution::KeepTarget };
                    resolutions.insert(c.entity, choice);
                },
            }
            rounds += 1;
            prop_assert!(rounds < 100);
        };
        let merged = check_merged(&target, &changes);
        check_kinds(&merged);
    }
}

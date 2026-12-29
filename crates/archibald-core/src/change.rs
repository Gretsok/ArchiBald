use crate::implementations::implementation_depths;
use crate::{ClassId, Dependency, Entity, EntityId, SystemId, SystemKind};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

/// État d'une entité avant et après. `before: None` = création, `after: None` = suppression.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub before: Option<Entity>,
    pub after: Option<Entity>,
}

impl Change {
    pub fn created(entity: impl Into<Entity>) -> Self {
        Self {
            before: None,
            after: Some(entity.into()),
        }
    }

    pub fn deleted(entity: impl Into<Entity>) -> Self {
        Self {
            before: Some(entity.into()),
            after: None,
        }
    }

    pub fn updated(before: impl Into<Entity>, after: impl Into<Entity>) -> Self {
        Self {
            before: Some(before.into()),
            after: Some(after.into()),
        }
    }

    /// `None` seulement pour un changement vide, que les constructeurs ne produisent jamais.
    pub fn entity_id(&self) -> Option<EntityId> {
        self.after.as_ref().or(self.before.as_ref()).map(Entity::id)
    }
}

/// Suite de changements indivisible, dans un ordre applicable tel quel : un parent est créé avant
/// ses enfants et supprimé après eux. [`ChangeSet::inverse`] conserve cette propriété.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChangeSet(pub Vec<Change>);

impl ChangeSet {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Effet net : un changement par entité touchée (premier `before`, dernier `after`), sans ceux
    /// qui s'annulent, dans un ordre applicable.
    ///
    /// Seule exception à cet ordre : deux dépendances qui ont échangé leurs extrémités, impossible
    /// à écrire en un changement chacune. [`merge`](crate::merge) sait le faire.
    pub fn net_effect(&self) -> Self {
        let changes: Vec<_> = (self.initial_and_final_states().into_values())
            .filter(|(before, after)| before != after)
            .map(|(before, after)| Change {
                before: before.clone(),
                after: after.clone(),
            })
            .collect();
        let parents = parents_among(&changes, |c| c.after.as_ref());
        Self(in_applicable_order(
            changes,
            |id| depth_among(&parents, id),
            false,
        ))
    }

    /// Vrai si chaque entité finit comme elle a commencé (aller-retour dans un lot).
    pub(crate) fn changes_nothing(&self) -> bool {
        (self.initial_and_final_states().values()).all(|(before, after)| before == after)
    }

    fn initial_and_final_states(&self) -> BTreeMap<EntityId, (&Option<Entity>, &Option<Entity>)> {
        let mut states = BTreeMap::new();
        for change in &self.0 {
            if let Some(id) = change.entity_id() {
                let state = states.entry(id).or_insert((&change.before, &change.after));
                state.1 = &change.after;
            }
        }
        states
    }

    pub fn inverse(&self) -> Self {
        let swap = |c: &Change| Change {
            before: c.after.clone(),
            after: c.before.clone(),
        };
        Self(self.0.iter().rev().map(swap).collect())
    }
}

type Parents = HashMap<SystemId, Option<SystemId>>;

/// Parent de chaque système d'un des deux côtés des changements, choisi par `side`.
fn parents_among(changes: &[Change], side: impl Fn(&Change) -> Option<&Entity>) -> Parents {
    let systems = changes.iter().filter_map(|c| match side(c) {
        Some(Entity::System(s)) => Some((s.id, s.parent)),
        _ => None,
    });
    systems.collect()
}

/// Profondeur parmi les seuls systèmes connus. Bornée : des changements venus d'ailleurs peuvent
/// décrire une boucle.
fn depth_among(parents: &Parents, id: SystemId) -> usize {
    std::iter::successors(Some(id), |id| *parents.get(id)?)
        .take(parents.len() + 1)
        .count()
}

/// Range un changement par entité dans un ordre applicable en base, à l'endroit comme à l'envers.
///
/// Les dépendances supprimées partent en tête et les nouvelles arrivent après les modifiées, car
/// un couple de systèmes n'en admet qu'une. `depth_after` est la profondeur finale d'un système :
/// déplacer les plus hauts d'abord évite toute boucle passagère. `split_swaps` autorise à supprimer
/// puis recréer une dépendance quand un échange ne laisse aucun autre choix.
pub(crate) fn in_applicable_order(
    mut changes: Vec<Change>,
    depth_after: impl Fn(SystemId) -> usize,
    split_swaps: bool,
) -> Vec<Change> {
    let deleted = parents_among(&changes, |c| match c.after {
        None => c.before.as_ref(),
        Some(_) => None,
    });
    // Une classe arrive après celles qu'elle implémente et part avant elles.
    let depths_among = |side: fn(&Change) -> Option<&Entity>| {
        let entities = changes.iter().filter_map(side);
        implementation_depths(entities.filter_map(|entity| match entity {
            Entity::Class(class) => Some(class),
            _ => None,
        }))
    };
    let created_depths = depths_among(|c| match c.before {
        None => c.after.as_ref(),
        Some(_) => None,
    });
    let deleted_depths = depths_among(|c| match c.after {
        None => c.before.as_ref(),
        Some(_) => None,
    });
    let implementation_depth = |depths: &HashMap<ClassId, usize>, id: Option<EntityId>| match id {
        Some(EntityId::Class(id)) => depths.get(&id).copied(),
        _ => None,
    };
    changes.sort_by_cached_key(|change| {
        let id = change.entity_id();
        let rank = id.map_or(0, containment_rank);
        let link = matches!(
            id,
            Some(EntityId::Dependency(_) | EntityId::MetadataValue(..))
        );
        let system = match id {
            Some(EntityId::System(id)) => Some(id),
            _ => None,
        };
        // Une référence arrive après sa cible et part avant elle, quelle que soit leur hauteur.
        let reference = matches!(
            change.after.as_ref().or(change.before.as_ref()),
            Some(Entity::System(s)) if s.kind == SystemKind::Reference
        );
        let depth = implementation_depth(&created_depths, id);
        let depth = depth.unwrap_or_else(|| system.map_or(0, &depth_after));
        let top_down = (rank, reference, depth);
        let depth = implementation_depth(&deleted_depths, id);
        let depth = depth.unwrap_or_else(|| system.map_or(0, |s| depth_among(&deleted, s)));
        let bottom_up = (Reverse(rank), !reference, Reverse(depth));
        let (phase, descending, ascending) = match (&change.before, &change.after) {
            (_, None) if link => (0, None, None),
            (None, _) if !link => (1, None, Some(top_down)),
            (Some(_), Some(_)) => (2, None, Some(top_down)),
            (None, _) => (3, None, Some(top_down)),
            (_, None) => (4, Some(bottom_up), None),
        };
        (phase, descending, ascending, id)
    });
    order_dependency_updates(changes, split_swaps)
}

/// Les contenants avant leur contenu.
fn containment_rank(id: EntityId) -> u8 {
    match id {
        EntityId::System(_) => 0,
        EntityId::MetadataField(_) => 1,
        EntityId::Class(_) => 2,
        EntityId::Method(_) => 3,
        EntityId::Attribute(_) => 4,
        EntityId::Parameter(_) => 5,
        EntityId::ReturnValue(_) => 6,
        EntityId::IoValue(_) => 7,
        EntityId::MetadataValue(..) => 8,
        EntityId::Dependency(_) => 9,
    }
}

/// Systèmes de départ et d'arrivée d'une dépendance.
type Endpoints = (SystemId, SystemId);

/// Couples libéré et pris par la modification d'une dépendance.
fn freed_and_taken_endpoints(change: &Change) -> Option<(Endpoints, Endpoints)> {
    let endpoints = |d: &Dependency| (d.from, d.to);
    match (&change.before, &change.after) {
        (Some(Entity::Dependency(a)), Some(Entity::Dependency(b)))
            if endpoints(a) != endpoints(b) =>
        {
            Some((endpoints(a), endpoints(b)))
        }
        _ => None,
    }
}

/// Une dépendance ne prend un couple qu'une fois celui-ci libéré par celle qui l'occupait.
fn order_dependency_updates(changes: Vec<Change>, split_swaps: bool) -> Vec<Change> {
    let Some(start) = changes
        .iter()
        .position(|c| freed_and_taken_endpoints(c).is_some())
    else {
        return changes;
    };
    let mut out = Vec::with_capacity(changes.len() + 1);
    let mut waiting: BTreeMap<Endpoints, Change> = BTreeMap::new();
    let mut rest = Vec::new();
    for (position, change) in changes.into_iter().enumerate() {
        match freed_and_taken_endpoints(&change) {
            Some((freed, _)) => rest.extend(waiting.insert(freed, change)),
            None if position < start => out.push(change),
            None => rest.push(change),
        }
    }
    while let Some(first) = waiting.keys().next().copied() {
        // Remonter la file jusqu'à un couple libre, ou constater qu'elle se mord la queue.
        let mut chain: Vec<(Endpoints, Change)> = Vec::new();
        let mut next = first;
        while let Some(change) = waiting.remove(&next) {
            let taken = freed_and_taken_endpoints(&change).map_or(next, |(_, taken)| taken);
            chain.push((next, change));
            next = taken;
        }
        let looped = next == first;
        let split = (looped && split_swaps).then(|| chain.pop()).flatten();
        let (removed, created) = split
            .map(|(_, Change { before, after })| {
                let removed = Change {
                    before,
                    after: None,
                };
                let created = Change {
                    before: None,
                    after,
                };
                (removed, created)
            })
            .unzip();
        out.extend(removed);
        out.extend(chain.into_iter().rev().map(|(_, change)| change));
        out.extend(created);
    }
    out.extend(rest);
    out
}

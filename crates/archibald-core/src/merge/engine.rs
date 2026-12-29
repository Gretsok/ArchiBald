//! Calcul de la fusion : on construit le résultat, on relève ce qui n'y tient pas, on écarte ou on
//! signale, et on recommence jusqu'à ce que plus rien ne bouge. Chaque tour écarte au moins un
//! changement, et le projet d'origine est valide : le calcul se termine sur un projet valide.

use super::fields::{differs_only_by_layout, merge_entity};
use super::{Conflict, ConflictKind, Resolution, Resolutions};
use crate::change::in_applicable_order;
use crate::*;
use std::collections::{BTreeMap, BTreeSet};

type Changes = BTreeMap<EntityId, Change>;

pub(super) fn compute_merge(
    target: &Project,
    changes: &ChangeSet,
    resolutions: &Resolutions,
) -> Result<ChangeSet, Vec<Conflict>> {
    let net = changes.net_effect().0.into_iter();
    let changes: Changes = net.filter_map(|c| Some((c.entity_id()?, c))).collect();
    let resolutions = with_required_entities_recreated(target, &changes, resolutions);

    // Écarter une entité peut en rendre d'autres impossibles. Ces suites-là s'écartent en silence ;
    // pour les reconnaître, on regarde d'abord les conflits qui existent sans rien écarter.
    let mut independent_conflicts = None;
    if resolutions.values().any(|r| *r == Resolution::KeepTarget) {
        let mut others = resolutions.clone();
        others.retain(|_, r| *r != Resolution::KeepTarget);
        let mut first = MergeSolver::new(target, &changes, others, None);
        first.solve();
        independent_conflicts = Some(first.conflicts.into_keys().collect());
    }
    let mut solver = MergeSolver::new(target, &changes, resolutions, independent_conflicts);
    let mut result = solver.solve();
    if solver.conflicts.is_empty() {
        solver.merge_duplicate_dependencies(&mut result);
        return Ok(solver.changes_leading_to(&result));
    }
    let conflict = |(id, kind)| {
        let change = changes.get(&id);
        Conflict {
            entity: id,
            kind,
            base: change.and_then(|c| c.before.clone()),
            target: target.entity(id),
            incoming: change.and_then(|c| c.after.clone()),
        }
    };
    Err(solver.conflicts.into_iter().map(conflict).collect())
}

/// Recréer une entité recrée ses parents disparus, sauf avis contraire explicite.
fn with_required_entities_recreated(
    target: &Project,
    changes: &Changes,
    resolutions: &Resolutions,
) -> Resolutions {
    let mut out = resolutions.clone();
    let taken = resolutions
        .iter()
        .filter(|(_, r)| **r == Resolution::TakeIncoming);
    let mut pending: Vec<_> = taken.map(|(id, _)| *id).collect();
    while let Some(id) = pending.pop() {
        let incoming = changes.get(&id).and_then(|c| c.after.as_ref());
        let Some(incoming) = incoming.filter(|_| target.entity(id).is_none()) else {
            continue;
        };
        for parent in incoming.required_entities() {
            if target.entity(parent).is_none() && !out.contains_key(&parent) {
                out.insert(parent, Resolution::TakeIncoming);
                pending.push(parent);
            }
        }
    }
    out
}

/// Ne garde que les suspects dont le drapeau est levé, dans l'ordre donné.
fn guilty_among<const N: usize>(suspects: [(EntityId, bool); N]) -> Vec<EntityId> {
    let guilty = suspects.into_iter().filter(|(_, is_guilty)| *is_guilty);
    guilty.map(|(id, _)| id).collect()
}

/// Cherche quels changements écarter ou signaler pour que le résultat reste un projet valide. Ils se
/// contraignent entre eux (un système déplacé, ses dépendances, ses métadonnées…) : aucun ne peut
/// être jugé seul, d'où un résultat reconstruit et contrôlé en entier à chaque tour.
struct MergeSolver<'a> {
    target: &'a Project,
    changes: &'a Changes,
    resolutions: Resolutions,
    /// Conflits qui ne doivent rien aux `KeepTarget` ; `None` si personne n'a rien écarté.
    independent_conflicts: Option<BTreeSet<EntityId>>,
    /// Changements écartés : l'entité reste telle que dans le projet.
    dropped: BTreeSet<EntityId>,
    /// Entités emportées par une suppression que l'utilisateur a confirmée.
    cascade_deleted: BTreeSet<EntityId>,
    /// Types qui visaient des classes dont la suppression a été confirmée : classe → nom.
    detached_types: BTreeMap<EntityId, BTreeMap<ClassId, String>>,
    /// Dépendance créée en double → celle du projet, qui la remplace.
    duplicates: BTreeMap<DependencyId, DependencyId>,
    conflicts: BTreeMap<EntityId, ConflictKind>,
    progressed: bool,
}

impl<'a> MergeSolver<'a> {
    fn new(
        target: &'a Project,
        changes: &'a Changes,
        resolutions: Resolutions,
        independent_conflicts: Option<BTreeSet<EntityId>>,
    ) -> Self {
        Self {
            target,
            changes,
            resolutions,
            independent_conflicts,
            dropped: BTreeSet::new(),
            cascade_deleted: BTreeSet::new(),
            detached_types: BTreeMap::new(),
            duplicates: BTreeMap::new(),
            conflicts: BTreeMap::new(),
            progressed: false,
        }
    }

    /// Recommence avec moins de changements tant qu'il a fallu en écarter : ôter l'un peut rendre
    /// un autre impossible, ou lever un conflit.
    fn solve(&mut self) -> Project {
        loop {
            self.progressed = false;
            self.conflicts.clear();
            self.duplicates.clear();
            let result = self.build_candidate();
            self.check_references(&result);
            self.check_hierarchy(&result);
            self.check_dependencies(&result);
            self.check_metadata(&result);
            self.check_kinds(&result);
            self.check_implementations(&result);
            if !self.progressed {
                return result;
            }
        }
    }

    fn resolution(&self, id: EntityId) -> Option<Resolution> {
        self.resolutions.get(&id).copied()
    }

    fn takes_incoming(&self, id: EntityId) -> bool {
        self.resolution(id) == Some(Resolution::TakeIncoming)
    }

    fn has_active_change(&self, id: EntityId) -> bool {
        self.changes.contains_key(&id) && !self.dropped.contains(&id)
    }

    fn drop_change(&mut self, id: EntityId) {
        if self.has_active_change(id) {
            self.dropped.insert(id);
            self.progressed = true;
        }
    }

    /// Signale l'entité, ou l'écarte si l'utilisateur l'a demandé ou si c'est la suite d'un refus.
    fn report_or_drop(&mut self, id: EntityId, kind: ConflictKind) {
        let known = self
            .independent_conflicts
            .as_ref()
            .is_none_or(|g| g.contains(&id));
        if self.resolution(id) == Some(Resolution::KeepTarget) || !known {
            self.drop_change(id);
        } else if self.has_active_change(id) {
            self.conflicts.entry(id).or_insert(kind);
        }
    }

    /// Met en cause un seul des changements responsables : l'écarter suffit, et ce choix est
    /// stable. Ceux que l'utilisateur a déjà refusés passent d'abord.
    fn report_or_drop_one_of(&mut self, guilty: &[EntityId], error: CommandError) {
        // Un changement déjà écarté n'y est plus pour rien.
        let mut guilty = guilty.to_vec();
        guilty.retain(|id| self.has_active_change(*id));
        let refused = |id: &&EntityId| self.resolution(**id) == Some(Resolution::KeepTarget);
        let chosen = guilty.iter().find(refused).or(guilty.first());
        if let Some(id) = chosen.copied() {
            self.report_or_drop(id, ConflictKind::Invalid(error));
        }
    }

    // --- Suppressions demandées par les changements ---

    fn requests_deletion(&self, id: EntityId) -> bool {
        id != EntityId::System(self.target.root())
            && self.changes.get(&id).is_some_and(|c| c.after.is_none())
    }

    fn entities_required_in_target(&self, id: EntityId) -> Vec<EntityId> {
        self.target
            .entity(id)
            .map_or(Vec::new(), |e| e.required_entities())
    }

    /// Supprimer un conteneur supprime son contenu : garder l'un garde l'autre, tant que tout ce
    /// dont il a besoin est là.
    fn survives_deletion(&self, id: EntityId) -> bool {
        if self.dropped.contains(&id) {
            return true;
        }
        let mut deleted = self.entities_required_in_target(id);
        deleted.retain(|o| self.requests_deletion(*o));
        !deleted.is_empty() && deleted.into_iter().all(|o| self.survives_deletion(o))
    }

    fn actually_deletes(&self, id: EntityId) -> bool {
        self.requests_deletion(id)
            && self.target.entity(id).is_some()
            && !self.survives_deletion(id)
    }

    /// Suppressions les plus hautes qui emportent `id`, ou lui-même.
    fn deletion_origins(&self, id: EntityId) -> Vec<EntityId> {
        let owners = self.entities_required_in_target(id).into_iter();
        let mut out: Vec<_> = owners
            .filter(|o| self.actually_deletes(*o))
            .flat_map(|o| self.deletion_origins(o))
            .collect();
        if out.is_empty() {
            out.push(id);
        }
        out
    }

    /// Vrai si l'utilisateur a confirmé cette suppression contestée ; la signale sinon.
    fn confirms_deletion(&mut self, id: EntityId) -> bool {
        let origins = self.deletion_origins(id);
        let confirmed = origins.iter().any(|o| self.takes_incoming(*o));
        if !confirmed {
            for origin in origins {
                self.report_or_drop(origin, ConflictKind::DeletedInChanges);
            }
        }
        confirmed
    }

    // --- Construction du résultat ---

    fn build_candidate(&mut self) -> Project {
        let mut result = self.target.clone();
        for (id, change) in self.changes {
            let before = self.target.entity(*id);
            let after = self.merged_state(*id, change, before.clone());
            result.apply_change(&Change { before, after });
        }
        for id in &self.cascade_deleted {
            if let Some(entity) = result.entity(*id) {
                result.apply_change(&Change::deleted(entity));
            }
        }
        for (id, classes) in &self.detached_types {
            if let Some(mut entity) = result.entity(*id) {
                for (class, name) in classes {
                    entity.detach_class(*class, name);
                }
                result.apply_change(&Change::created(entity));
            }
        }
        self.unlink_missing_elements(&mut result);
        result
    }

    /// Un élément qui n'est plus là n'est lié à aucune dépendance : cela ne mérite pas une question.
    fn unlink_missing_elements(&self, result: &mut Project) {
        let changed = self.changes.keys().filter_map(|id| match id {
            EntityId::Dependency(id) => Some(*id),
            _ => None,
        });
        let gone = self.changes.keys().chain(&self.cascade_deleted);
        let of_gone = gone.filter(|id| !result.contains(**id));
        let of_gone = of_gone.flat_map(|id| result.linked_by(*id));
        let suspects: BTreeSet<_> = changed.chain(of_gone).collect();
        for id in suspects {
            let Some(mut dependency) = result.dependency(id).cloned() else {
                continue;
            };
            let before = dependency.linked.len();
            dependency.linked.retain(|id| result.contains(*id));
            if dependency.linked.len() < before {
                result.apply_change(&Change::created(dependency));
            }
        }
    }

    fn merged_state(
        &mut self,
        id: EntityId,
        change: &Change,
        current: Option<Entity>,
    ) -> Option<Entity> {
        if self.dropped.contains(&id) {
            return current;
        }
        let before = change.before.as_ref();
        let Some(incoming) = &change.after else {
            return self.merged_state_of_deletion(id, before, current?);
        };
        if let Entity::System(system) = incoming
            && system.parent.is_none() != (system.id == self.target.root())
        {
            self.report_or_drop(id, ConflictKind::Invalid(CommandError::RootIsFixed));
            return current;
        }
        let Some(current) = current else {
            return self.merged_state_of_missing(id, before, incoming);
        };
        let incoming = self.without_obsolete_type_detachment(before, &current, incoming);
        if before == Some(&current) {
            return Some(incoming);
        }
        let (merged, disputed) = merge_entity(before, &current, &incoming, self.takes_incoming(id));
        if !disputed.is_empty() && self.resolution(id).is_none() {
            self.report_or_drop(id, ConflictKind::BothChanged(disputed));
        }
        Some(merged)
    }

    fn merged_state_of_deletion(
        &mut self,
        id: EntityId,
        before: Option<&Entity>,
        current: Entity,
    ) -> Option<Entity> {
        if id == EntityId::System(self.target.root()) {
            self.report_or_drop(id, ConflictKind::Invalid(CommandError::RootIsFixed));
            return Some(current);
        }
        if self.survives_deletion(id) {
            return Some(current);
        }
        if !before.is_some_and(|b| differs_only_by_layout(b, &current)) {
            self.confirms_deletion(id);
        }
        None
    }

    /// Absente du projet : création, ou entité que le projet a supprimée.
    fn merged_state_of_missing(
        &mut self,
        id: EntityId,
        before: Option<&Entity>,
        incoming: &Entity,
    ) -> Option<Entity> {
        let Some(before) = before.filter(|_| !self.takes_incoming(id)) else {
            return Some(incoming.clone());
        };
        let refused = |o: &EntityId| self.dropped.contains(o) && self.target.entity(*o).is_none();
        if incoming.required_entities().iter().any(refused) {
            self.drop_change(id);
        } else if !differs_only_by_layout(before, incoming) {
            self.report_or_drop(id, ConflictKind::DeletedInTarget);
        }
        None
    }

    /// Supprimer une classe a rendu externes les types qui la visaient. Cet effet n'a plus lieu
    /// d'être si une classe est gardée ou si le projet a changé ce type entre-temps : le type
    /// d'origine revient, et une classe vraiment disparue sera libérée par
    /// [`MergeSolver::check_references`].
    fn without_obsolete_type_detachment(
        &self,
        before: Option<&Entity>,
        current: &Entity,
        incoming: &Entity,
    ) -> Entity {
        let mut incoming = incoming.clone();
        let Some(old) = before.filter(|b| !b.types().is_empty()) else {
            return incoming;
        };
        let deleted: Vec<_> = (old.typed_classes().into_iter())
            .filter_map(|class| {
                let deletion = self.changes.get(&EntityId::Class(class));
                let deletion = deletion.filter(|c| c.after.is_none())?;
                Some((class, deletion.before.as_ref()?.name()?))
            })
            .collect();
        if deleted.is_empty() {
            return incoming;
        }
        let mut detached = old.clone();
        for (class, name) in &deleted {
            detached.detach_class(*class, name);
        }
        let kept = |class: ClassId| {
            let id = EntityId::Class(class);
            self.target.entity(id).is_some() && !self.actually_deletes(id)
        };
        let obsolete =
            current.types() != old.types() || deleted.iter().any(|(class, _)| kept(*class));
        // Même longueur dès que les deux listes sont égales.
        if obsolete && incoming.types() == detached.types() {
            incoming.types_mut().clone_from_slice(old.types());
        }
        incoming
    }

    // --- Contrôles ---

    /// Rien ne doit viser une entité absente.
    fn check_references(&mut self, result: &Project) {
        let mut suspects: BTreeSet<_> = self.changes.keys().copied().collect();
        for id in self.changes.keys().chain(&self.cascade_deleted) {
            if result.entity(*id).is_none() {
                suspects.extend(result.owned_by(*id));
                if let EntityId::Class(class) = id {
                    suspects.extend(result.typed_by(*class));
                }
            }
        }
        for id in suspects {
            let Some(entity) = result.entity(id) else {
                continue;
            };
            for owner in entity.required_entities() {
                if result.entity(owner).is_none() && self.must_follow_deletion(id, owner) {
                    self.cascade_deleted.insert(id);
                    self.progressed = true;
                }
            }
            for class in entity.typed_classes() {
                let class_id = EntityId::Class(class);
                if result.entity(class_id).is_none() && self.must_follow_deletion(id, class_id) {
                    let gone = self.target.class(class);
                    let name = gone.map(|c| c.name.clone()).unwrap_or_default();
                    let detached = self.detached_types.entry(id).or_default();
                    detached.insert(class, name);
                    self.progressed = true;
                }
            }
        }
    }

    /// `id` vise `missing`, absente du résultat. Vrai si c'est voulu, et que `id` doit donc s'y
    /// plier ; sinon l'un des deux est mis en cause.
    fn must_follow_deletion(&mut self, id: EntityId, missing: EntityId) -> bool {
        if self.cascade_deleted.contains(&missing) {
            return true;
        }
        if self.actually_deletes(missing) {
            return self.confirms_deletion(missing);
        }
        let change = self.changes.get(&missing);
        if change.is_none_or(|c| c.after.is_none()) {
            self.report_or_drop(id, ConflictKind::Invalid(CommandError::NotFound(missing)));
        } else if self.dropped.contains(&missing) {
            self.drop_change(id);
        } else {
            // La question est posée une fois, sur l'entité disparue : `id` suivra la réponse.
            self.report_or_drop(missing, ConflictKind::DeletedInTarget);
        }
        false
    }

    /// Le changement donne à ce système un autre parent que dans le projet.
    fn is_moved(&self, result: &Project, id: SystemId) -> bool {
        self.system_changed(result, id, |s| s.parent)
    }

    fn check_hierarchy(&mut self, result: &Project) {
        let systems = self.changes.keys().filter_map(|id| match id {
            EntityId::System(id) => Some(*id),
            _ => None,
        });
        let moved: Vec<_> = systems.filter(|id| self.is_moved(result, *id)).collect();
        let mut seen = BTreeSet::new();
        for start in moved {
            let mut path = Vec::new();
            let mut next = Some(start);
            while let Some(id) = next.filter(|id| seen.insert(*id)) {
                path.push(id);
                next = result.system(id).and_then(|s| s.parent);
            }
            // Revenir sur ce chemin-ci ferme une boucle ; sur un chemin précédent, non.
            let entry = next.and_then(|id| path.iter().position(|p| *p == id));
            if let Some(entry) = entry {
                let mut guilty = self.moved_systems_among(result, &path[entry..]);
                guilty.sort_unstable();
                self.report_or_drop_one_of(&guilty, CommandError::CyclicHierarchy);
            }
        }
        for system in result.systems() {
            let path = Self::path_to_root(result, system.id).unwrap_or_default();
            if path.len() > MAX_DEPTH {
                let guilty = self.moved_systems_among(result, &path);
                self.report_or_drop_one_of(&guilty, CommandError::TooDeep);
            }
        }
    }

    fn moved_systems_among(&self, result: &Project, systems: &[SystemId]) -> Vec<EntityId> {
        let moved = systems.iter().filter(|id| self.is_moved(result, **id));
        moved.map(|id| EntityId::System(*id)).collect()
    }

    /// Du système à la racine. `None` si le chemin est rompu ou boucle, ce qui est déjà signalé.
    fn path_to_root(result: &Project, id: SystemId) -> Option<Vec<SystemId>> {
        let limit = result.system_count();
        let mut path = vec![id];
        let mut system = result.system(id)?;
        while let Some(parent) = system.parent {
            if path.len() > limit {
                return None;
            }
            path.push(parent);
            system = result.system(parent)?;
        }
        Some(path)
    }

    fn check_dependencies(&mut self, result: &Project) {
        let mut pairs: BTreeMap<_, Vec<DependencyId>> = BTreeMap::new();
        for d in result.dependencies() {
            let id = EntityId::Dependency(d.id);
            if d.from == d.to {
                self.report_or_drop(id, ConflictKind::Invalid(CommandError::SelfDependency));
                continue;
            }
            pairs.entry((d.from, d.to)).or_default().push(d.id);
            let from = Self::path_to_root(result, d.from);
            let to = Self::path_to_root(result, d.to);
            let (Some(from), Some(to)) = (from, to) else {
                continue;
            };
            let find = |path: &[SystemId], end| path.iter().position(|id| *id == end);
            let between = match (find(&from, d.to), find(&to, d.from)) {
                (Some(end), _) => &from[..end],
                (_, Some(end)) => &to[..end],
                _ => continue,
            };
            let guilty = match self.changes_endpoints(d) {
                true => vec![id],
                false => self.moved_systems_among(result, between),
            };
            self.report_or_drop_one_of(&guilty, CommandError::DependencyAcrossHierarchy);
        }
        for ids in pairs.into_values().filter(|ids| ids.len() > 1) {
            let (existing, created): (Vec<_>, Vec<_>) = ids
                .into_iter()
                .partition(|id| self.target.dependency(*id).is_some());
            // La même dépendance créée des deux côtés : celle du projet suffit.
            let excess = match existing.first() {
                Some(first) => {
                    let replaced = created.into_iter().map(|id| (id, *first));
                    self.duplicates.extend(replaced);
                    existing
                }
                None => created,
            };
            if excess.len() > 1 {
                let excess = excess.iter().filter_map(|id| result.dependency(*id));
                let guilty: Vec<_> = excess
                    .filter(|d| self.changes_endpoints(d))
                    .map(|d| EntityId::Dependency(d.id))
                    .collect();
                self.report_or_drop_one_of(&guilty, CommandError::DuplicateDependency);
            }
        }
    }

    /// Le changement crée cette dépendance ou change ses extrémités.
    fn changes_endpoints(&self, d: &Dependency) -> bool {
        let old = self.target.dependency(d.id);
        self.has_active_change(EntityId::Dependency(d.id))
            && old.is_none_or(|old| (old.from, old.to) != (d.from, d.to))
    }

    fn check_metadata(&mut self, result: &Project) {
        for value in result.metadata_values() {
            let Some(field) = result.metadata_field(value.field) else {
                continue;
            };
            let id = EntityId::MetadataValue(value.system, value.field);
            let field_id = EntityId::MetadataField(field.id);
            let changed = self.changes_metadata_value(value);
            if field.scope == MetadataScope::Own {
                // Une valeur propre ne dépend d'aucun déplacement : seule la portée a pu changer.
                if field.owner != value.system {
                    let guilty = if changed {
                        [id, field_id]
                    } else {
                        [field_id, id]
                    };
                    self.report_or_drop_one_of(&guilty, CommandError::MetadataNotApplicable);
                }
            } else if Self::path_to_root(result, value.system)
                .is_some_and(|path| !path[1..].contains(&field.owner))
            {
                let mut guilty = vec![id];
                if self.target.entity(id).is_some() {
                    // Elle s'appliquait dans le projet : c'est un déplacement qui l'en empêche.
                    let mut path =
                        Self::path_to_root(self.target, value.system).unwrap_or_default();
                    path.truncate(path.iter().position(|s| *s == field.owner).unwrap_or(0));
                    guilty = self.moved_systems_among(result, &path);
                    guilty.push(field_id);
                }
                self.report_or_drop_one_of(&guilty, CommandError::MetadataNotApplicable);
            }
            if !field.kind.accepts(&value.content) {
                let guilty = if changed { id } else { field_id };
                self.report_or_drop_one_of(&[guilty], CommandError::MetadataTypeMismatch);
            }
        }
    }

    /// Le changement crée cette valeur ou lui donne un autre contenu.
    fn changes_metadata_value(&self, value: &MetadataValue) -> bool {
        self.has_active_change(EntityId::MetadataValue(value.system, value.field))
            && self.target.metadata_value(value.system, value.field) != Some(value)
    }

    /// Le genre d'un système a changé dans le résultat.
    fn kind_changed(&self, result: &Project, id: SystemId) -> bool {
        self.system_changed(result, id, |s| s.kind)
    }

    /// Le changement donne à ce système une autre valeur que dans le projet pour `field`.
    fn system_changed<T: PartialEq>(
        &self,
        result: &Project,
        id: SystemId,
        field: impl Fn(&System) -> T,
    ) -> bool {
        let value = |p: &Project| p.system(id).map(&field);
        self.has_active_change(EntityId::System(id)) && value(result) != value(self.target)
    }

    /// Le changement crée cette entité, absente du projet.
    fn creates(&self, id: EntityId) -> bool {
        self.has_active_change(id) && self.target.entity(id).is_none()
    }

    /// Ce que chaque genre admet, et les règles des références.
    fn check_kinds(&mut self, result: &Project) {
        use CommandError::*;
        for system in result.systems() {
            let id = system.id;
            let system_id = EntityId::System(id);
            let Some(parent) = system.parent.and_then(|p| result.system(p)) else {
                if system.kind != SystemKind::Standard && self.kind_changed(result, id) {
                    self.report_or_drop(system_id, ConflictKind::Invalid(RootIsFixed));
                }
                continue;
            };
            if !parent.kind.accepts_child(system.kind) {
                let guilty = guilty_among([
                    (
                        system_id,
                        self.system_changed(result, id, |s| (s.parent, s.kind)),
                    ),
                    (
                        EntityId::System(parent.id),
                        self.kind_changed(result, parent.id),
                    ),
                ]);
                self.report_or_drop_one_of(&guilty, KindNotAllowedHere);
            }
            self.check_target(result, system);
        }
        for class in result.classes() {
            let id = EntityId::Class(class.id);
            let moved = |p: &Project| p.class(class.id).map(|c| c.system);
            let placed = self.has_active_change(id) && moved(result) != moved(self.target);
            self.check_accepted_by(
                result,
                id,
                placed,
                class.system,
                SystemKind::accepts_classes,
            );
        }
        for value in result.all_io_values() {
            let id = EntityId::IoValue(value.id);
            // Une valeur existante peut aussi passer d'entrée à sortie.
            let turned = |old: &IoValue| old.direction != value.direction;
            let placed =
                self.has_active_change(id) && self.target.io_value(value.id).is_none_or(turned);
            let accepts = |k: SystemKind| k.accepts_io(value.direction);
            self.check_accepted_by(result, id, placed, value.owner, accepts);
        }
        for field in result.metadata_fields() {
            let id = EntityId::MetadataField(field.id);
            let placed = self.creates(id);
            let accepts = |k: SystemKind| k != SystemKind::Reference;
            self.check_accepted_by(result, id, placed, field.owner, accepts);
        }
        for value in result.metadata_values() {
            if result.is_reference(value.system) {
                let id = EntityId::MetadataValue(value.system, value.field);
                let holder_id = EntityId::System(value.system);
                let guilty = guilty_among([
                    (id, self.changes_metadata_value(value)),
                    (holder_id, self.kind_changed(result, value.system)),
                ]);
                self.report_or_drop_one_of(&guilty, MetadataNotApplicable);
            }
        }
        for d in result.dependencies() {
            if result.is_reference(d.from) || result.is_reference(d.to) {
                let guilty = guilty_among([
                    (EntityId::Dependency(d.id), self.changes_endpoints(d)),
                    (EntityId::System(d.from), self.kind_changed(result, d.from)),
                    (EntityId::System(d.to), self.kind_changed(result, d.to)),
                ]);
                self.report_or_drop_one_of(&guilty, ReferenceNotAnEndpoint);
            }
        }
    }

    /// `id`, contenu dans `holder`, doit y être admis. `placed` : le changement l'y a mis.
    fn check_accepted_by(
        &mut self,
        result: &Project,
        id: EntityId,
        placed: bool,
        holder: SystemId,
        accepts: impl Fn(SystemKind) -> bool,
    ) {
        if result.system(holder).is_none_or(|s| accepts(s.kind)) {
            return;
        }
        let guilty = guilty_among([
            (id, placed),
            (EntityId::System(holder), self.kind_changed(result, holder)),
        ]);
        self.report_or_drop_one_of(&guilty, CommandError::KindNotAllowedHere);
    }

    /// Cible présente pour une référence et seulement pour elle, valable, jamais plus bas que la
    /// référence. Une cible absente relève de [`MergeSolver::check_references`].
    fn check_target(&mut self, result: &Project, system: &System) {
        let id = system.id;
        let system_id = EntityId::System(id);
        let retargeted = self.system_changed(result, id, |s| (s.kind, s.target));
        let reference = system.kind == SystemKind::Reference;
        let target = match (reference, system.target) {
            (true, Some(target)) => target,
            (false, None) => return,
            _ => {
                let guilty = guilty_among([(system_id, retargeted)]);
                self.report_or_drop_one_of(&guilty, CommandError::InvalidReference);
                return;
            }
        };
        let Some(target_system) = result.system(target) else {
            return;
        };
        if target == result.root() || target == id || target_system.kind == SystemKind::Reference {
            let guilty = guilty_among([
                (system_id, retargeted),
                (EntityId::System(target), self.kind_changed(result, target)),
            ]);
            self.report_or_drop_one_of(&guilty, CommandError::InvalidReference);
            return;
        }
        let (Some(place), Some(target_place)) = (system.parent, target_system.parent) else {
            return;
        };
        let Some(target_place_path) = Self::path_to_root(result, target_place) else {
            return;
        };
        if target_place_path.contains(&place) {
            let replaced = self.system_changed(result, id, |s| (s.parent, s.kind, s.target));
            let mut guilty = guilty_among([(system_id, replaced)]);
            let mut path = vec![target];
            path.extend(target_place_path);
            guilty.extend(self.moved_systems_among(result, &path));
            self.report_or_drop_one_of(&guilty, CommandError::ReferenceAboveTarget);
        }
    }

    /// Chaque côté peut être correct et leur réunion former une boucle.
    fn check_implementations(&mut self, result: &Project) {
        let changed: Vec<_> = (self.changes.keys())
            .filter_map(|id| match id {
                EntityId::Class(id) if self.changes_implementations(result, *id) => Some(*id),
                _ => None,
            })
            .collect();
        for class in changed {
            let Some(classes) = result.implementation_loop(class) else {
                continue;
            };
            let mut guilty: Vec<_> = (classes.into_iter())
                .filter(|id| self.changes_implementations(result, *id))
                .map(EntityId::Class)
                .collect();
            guilty.sort_unstable();
            self.report_or_drop_one_of(&guilty, CommandError::SelfImplementation);
        }
    }

    fn changes_implementations(&self, result: &Project, class: ClassId) -> bool {
        let implements = |project: &Project| project.class(class).map(|c| c.implements.clone());
        self.has_active_change(EntityId::Class(class))
            && implements(result) != implements(self.target)
    }

    // --- Résultat ---

    fn merge_duplicate_dependencies(&self, result: &mut Project) {
        for (extra, kept) in &self.duplicates {
            let extra = result.dependency(*extra).cloned();
            let kept = result.dependency(*kept).cloned();
            if let (Some(extra), Some(mut kept)) = (extra, kept) {
                result.apply_change(&Change::deleted(extra.clone()));
                let before = kept.clone();
                if kept.description.trim().is_empty() {
                    kept.description = extra.description;
                }
                let known = kept.linked.clone();
                let more = extra.linked.into_iter().filter(|id| !known.contains(id));
                kept.linked.extend(more);
                if kept != before {
                    result.apply_change(&Change::created(kept));
                }
            }
        }
    }

    /// Ce qui mène du projet au résultat.
    fn changes_leading_to(&self, result: &Project) -> ChangeSet {
        let mut touched: BTreeSet<_> = self.changes.keys().copied().collect();
        touched.extend(&self.cascade_deleted);
        touched.extend(self.detached_types.keys());
        let kept = self.duplicates.values();
        touched.extend(kept.map(|id| EntityId::Dependency(*id)));
        let gone: Vec<_> = (touched.iter().copied())
            .filter(|id| !result.contains(*id))
            .collect();
        for id in gone {
            touched.extend(self.target.linked_by(id).map(EntityId::Dependency));
        }
        let changes = touched
            .into_iter()
            .map(|id| Change {
                before: self.target.entity(id),
                after: result.entity(id),
            })
            .filter(|c| c.before != c.after)
            .collect();
        let depth = |id| result.ancestors_or_self(id).count();
        ChangeSet(in_applicable_order(changes, depth, true))
    }
}

//! Calcul de la fusion : on construit le résultat, on relève ce qui n'y tient pas, on écarte ou on
//! signale, et on recommence jusqu'à ce que plus rien ne bouge. Chaque tour écarte au moins un
//! changement, et le projet d'origine est valide : le calcul se termine sur un projet valide.

use super::fields::{combine, same_but_layout};
use super::{Conflict, ConflictKind, Resolution, Resolutions};
use crate::change::arrange;
use crate::*;
use std::collections::{BTreeMap, BTreeSet};

type Changes = BTreeMap<EntityId, Change>;

pub(super) fn run(
    target: &Project,
    changes: &ChangeSet,
    resolutions: &Resolutions,
) -> Result<ChangeSet, Vec<Conflict>> {
    let net = changes.net().0.into_iter();
    let changes: Changes = net.filter_map(|c| Some((c.entity_id()?, c))).collect();
    let resolutions = with_parents(target, &changes, resolutions);

    // Écarter une entité peut en rendre d'autres impossibles. Ces suites-là s'écartent en silence ;
    // pour les reconnaître, on regarde d'abord les conflits qui existent sans rien écarter.
    let mut genuine = None;
    if resolutions.values().any(|r| *r == Resolution::KeepTarget) {
        let mut others = resolutions.clone();
        others.retain(|_, r| *r != Resolution::KeepTarget);
        let mut first = Engine::new(target, &changes, others, None);
        first.settle();
        genuine = Some(first.conflicts.into_keys().collect());
    }
    let mut engine = Engine::new(target, &changes, resolutions, genuine);
    let mut result = engine.settle();
    if engine.conflicts.is_empty() {
        engine.join_duplicates(&mut result);
        return Ok(engine.difference(&result));
    }
    let conflict = |(id, kind)| {
        let change = changes.get(&id);
        Conflict {
            entity: id,
            kind,
            base: change.and_then(|c| c.before.clone()),
            target: target.get(id),
            incoming: change.and_then(|c| c.after.clone()),
        }
    };
    Err(engine.conflicts.into_iter().map(conflict).collect())
}

/// Recréer une entité recrée ses parents disparus, sauf avis contraire explicite.
fn with_parents(target: &Project, changes: &Changes, resolutions: &Resolutions) -> Resolutions {
    let mut out = resolutions.clone();
    let taken = resolutions
        .iter()
        .filter(|(_, r)| **r == Resolution::TakeIncoming);
    let mut pending: Vec<_> = taken.map(|(id, _)| *id).collect();
    while let Some(id) = pending.pop() {
        let incoming = changes.get(&id).and_then(|c| c.after.as_ref());
        let Some(incoming) = incoming.filter(|_| target.get(id).is_none()) else {
            continue;
        };
        for parent in owners(incoming) {
            if target.get(parent).is_none() && !out.contains_key(&parent) {
                out.insert(parent, Resolution::TakeIncoming);
                pending.push(parent);
            }
        }
    }
    out
}

/// Ce sans quoi l'entité ne peut pas exister. Un type n'en fait pas partie ; la cible d'une
/// référence, si.
fn owners(entity: &Entity) -> Vec<EntityId> {
    match entity {
        Entity::System(e) => e
            .parent
            .into_iter()
            .chain(e.target)
            .map(EntityId::System)
            .collect(),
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

fn class_name(entity: Option<&Entity>) -> Option<&String> {
    match entity {
        Some(Entity::Class(class)) => Some(&class.name),
        _ => None,
    }
}

struct Engine<'a> {
    target: &'a Project,
    changes: &'a Changes,
    resolutions: Resolutions,
    /// Conflits qui ne doivent rien aux `KeepTarget` ; `None` si personne n'a rien écarté.
    genuine: Option<BTreeSet<EntityId>>,
    /// Changements écartés : l'entité reste telle que dans le projet.
    dropped: BTreeSet<EntityId>,
    /// Entités emportées par une suppression que l'utilisateur a confirmée.
    cascaded: BTreeSet<EntityId>,
    /// Types qui visaient des classes dont la suppression a été confirmée : classe → nom.
    freed: BTreeMap<EntityId, BTreeMap<ClassId, String>>,
    /// Dépendance créée en double → celle du projet, qui la remplace.
    duplicates: BTreeMap<DependencyId, DependencyId>,
    conflicts: BTreeMap<EntityId, ConflictKind>,
    progressed: bool,
}

impl<'a> Engine<'a> {
    fn new(
        target: &'a Project,
        changes: &'a Changes,
        resolutions: Resolutions,
        genuine: Option<BTreeSet<EntityId>>,
    ) -> Self {
        Self {
            target,
            changes,
            resolutions,
            genuine,
            dropped: BTreeSet::new(),
            cascaded: BTreeSet::new(),
            freed: BTreeMap::new(),
            duplicates: BTreeMap::new(),
            conflicts: BTreeMap::new(),
            progressed: false,
        }
    }

    fn settle(&mut self) -> Project {
        loop {
            self.progressed = false;
            self.conflicts.clear();
            self.duplicates.clear();
            let result = self.build();
            self.check_references(&result);
            self.check_hierarchy(&result);
            self.check_dependencies(&result);
            self.check_metadata(&result);
            self.check_kinds(&result);
            if !self.progressed {
                return result;
            }
        }
    }

    fn resolution(&self, id: EntityId) -> Option<Resolution> {
        self.resolutions.get(&id).copied()
    }

    fn takes(&self, id: EntityId) -> bool {
        self.resolution(id) == Some(Resolution::TakeIncoming)
    }

    fn in_play(&self, id: EntityId) -> bool {
        self.changes.contains_key(&id) && !self.dropped.contains(&id)
    }

    fn drop_change(&mut self, id: EntityId) {
        if self.in_play(id) {
            self.dropped.insert(id);
            self.progressed = true;
        }
    }

    /// Signale l'entité, ou l'écarte si l'utilisateur l'a demandé ou si c'est la suite d'un refus.
    fn blame(&mut self, id: EntityId, kind: ConflictKind) {
        let known = self.genuine.as_ref().is_none_or(|g| g.contains(&id));
        if self.resolution(id) == Some(Resolution::KeepTarget) || !known {
            self.drop_change(id);
        } else if self.in_play(id) {
            self.conflicts.entry(id).or_insert(kind);
        }
    }

    /// Met en cause un seul des changements responsables : l'écarter suffit, et ce choix est
    /// stable. Ceux que l'utilisateur a déjà refusés passent d'abord.
    fn blame_one(&mut self, guilty: &[EntityId], error: CommandError) {
        // Un changement déjà écarté n'y est plus pour rien.
        let mut guilty = guilty.to_vec();
        guilty.retain(|id| self.in_play(*id));
        let refused = |id: &&EntityId| self.resolution(**id) == Some(Resolution::KeepTarget);
        let chosen = guilty.iter().find(refused).or(guilty.first());
        if let Some(id) = chosen.copied() {
            self.blame(id, ConflictKind::Invalid(error));
        }
    }

    // --- Suppressions demandées par les changements ---

    fn asks_deletion(&self, id: EntityId) -> bool {
        id != EntityId::System(self.target.root())
            && self.changes.get(&id).is_some_and(|c| c.after.is_none())
    }

    fn target_owners(&self, id: EntityId) -> Vec<EntityId> {
        self.target.get(id).map_or(Vec::new(), |e| owners(&e))
    }

    /// Supprimer un conteneur supprime son contenu : garder l'un garde l'autre, tant que tout ce
    /// dont il a besoin est là.
    fn keeps(&self, id: EntityId) -> bool {
        if self.dropped.contains(&id) {
            return true;
        }
        let mut deleted = self.target_owners(id);
        deleted.retain(|o| self.asks_deletion(*o));
        !deleted.is_empty() && deleted.into_iter().all(|o| self.keeps(o))
    }

    fn deletes(&self, id: EntityId) -> bool {
        self.asks_deletion(id) && self.target.get(id).is_some() && !self.keeps(id)
    }

    /// Suppressions les plus hautes qui emportent `id`, ou lui-même.
    fn deletion_origins(&self, id: EntityId) -> Vec<EntityId> {
        let owners = self.target_owners(id).into_iter();
        let mut out: Vec<_> = owners
            .filter(|o| self.deletes(*o))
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
        let confirmed = origins.iter().any(|o| self.takes(*o));
        if !confirmed {
            for origin in origins {
                self.blame(origin, ConflictKind::DeletedInChanges);
            }
        }
        confirmed
    }

    // --- Construction du résultat ---

    fn build(&mut self) -> Project {
        let mut result = self.target.clone();
        for (id, change) in self.changes {
            let before = self.target.get(*id);
            let after = self.state(*id, change, before.clone());
            result.apply_change(&Change { before, after });
        }
        for id in &self.cascaded {
            if let Some(entity) = result.get(*id) {
                result.apply_change(&Change::deleted(entity));
            }
        }
        for (id, classes) in &self.freed {
            if let Some(mut entity) = result.get(*id) {
                if let Some(spec) = entity.type_spec_mut() {
                    for (class, name) in classes {
                        spec.ty = spec.ty.without_class(*class, name);
                    }
                }
                result.apply_change(&Change::created(entity));
            }
        }
        result
    }

    fn state(&mut self, id: EntityId, change: &Change, current: Option<Entity>) -> Option<Entity> {
        if self.dropped.contains(&id) {
            return current;
        }
        let before = change.before.as_ref();
        let Some(incoming) = &change.after else {
            return self.state_deleted(id, before, current?);
        };
        if let Entity::System(system) = incoming
            && system.parent.is_none() != (system.id == self.target.root())
        {
            self.blame(id, ConflictKind::Invalid(CommandError::RootIsFixed));
            return current;
        }
        let Some(current) = current else {
            return self.state_recreated(id, before, incoming);
        };
        let incoming = self.without_side_effect(before, &current, incoming);
        if before == Some(&current) {
            return Some(incoming);
        }
        let (merged, disputed) = combine(before, &current, &incoming, self.takes(id));
        if !disputed.is_empty() && self.resolution(id).is_none() {
            self.blame(id, ConflictKind::BothChanged(disputed));
        }
        Some(merged)
    }

    fn state_deleted(
        &mut self,
        id: EntityId,
        before: Option<&Entity>,
        current: Entity,
    ) -> Option<Entity> {
        if id == EntityId::System(self.target.root()) {
            self.blame(id, ConflictKind::Invalid(CommandError::RootIsFixed));
            return Some(current);
        }
        if self.keeps(id) {
            return Some(current);
        }
        if !before.is_some_and(|b| same_but_layout(b, &current)) {
            self.confirms_deletion(id);
        }
        None
    }

    /// Absente du projet : création, ou entité que le projet a supprimée.
    fn state_recreated(
        &mut self,
        id: EntityId,
        before: Option<&Entity>,
        incoming: &Entity,
    ) -> Option<Entity> {
        let Some(before) = before.filter(|_| !self.takes(id)) else {
            return Some(incoming.clone());
        };
        let refused = |o: &EntityId| self.dropped.contains(o) && self.target.get(*o).is_none();
        if owners(incoming).iter().any(refused) {
            self.drop_change(id);
        } else if !same_but_layout(before, incoming) {
            self.blame(id, ConflictKind::DeletedInTarget);
        }
        None
    }

    /// Supprimer une classe a rendu externes les types qui la visaient. Cet effet n'a plus lieu
    /// d'être si une classe est gardée ou si le projet a changé ce type entre-temps : le type
    /// d'origine revient, et une classe vraiment disparue sera libérée par
    /// [`Engine::check_references`].
    fn without_side_effect(
        &self,
        before: Option<&Entity>,
        current: &Entity,
        incoming: &Entity,
    ) -> Entity {
        let mut incoming = incoming.clone();
        let Some(old) = before.and_then(Entity::type_spec) else {
            return incoming;
        };
        let deleted: Vec<_> = (old.classes().into_iter())
            .filter_map(|class| {
                let deletion = self.changes.get(&EntityId::Class(class));
                let deletion = deletion.filter(|c| c.after.is_none())?;
                Some((class, class_name(deletion.before.as_ref())?))
            })
            .collect();
        if deleted.is_empty() {
            return incoming;
        }
        let freed = (deleted.iter()).fold(old.ty.clone(), |ty, (class, name)| {
            ty.without_class(*class, name)
        });
        let kept = |class: ClassId| {
            let id = EntityId::Class(class);
            self.target.get(id).is_some() && !self.deletes(id)
        };
        let obsolete = current.type_spec().is_some_and(|s| s.ty != old.ty)
            || deleted.iter().any(|(class, _)| kept(*class));
        if let Some(new) = incoming.type_spec_mut()
            && obsolete
            && new.ty == freed
        {
            new.ty = old.ty.clone();
        }
        incoming
    }

    // --- Contrôles ---

    /// Rien ne doit viser une entité absente.
    fn check_references(&mut self, result: &Project) {
        let mut suspects: BTreeSet<_> = self.changes.keys().copied().collect();
        for id in self.changes.keys().chain(&self.cascaded) {
            if result.get(*id).is_none() {
                suspects.extend(result.owned_by(*id));
                if let EntityId::Class(class) = id {
                    suspects.extend(result.typed_by(*class));
                }
            }
        }
        for id in suspects {
            let Some(entity) = result.get(id) else {
                continue;
            };
            for owner in owners(&entity) {
                if result.get(owner).is_none() && self.loses(id, owner) {
                    self.cascaded.insert(id);
                    self.progressed = true;
                }
            }
            let classes = entity.type_spec().map(TypeSpec::classes);
            for class in classes.unwrap_or_default() {
                let class_id = EntityId::Class(class);
                if result.get(class_id).is_none() && self.loses(id, class_id) {
                    let gone = self.target.get(class_id);
                    let name = class_name(gone.as_ref()).cloned().unwrap_or_default();
                    self.freed.entry(id).or_default().insert(class, name);
                    self.progressed = true;
                }
            }
        }
    }

    /// `id` vise `missing`, absente du résultat. Vrai si c'est voulu, et que `id` doit donc s'y
    /// plier ; sinon l'un des deux est mis en cause.
    fn loses(&mut self, id: EntityId, missing: EntityId) -> bool {
        if self.cascaded.contains(&missing) {
            return true;
        }
        if self.deletes(missing) {
            return self.confirms_deletion(missing);
        }
        let change = self.changes.get(&missing);
        if change.is_none_or(|c| c.after.is_none()) {
            self.blame(id, ConflictKind::Invalid(CommandError::NotFound(missing)));
        } else if self.dropped.contains(&missing) {
            self.drop_change(id);
        } else {
            // La question est posée une fois, sur l'entité disparue : `id` suivra la réponse.
            self.blame(missing, ConflictKind::DeletedInTarget);
        }
        false
    }

    /// Le changement donne à ce système un autre parent que dans le projet.
    fn moves(&self, result: &Project, id: SystemId) -> bool {
        let parent = |p: &Project| p.system(id).map(|s| s.parent);
        self.in_play(EntityId::System(id)) && parent(result) != parent(self.target)
    }

    fn check_hierarchy(&mut self, result: &Project) {
        let systems = self.changes.keys().filter_map(|id| match id {
            EntityId::System(id) => Some(*id),
            _ => None,
        });
        let moved: Vec<_> = systems.filter(|id| self.moves(result, *id)).collect();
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
                let mut guilty = self.moved_among(result, &path[entry..]);
                guilty.sort_unstable();
                self.blame_one(&guilty, CommandError::CyclicHierarchy);
            }
        }
        for system in result.systems() {
            let path = Self::lineage(result, system.id).unwrap_or_default();
            if path.len() > MAX_DEPTH {
                let guilty = self.moved_among(result, &path);
                self.blame_one(&guilty, CommandError::TooDeep);
            }
        }
    }

    fn moved_among(&self, result: &Project, systems: &[SystemId]) -> Vec<EntityId> {
        let moved = systems.iter().filter(|id| self.moves(result, **id));
        moved.map(|id| EntityId::System(*id)).collect()
    }

    /// Du système à la racine. `None` si le chemin est rompu ou boucle, ce qui est déjà signalé.
    fn lineage(result: &Project, id: SystemId) -> Option<Vec<SystemId>> {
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
                self.blame(id, ConflictKind::Invalid(CommandError::SelfDependency));
                continue;
            }
            pairs.entry((d.from, d.to)).or_default().push(d.id);
            let from = Self::lineage(result, d.from);
            let to = Self::lineage(result, d.to);
            let (Some(from), Some(to)) = (from, to) else {
                continue;
            };
            let find = |path: &[SystemId], end| path.iter().position(|id| *id == end);
            let between = match (find(&from, d.to), find(&to, d.from)) {
                (Some(end), _) => &from[..end],
                (_, Some(end)) => &to[..end],
                _ => continue,
            };
            let guilty = match self.reconnects(d) {
                true => vec![id],
                false => self.moved_among(result, between),
            };
            self.blame_one(&guilty, CommandError::DependencyAcrossHierarchy);
        }
        for ids in pairs.into_values().filter(|ids| ids.len() > 1) {
            let (mine, created): (Vec<_>, Vec<_>) = ids
                .into_iter()
                .partition(|id| self.target.dependency(*id).is_some());
            // La même dépendance créée des deux côtés : celle du projet suffit.
            let excess = match mine.first() {
                Some(first) => {
                    let replaced = created.into_iter().map(|id| (id, *first));
                    self.duplicates.extend(replaced);
                    mine
                }
                None => created,
            };
            if excess.len() > 1 {
                let excess = excess.iter().filter_map(|id| result.dependency(*id));
                let guilty: Vec<_> = excess
                    .filter(|d| self.reconnects(d))
                    .map(|d| EntityId::Dependency(d.id))
                    .collect();
                self.blame_one(&guilty, CommandError::DuplicateDependency);
            }
        }
    }

    /// Le changement crée cette dépendance ou change ses extrémités.
    fn reconnects(&self, d: &Dependency) -> bool {
        let old = self.target.dependency(d.id);
        self.in_play(EntityId::Dependency(d.id))
            && old.is_none_or(|old| (old.from, old.to) != (d.from, d.to))
    }

    fn check_metadata(&mut self, result: &Project) {
        for value in result.metadata_values() {
            let Some(field) = result.metadata_field(value.field) else {
                continue;
            };
            let id = EntityId::MetadataValue(value.system, value.field);
            let field_id = EntityId::MetadataField(field.id);
            let old = self.target.metadata_value(value.system, value.field);
            if field.scope == MetadataScope::Own {
                // Une valeur propre ne dépend d'aucun déplacement : seule la portée a pu changer.
                if field.owner != value.system {
                    let changed = self.in_play(id) && old != Some(value);
                    let guilty = if changed {
                        [id, field_id]
                    } else {
                        [field_id, id]
                    };
                    self.blame_one(&guilty, CommandError::MetadataNotApplicable);
                }
            } else if Self::lineage(result, value.system)
                .is_some_and(|path| !path[1..].contains(&field.owner))
            {
                let mut guilty = vec![id];
                if old.is_some() {
                    // Elle s'appliquait dans le projet : c'est un déplacement qui l'en empêche.
                    let mut path = Self::lineage(self.target, value.system).unwrap_or_default();
                    path.truncate(path.iter().position(|s| *s == field.owner).unwrap_or(0));
                    guilty = self.moved_among(result, &path);
                    guilty.push(field_id);
                }
                self.blame_one(&guilty, CommandError::MetadataNotApplicable);
            }
            if !field.kind.accepts(&value.content) {
                let changed = self.in_play(id) && old != Some(value);
                let guilty = if changed { id } else { field_id };
                self.blame_one(&[guilty], CommandError::MetadataTypeMismatch);
            }
        }
    }

    /// Le genre d'un système a changé dans le résultat.
    fn kind_changed(&self, result: &Project, id: SystemId) -> bool {
        let kind = |p: &Project| p.system(id).map(|s| s.kind);
        self.in_play(EntityId::System(id)) && kind(result) != kind(self.target)
    }

    /// Le changement donne à ce système une autre valeur que dans le projet pour `field`.
    fn system_changed<T: PartialEq>(
        &self,
        result: &Project,
        id: SystemId,
        field: impl Fn(&System) -> T,
    ) -> bool {
        let value = |p: &Project| p.system(id).map(&field);
        self.in_play(EntityId::System(id)) && value(result) != value(self.target)
    }

    /// Le changement crée cette entité, absente du projet.
    fn creates(&self, id: EntityId) -> bool {
        self.in_play(id) && self.target.get(id).is_none()
    }

    /// Ce que chaque genre admet, et les règles des références.
    fn check_kinds(&mut self, result: &Project) {
        use CommandError::*;
        let is_reference = |id| {
            result
                .system(id)
                .is_some_and(|s| s.kind == SystemKind::Reference)
        };
        for system in result.systems() {
            let id = system.id;
            let me = EntityId::System(id);
            let Some(parent) = system.parent.and_then(|p| result.system(p)) else {
                if system.kind != SystemKind::Standard && self.kind_changed(result, id) {
                    self.blame(me, ConflictKind::Invalid(RootIsFixed));
                }
                continue;
            };
            if !parent.kind.accepts_child(system.kind) {
                let mut guilty = Vec::new();
                if self.system_changed(result, id, |s| (s.parent, s.kind)) {
                    guilty.push(me);
                }
                if self.kind_changed(result, parent.id) {
                    guilty.push(EntityId::System(parent.id));
                }
                self.blame_one(&guilty, KindNotAllowedHere);
            }
            self.check_target(result, system);
        }
        for class in result.classes() {
            let id = EntityId::Class(class.id);
            let moved = |p: &Project| p.class(class.id).map(|c| c.system);
            let mine = self.in_play(id) && moved(result) != moved(self.target);
            self.check_holder(result, id, mine, class.system, SystemKind::accepts_classes);
        }
        for value in result.all_io_values() {
            let id = EntityId::IoValue(value.id);
            // Une valeur existante peut aussi passer d'entrée à sortie.
            let turned = |old: &IoValue| old.direction != value.direction;
            let mine = self.in_play(id) && self.target.io_value(value.id).is_none_or(turned);
            let admits = |k: SystemKind| k.accepts_io(value.direction);
            self.check_holder(result, id, mine, value.owner, admits);
        }
        for field in result.metadata_fields() {
            let id = EntityId::MetadataField(field.id);
            let mine = self.creates(id);
            let not_reference = |k: SystemKind| k != SystemKind::Reference;
            self.check_holder(result, id, mine, field.owner, not_reference);
        }
        for value in result.metadata_values() {
            if is_reference(value.system) {
                let id = EntityId::MetadataValue(value.system, value.field);
                let old = self.target.metadata_value(value.system, value.field);
                let mut guilty = Vec::new();
                if self.in_play(id) && old != Some(value) {
                    guilty.push(id);
                }
                if self.kind_changed(result, value.system) {
                    guilty.push(EntityId::System(value.system));
                }
                self.blame_one(&guilty, MetadataNotApplicable);
            }
        }
        for d in result.dependencies() {
            let ends = [d.from, d.to];
            if ends.iter().any(|id| is_reference(*id)) {
                let mut guilty = Vec::new();
                if self.reconnects(d) {
                    guilty.push(EntityId::Dependency(d.id));
                }
                let changed = ends.into_iter().filter(|id| self.kind_changed(result, *id));
                guilty.extend(changed.map(EntityId::System));
                self.blame_one(&guilty, ReferenceNotAnEndpoint);
            }
        }
    }

    /// `id`, contenu dans `holder`, doit y être admis. `mine` : le changement l'y a mis.
    fn check_holder(
        &mut self,
        result: &Project,
        id: EntityId,
        mine: bool,
        holder: SystemId,
        admits: impl Fn(SystemKind) -> bool,
    ) {
        let Some(kind) = result.system(holder).map(|s| s.kind) else {
            return;
        };
        if admits(kind) {
            return;
        }
        let mut guilty = Vec::new();
        if mine {
            guilty.push(id);
        }
        if self.kind_changed(result, holder) {
            guilty.push(EntityId::System(holder));
        }
        self.blame_one(&guilty, CommandError::KindNotAllowedHere);
    }

    /// Cible présente pour une référence et seulement pour elle, valable, jamais plus bas que la
    /// référence. Une cible absente relève de [`Engine::check_references`].
    fn check_target(&mut self, result: &Project, system: &System) {
        let id = system.id;
        let me = EntityId::System(id);
        let retargeted = self.system_changed(result, id, |s| (s.kind, s.target));
        let reference = system.kind == SystemKind::Reference;
        let target = match (reference, system.target) {
            (true, Some(target)) => target,
            (false, None) => return,
            _ => {
                let guilty: Vec<_> = retargeted.then_some(me).into_iter().collect();
                self.blame_one(&guilty, CommandError::InvalidReference);
                return;
            }
        };
        let Some(aim) = result.system(target) else {
            return;
        };
        if target == result.root() || target == id || aim.kind == SystemKind::Reference {
            let mut guilty: Vec<_> = retargeted.then_some(me).into_iter().collect();
            if self.kind_changed(result, target) {
                guilty.push(EntityId::System(target));
            }
            self.blame_one(&guilty, CommandError::InvalidReference);
            return;
        }
        let (Some(place), Some(aim_place)) = (system.parent, aim.parent) else {
            return;
        };
        let Some(lineage) = Self::lineage(result, aim_place) else {
            return;
        };
        if lineage.contains(&place) {
            let mut guilty = Vec::new();
            if self.system_changed(result, id, |s| (s.parent, s.kind, s.target)) {
                guilty.push(me);
            }
            let mut path = vec![target];
            path.extend(lineage);
            guilty.extend(self.moved_among(result, &path));
            self.blame_one(&guilty, CommandError::ReferenceAboveTarget);
        }
    }

    // --- Résultat ---

    fn join_duplicates(&self, result: &mut Project) {
        for (extra, kept) in &self.duplicates {
            let extra = result.dependency(*extra).cloned();
            let kept = result.dependency(*kept).cloned();
            if let (Some(extra), Some(mut kept)) = (extra, kept) {
                result.apply_change(&Change::deleted(extra.clone()));
                if kept.description.trim().is_empty() {
                    kept.description = extra.description;
                    result.apply_change(&Change::created(kept));
                }
            }
        }
    }

    /// Ce qui mène du projet au résultat.
    fn difference(&self, result: &Project) -> ChangeSet {
        let mut touched: BTreeSet<_> = self.changes.keys().copied().collect();
        touched.extend(&self.cascaded);
        touched.extend(self.freed.keys());
        let kept = self.duplicates.values();
        touched.extend(kept.map(|id| EntityId::Dependency(*id)));
        let changes = touched
            .into_iter()
            .map(|id| Change {
                before: self.target.get(id),
                after: result.get(id),
            })
            .filter(|c| c.before != c.after)
            .collect();
        let depth = |id| result.ancestors_or_self(id).count();
        ChangeSet(arrange(changes, depth, true))
    }
}

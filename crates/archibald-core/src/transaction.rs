//! Validation et exécution d'une commande.
//!
//! Chaque changement est appliqué dès qu'il est décidé, et jamais au prix d'une référence
//! pendante, même passagère. Le journal est donc applicable tel quel en base, à l'endroit comme à
//! l'envers, et une commande d'un lot voit l'effet des précédentes.

use crate::*;
use std::cmp::Reverse;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashSet};

type Outcome = Result<(), CommandError>;

/// Exécute la commande ; en cas d'erreur, rend le projet tel qu'il était.
pub(crate) fn run(project: &mut Project, command: Command) -> Result<ChangeSet, CommandError> {
    let mut transaction = Transaction {
        project,
        log: ChangeSet::default(),
    };
    let outcome = transaction.execute(command);
    let Transaction { project, log } = transaction;
    match outcome {
        Ok(()) if changes_nothing(&log) => Ok(ChangeSet::default()),
        Ok(()) => Ok(log),
        Err(error) => {
            project.apply(&log.inverse());
            Err(error)
        }
    }
}

/// Vrai si chaque entité finit comme elle a commencé (aller-retour dans un lot).
fn changes_nothing(log: &ChangeSet) -> bool {
    let mut net = BTreeMap::new();
    for change in &log.0 {
        net.entry(change.entity_id())
            .or_insert((&change.before, &change.after))
            .1 = &change.after;
    }
    net.values().all(|(before, after)| before == after)
}

struct Transaction<'a> {
    project: &'a mut Project,
    log: ChangeSet,
}

impl Transaction<'_> {
    fn push(&mut self, change: Change) {
        self.project.apply_change(&change);
        self.log.0.push(change);
    }

    /// Crée ou remplace ; sans effet si l'entité est déjà ainsi.
    fn put(&mut self, mut entity: Entity) {
        match &mut entity {
            Entity::System(e) => {
                e.position = e.position.sanitized();
                e.clear_foreign_fields();
            }
            Entity::Class(e) => e.position = e.position.sanitized(),
            _ => {}
        }
        match self.project.get(entity.id()) {
            None => self.push(Change::created(entity)),
            Some(before) if before != entity => self.push(Change::updated(before, entity)),
            Some(_) => {}
        }
    }

    fn remove(&mut self, id: EntityId) {
        if let Some(entity) = self.project.get(id) {
            self.push(Change::deleted(entity));
        }
    }

    fn execute(&mut self, command: Command) -> Outcome {
        match command {
            Command::Create(entity) => self.create(entity),
            Command::Update(entity) => self.update(entity),
            Command::Delete(ids) => self.delete(ids),
            Command::MoveNodes(nodes) => nodes
                .into_iter()
                .try_for_each(|(node, position)| self.move_node(node, position)),
            Command::SetMetadata {
                system,
                field,
                content,
            } => self.set_metadata(system, field, content),
            Command::Batch(commands) => commands.into_iter().try_for_each(|c| self.execute(c)),
        }
    }

    // --- Création et modification ---

    fn create(&mut self, entity: Entity) -> Outcome {
        if matches!(&entity, Entity::System(s) if s.parent.is_none()) {
            return Err(CommandError::RootIsFixed);
        }
        if self.project.get(entity.id()).is_some() {
            return Err(CommandError::AlreadyExists(entity.id()));
        }
        self.check(&entity)?;
        if let Entity::System(System {
            parent: Some(parent),
            ..
        }) = &entity
            && self.project.ancestors_or_self(*parent).count() >= MAX_DEPTH
        {
            return Err(CommandError::TooDeep);
        }
        let id = entity.id();
        self.put(entity);
        if let EntityId::System(system) = id {
            self.check_placements(&[system])?;
        }
        self.satisfy_type_of(id);
        Ok(())
    }

    fn update(&mut self, entity: Entity) -> Outcome {
        let id = entity.id();
        let before = self.project.get(id).ok_or(CommandError::NotFound(id))?;
        if before == entity {
            return Ok(());
        }
        check_owner(&before, &entity)?;
        let entity = match (&before, entity) {
            (Entity::System(old), Entity::System(mut new)) => {
                // Quitter le genre référence oublie la cible : elle ne s'applique plus.
                if old.kind != new.kind && new.kind != SystemKind::Reference {
                    new.target = None;
                }
                Entity::System(new)
            }
            (_, entity) => entity,
        };
        self.check(&entity)?;
        match (&before, &entity) {
            (Entity::System(old), Entity::System(new)) => self.update_system(old, new.clone()),
            (Entity::Class(old), Entity::Class(new)) if old.system != new.system => {
                self.move_class(new.clone());
                Ok(())
            }
            (Entity::MetadataField(_), Entity::MetadataField(field)) => {
                // Les valeurs partent avant les options qu'elles désignent.
                let values = self.project.values_of_field(field.id);
                let stale: Vec<_> = values
                    .filter(|v| {
                        !field.kind.accepts(&v.content)
                            || !self.project.field_applies(field, v.system)
                    })
                    .map(|v| EntityId::MetadataValue(v.system, v.field))
                    .collect();
                stale.into_iter().for_each(|id| self.remove(id));
                self.put(entity);
                Ok(())
            }
            _ => {
                // Un simple renommage ne ressuscite pas une dépendance retirée exprès.
                let classes = |e: &Entity| e.type_spec().map(TypeSpec::classes);
                let retyped = classes(&before) != classes(&entity);
                self.put(entity);
                if retyped {
                    self.satisfy_type_of(id);
                }
                Ok(())
            }
        }
    }

    /// Règles communes à la création et à la modification.
    fn check(&self, entity: &Entity) -> Outcome {
        match entity {
            Entity::System(e) => self.check_system(e),
            Entity::MetadataField(e) => {
                self.require(EntityId::System(e.owner))?;
                if self.kind_of(e.owner) == Some(SystemKind::Reference) {
                    return Err(CommandError::KindNotAllowedHere);
                }
                self.check_options(e)
            }
            Entity::MetadataValue(e) => {
                let field = self.applicable_field(e.system, e.field)?;
                match field.kind.accepts(&e.content) {
                    true => Ok(()),
                    false => Err(CommandError::MetadataTypeMismatch),
                }
            }
            Entity::Dependency(e) => self.check_dependency(e),
            Entity::Class(e) => {
                self.require(EntityId::System(e.system))?;
                self.require_kind(e.system, SystemKind::accepts_classes)
            }
            Entity::Attribute(e) => self.require(EntityId::Class(e.class)),
            Entity::Method(e) => self.require(EntityId::Class(e.class)),
            Entity::Parameter(e) => self.require(EntityId::Method(e.method)),
            Entity::ReturnValue(e) => self.require(EntityId::Method(e.method)),
            Entity::IoValue(e) => {
                self.require(EntityId::System(e.owner))?;
                self.require_kind(e.owner, |k| k.accepts_io(e.direction))
            }
        }?;
        let Some(spec) = entity.type_spec() else {
            return Ok(());
        };
        if spec.ty.depth() > MAX_TYPE_DEPTH {
            return Err(CommandError::TypeTooDeep);
        }
        spec.classes()
            .into_iter()
            .try_for_each(|class| self.require(EntityId::Class(class)))
    }

    fn kind_of(&self, system: SystemId) -> Option<SystemKind> {
        self.project.system(system).map(|s| s.kind)
    }

    /// Le genre de `system` doit admettre ce qu'on y met.
    fn require_kind(&self, system: SystemId, admits: impl Fn(SystemKind) -> bool) -> Outcome {
        match self.kind_of(system).is_some_and(admits) {
            true => Ok(()),
            false => Err(CommandError::KindNotAllowedHere),
        }
    }

    /// Parent, genre, contenu et cible d'un système créé ou modifié. La place d'une référence par
    /// rapport à sa cible se contrôle une fois en place ([`Transaction::check_placements`]).
    fn check_system(&self, system: &System) -> Outcome {
        let project = &*self.project;
        match system.parent {
            Some(parent) => {
                self.require(EntityId::System(parent))?;
                self.require_kind(parent, |k| k.accepts_child(system.kind))?;
            }
            // La racine reste un système classique.
            None if system.kind != SystemKind::Standard => return Err(CommandError::RootIsFixed),
            None => {}
        }
        let children = project.child_systems(system.id);
        if children
            .map(|c| c.kind)
            .any(|k| !system.kind.accepts_child(k))
            || !system.kind.accepts_classes() && project.classes_of(system.id).next().is_some()
        {
            return Err(CommandError::KindNotAllowedHere);
        }
        match (system.kind, system.target) {
            (SystemKind::Reference, Some(target)) => {
                self.require(EntityId::System(target))?;
                // Une cible ne mène nulle part plus loin : un système visé ne devient pas
                // lui-même une référence.
                let invalid = target == project.root()
                    || self.kind_of(target) == Some(SystemKind::Reference)
                    || target == system.id
                    || !project.references_to(system.id).is_empty();
                match invalid {
                    true => Err(CommandError::InvalidReference),
                    false => Ok(()),
                }
            }
            (SystemKind::Reference, None) | (_, Some(_)) => Err(CommandError::InvalidReference),
            (_, None) => Ok(()),
        }
    }

    /// Une référence n'est jamais plus haut que sa cible : son parent n'est ni le parent de la
    /// cible ni l'un de ses ancêtres. À contrôler pour ces systèmes une fois en place, comme pour
    /// toute référence qui les vise.
    fn check_placements(&self, systems: &[SystemId]) -> Outcome {
        let project = &*self.project;
        let above = |reference: SystemId| {
            let Some(r) = project.system(reference) else {
                return false;
            };
            let target = r.target.and_then(|t| project.system(t));
            match (r.parent, target.and_then(|t| t.parent)) {
                (Some(place), Some(target_place)) => {
                    project.is_ancestor_or_self(place, target_place)
                }
                _ => false,
            }
        };
        for id in systems {
            let own = (self.kind_of(*id) == Some(SystemKind::Reference)).then_some(*id);
            let pointing = project.references_to(*id).into_iter();
            if own.into_iter().chain(pointing).any(above) {
                return Err(CommandError::ReferenceAboveTarget);
            }
        }
        Ok(())
    }

    fn require(&self, id: EntityId) -> Outcome {
        match self.project.get(id) {
            Some(_) => Ok(()),
            None => Err(CommandError::NotFound(id)),
        }
    }

    /// Une option n'a qu'une ligne en base : elle n'appartient qu'à un champ, une seule fois.
    fn check_options(&self, field: &MetadataField) -> Outcome {
        let MetadataKind::Enumeration(options) = &field.kind else {
            return Ok(());
        };
        let mut seen = HashSet::new();
        if !options.iter().all(|o| seen.insert(o.id)) {
            let id = EntityId::MetadataField(field.id);
            return Err(CommandError::AlreadyExists(id));
        }
        let taken = self.project.metadata_fields().find(|other| {
            matches!(&other.kind, MetadataKind::Enumeration(options)
                if other.id != field.id && options.iter().any(|o| seen.contains(&o.id)))
        });
        taken.map_or(Ok(()), |other| {
            Err(CommandError::AlreadyExists(EntityId::MetadataField(
                other.id,
            )))
        })
    }

    fn check_dependency(&self, dependency: &Dependency) -> Outcome {
        let (from, to) = (dependency.from, dependency.to);
        self.require(EntityId::System(from))?;
        self.require(EntityId::System(to))?;
        let project = &self.project;
        let reference = |id| self.kind_of(id) == Some(SystemKind::Reference);
        if reference(from) || reference(to) {
            Err(CommandError::ReferenceNotAnEndpoint)
        } else if from == to {
            Err(CommandError::SelfDependency)
        } else if project.is_ancestor_or_self(from, to) || project.is_ancestor_or_self(to, from) {
            Err(CommandError::DependencyAcrossHierarchy)
        } else if project.has_other_dependency(dependency) {
            Err(CommandError::DuplicateDependency)
        } else {
            Ok(())
        }
    }

    /// Change le genre, la cible ou la place d'un système, et efface dans la même étape ce que
    /// son nouveau genre n'admet plus.
    fn update_system(&mut self, old: &System, new: System) -> Outcome {
        let id = new.id;
        if old.kind != new.kind {
            let project = &*self.project;
            // Les valeurs avant les champs qu'elles renseignent.
            let mut stale = Vec::new();
            let mut fields = Vec::new();
            for direction in [IoDirection::Input, IoDirection::Output] {
                if !new.kind.accepts_io(direction) {
                    let values = project.io_values(id, direction);
                    stale.extend(values.into_iter().map(|v| EntityId::IoValue(v.id)));
                }
            }
            if new.kind == SystemKind::Reference {
                let links = project.dependencies_touching(id);
                stale.extend(links.map(|d| EntityId::Dependency(d.id)));
                let values = project.values_of_system(id);
                stale.extend(values.map(|v| EntityId::MetadataValue(v.system, v.field)));
                for scope in [MetadataScope::Descendants, MetadataScope::Own] {
                    for field in project.fields_of(id, scope) {
                        let values = project.values_of_field(field.id);
                        stale.extend(values.map(|v| EntityId::MetadataValue(v.system, v.field)));
                        fields.push(EntityId::MetadataField(field.id));
                    }
                }
            }
            stale
                .into_iter()
                .chain(fields)
                .for_each(|id| self.remove(id));
        }
        match old.parent != new.parent {
            true => {
                self.move_system(new)?;
                let subtree = self.project.subtree(id);
                self.check_placements(&subtree)
            }
            false => {
                self.put(new.into());
                self.check_placements(&[id])
            }
        }
    }

    // --- Déplacement ---

    fn move_node(&mut self, node: NodeId, position: Position) -> Outcome {
        if node == NodeId::System(self.project.root()) {
            return Err(CommandError::RootIsFixed);
        }
        let mut entity = self
            .project
            .get(node.into())
            .ok_or(CommandError::NotFound(node.into()))?;
        match &mut entity {
            Entity::System(e) => e.position = position,
            Entity::Class(e) => e.position = position,
            _ => {}
        }
        self.put(entity);
        Ok(())
    }

    fn move_system(&mut self, system: System) -> Outcome {
        let project = &*self.project;
        let subtree = project.subtree(system.id);
        let moved: HashSet<_> = subtree.iter().copied().collect();
        // Aucun nouvel ancêtre n'est dans le sous-arbre, une fois le cycle écarté.
        let ancestors: HashSet<_> = system
            .parent
            .into_iter()
            .flat_map(|p| project.ancestors_or_self(p))
            .map(|s| s.id)
            .collect();
        if ancestors.contains(&system.id) {
            return Err(CommandError::CyclicHierarchy);
        }
        // Le dernier du parcours est parmi les plus profonds.
        let deepest = subtree.last().copied().unwrap_or(system.id);
        let levels = project
            .ancestors_or_self(deepest)
            .take_while(|s| s.id != system.id)
            .count();
        if ancestors.len() + levels + 1 > MAX_DEPTH {
            return Err(CommandError::TooDeep);
        }

        // Nettoyer avant de déplacer : aucun état intermédiaire n'enfreint les règles.
        let mut stale = Vec::new();
        for id in &subtree {
            let links = project.dependencies_touching(*id);
            stale.extend(
                links
                    .filter(|d| ancestors.contains(&d.from) || ancestors.contains(&d.to))
                    .map(|d| EntityId::Dependency(d.id)),
            );
            for value in project.values_of_system(*id) {
                let owner = project.metadata_field(value.field).map(|f| f.owner);
                if owner.is_none_or(|o| !moved.contains(&o) && !ancestors.contains(&o)) {
                    stale.push(EntityId::MetadataValue(value.system, value.field));
                }
            }
        }
        // À l'intérieur du sous-arbre, le déplacement ne change rien.
        let classes = subtree.iter().flat_map(|s| project.classes_of(*s));
        let inputs = subtree.iter().flat_map(|s| io_references_of(project, *s));
        let crossing: Vec<_> = classes
            .flat_map(|c| references_of(project, c.id))
            .chain(inputs)
            .filter(|(from, to)| moved.contains(from) != moved.contains(to))
            .collect();

        stale.into_iter().for_each(|id| self.remove(id));
        self.put(system.into());
        self.satisfy(crossing);
        Ok(())
    }

    fn move_class(&mut self, class: Class) {
        let id = class.id;
        self.put(class.into());
        self.satisfy(references_of(self.project, id));
    }

    // --- Dépendances automatiques ---

    fn satisfy_type_of(&mut self, id: EntityId) {
        let project = &*self.project;
        let (Some(user), Some(entity)) = (project.type_user(id), project.get(id)) else {
            return;
        };
        let classes = entity
            .type_spec()
            .map(TypeSpec::classes)
            .unwrap_or_default();
        let targets = classes.into_iter().filter_map(|c| project.class(c));
        let pairs: Vec<_> = targets.map(|t| (user, t.system)).collect();
        self.satisfy(pairs);
    }

    /// Crée les dépendances qui manquent à ces couples (système utilisateur, système du type).
    fn satisfy(&mut self, references: impl IntoIterator<Item = (SystemId, SystemId)>) {
        let mut seen = HashSet::new();
        for (from, to) in references {
            if seen.insert((from, to)) && !self.project.dependency_satisfied(from, to) {
                self.put(Entity::Dependency(Dependency {
                    id: DependencyId::new(),
                    from,
                    to,
                    description: String::new(),
                }));
            }
        }
    }

    // --- Métadonnées ---

    fn applicable_field(
        &self,
        system: SystemId,
        field: MetadataFieldId,
    ) -> Result<&MetadataField, CommandError> {
        self.require(EntityId::System(system))?;
        let id = EntityId::MetadataField(field);
        let field = self
            .project
            .metadata_field(field)
            .ok_or(CommandError::NotFound(id))?;
        if !self.project.field_applies(field, system) {
            return Err(CommandError::MetadataNotApplicable);
        }
        Ok(field)
    }

    fn set_metadata(
        &mut self,
        system: SystemId,
        field: MetadataFieldId,
        content: Option<MetadataContent>,
    ) -> Outcome {
        self.applicable_field(system, field)?;
        let blank =
            |c: &MetadataContent| matches!(c, MetadataContent::Text(t) if t.trim().is_empty());
        match content.filter(|c| !blank(c)) {
            Some(content) => {
                let value = Entity::MetadataValue(MetadataValue {
                    system,
                    field,
                    content,
                });
                self.check(&value)?;
                self.put(value);
            }
            None => self.remove(EntityId::MetadataValue(system, field)),
        }
        Ok(())
    }

    // --- Suppression ---

    fn delete(&mut self, ids: Vec<EntityId>) -> Outcome {
        for id in &ids {
            if *id == EntityId::System(self.project.root()) {
                return Err(CommandError::RootIsFixed);
            }
            self.require(*id)?;
        }
        let project = &*self.project;
        let mut doomed = HashSet::new();
        let mut pending = ids;
        while let Some(id) = pending.pop() {
            if doomed.insert(id) {
                pending.extend(project.owned_by(id));
            }
        }
        let mut order: Vec<_> = doomed.iter().copied().collect();
        order.sort_by_cached_key(|id| (deletion_rank(project, *id), *id));

        // Les types qui survivent lâchent leurs classes avant qu'elles ne disparaissent.
        let mut freed: BTreeMap<EntityId, Entity> = BTreeMap::new();
        for id in &order {
            let EntityId::Class(class) = *id else {
                continue;
            };
            let name = project.class(class).map_or("", |c| &c.name);
            let survivors = project.typed_by(class).filter(|id| !doomed.contains(id));
            for survivor in survivors {
                let entity = match freed.entry(survivor) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => match project.get(survivor) {
                        Some(entity) => entry.insert(entity),
                        None => continue,
                    },
                };
                if let Some(spec) = entity.type_spec_mut() {
                    spec.ty = spec.ty.without_class(class, name);
                }
            }
        }
        freed.into_values().for_each(|entity| self.put(entity));
        order.into_iter().for_each(|id| self.remove(id));
        Ok(())
    }
}

/// Seuls `System::parent` et `Class::system` peuvent changer, et pas pour la racine. Le
/// propriétaire d'une valeur ou d'un retour fait partie de son identifiant.
fn check_owner(before: &Entity, after: &Entity) -> Outcome {
    let same = match (before, after) {
        (Entity::System(a), Entity::System(b)) => {
            return match a.parent.is_some() == b.parent.is_some() {
                true => Ok(()),
                false => Err(CommandError::RootIsFixed),
            };
        }
        (Entity::MetadataField(a), Entity::MetadataField(b)) => a.owner == b.owner,
        (Entity::Attribute(a), Entity::Attribute(b)) => a.class == b.class,
        (Entity::Method(a), Entity::Method(b)) => a.class == b.class,
        (Entity::Parameter(a), Entity::Parameter(b)) => a.method == b.method,
        (Entity::IoValue(a), Entity::IoValue(b)) => a.owner == b.owner,
        _ => true,
    };
    match same {
        true => Ok(()),
        false => Err(CommandError::OwnerIsFixed),
    }
}

/// Références entrantes et sortantes d'une classe : (système utilisateur, système du type).
fn references_of(project: &Project, class: ClassId) -> Vec<(SystemId, SystemId)> {
    let system = |id| project.class(id).map(|c| c.system);
    let Some(home) = system(class) else {
        return Vec::new();
    };
    let outgoing = project.types_used_by(class).into_iter();
    let outgoing = outgoing.filter_map(|target| Some((home, system(target)?)));
    let incoming = project.typed_by(class);
    let incoming = incoming.filter_map(|id| Some((project.type_user(id)?, home)));
    outgoing.chain(incoming).collect()
}

/// Types visés par les entrées et sorties de `system` : (lui, système du type).
fn io_references_of(project: &Project, system: SystemId) -> Vec<(SystemId, SystemId)> {
    let values = project
        .io_value_ids(system)
        .filter_map(|id| project.io_value(id));
    let classes = values.flat_map(|v| v.spec.classes());
    let targets = classes.filter_map(|c| project.class(c).map(|c| c.system));
    targets.map(|to| (system, to)).collect()
}

/// Les enfants d'abord ; parmi les systèmes, les plus profonds d'abord.
fn deletion_rank(project: &Project, id: EntityId) -> (u8, Reverse<usize>) {
    let rank = match id {
        EntityId::MetadataValue(..)
        | EntityId::Dependency(_)
        | EntityId::Attribute(_)
        | EntityId::Parameter(_)
        | EntityId::ReturnValue(_)
        | EntityId::IoValue(_) => 0,
        EntityId::Method(_) => 1,
        EntityId::Class(_) => 2,
        EntityId::MetadataField(_) => 3,
        // Une référence part avant sa cible, qu'elle soit plus haut ou plus bas qu'elle.
        EntityId::System(id) if project.resolve(id) != id => 4,
        EntityId::System(_) => 5,
    };
    let depth = match id {
        EntityId::System(id) => project.ancestors_or_self(id).count(),
        _ => 0,
    };
    (rank, Reverse(depth))
}

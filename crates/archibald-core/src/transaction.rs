//! Validation et exécution d'une commande.
//!
//! Chaque changement est appliqué dès qu'il est décidé, et jamais au prix d'une référence
//! pendante, même passagère. Le journal est donc applicable tel quel en base, à l'endroit comme à
//! l'envers, et une commande d'un lot voit l'effet des précédentes.

use crate::implementations::implementation_depths;
use crate::*;
use std::cmp::Reverse;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashSet};

type Outcome = Result<(), CommandError>;

/// Exécute la commande ; en cas d'erreur, rend le projet tel qu'il était.
pub(crate) fn execute_command(
    project: &mut Project,
    command: Command,
) -> Result<ChangeSet, CommandError> {
    let mut execution = CommandExecution {
        project,
        applied: ChangeSet::default(),
    };
    let outcome = execution.execute(command);
    let CommandExecution { project, applied } = execution;
    match outcome {
        Ok(()) if applied.changes_nothing() => Ok(ChangeSet::default()),
        Ok(()) => Ok(applied),
        Err(error) => {
            project.apply(&applied.inverse());
            Err(error)
        }
    }
}

fn ensure(condition: bool, error: CommandError) -> Outcome {
    if condition { Ok(()) } else { Err(error) }
}

/// Commande en cours : ce qu'elle a déjà changé, pour tout défaire si la suite est refusée.
struct CommandExecution<'a> {
    project: &'a mut Project,
    applied: ChangeSet,
}

impl CommandExecution<'_> {
    fn apply_and_record(&mut self, change: Change) {
        self.project.apply_change(&change);
        self.applied.0.push(change);
    }

    /// Crée ou remplace ; sans effet si l'entité est déjà ainsi.
    fn create_or_replace(&mut self, mut entity: Entity) {
        if let Some(position) = entity.position_mut() {
            *position = position.sanitized();
        }
        match &mut entity {
            Entity::System(system) => system.clear_fields_of_other_kinds(),
            Entity::Class(class) => {
                class.implements.retain(|ty| *ty != TypeRef::Unspecified);
                remove_duplicates(&mut class.implements);
            }
            Entity::Dependency(dependency) => remove_duplicates(&mut dependency.linked),
            _ => {}
        }
        match self.project.entity(entity.id()) {
            None => self.apply_and_record(Change::created(entity)),
            Some(before) if before != entity => {
                self.apply_and_record(Change::updated(before, entity))
            }
            Some(_) => {}
        }
    }

    fn remove(&mut self, id: EntityId) {
        if let Some(entity) = self.project.entity(id) {
            self.apply_and_record(Change::deleted(entity));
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
        if self.project.entity(entity.id()).is_some() {
            return Err(CommandError::AlreadyExists(entity.id()));
        }
        self.check_entity(&entity)?;
        if let Entity::System(System {
            parent: Some(parent),
            ..
        }) = &entity
            && self.project.ancestors_or_self(*parent).count() >= MAX_DEPTH
        {
            return Err(CommandError::TooDeep);
        }
        let id = entity.id();
        self.create_or_replace(entity);
        if let EntityId::System(system) = id {
            self.check_reference_placements(&[system])?;
        }
        self.check_implementations(id)?;
        self.add_dependencies_for_type_of(id);
        Ok(())
    }

    /// À contrôler une fois l'entité en place.
    fn check_implementations(&self, id: EntityId) -> Outcome {
        match id {
            EntityId::Class(class) => {
                let is_loop = self.project.implementation_loop(class).is_some();
                ensure(!is_loop, CommandError::SelfImplementation)
            }
            _ => Ok(()),
        }
    }

    fn update(&mut self, entity: Entity) -> Outcome {
        let id = entity.id();
        let before = self.project.entity(id).ok_or(CommandError::NotFound(id))?;
        if before == entity {
            return Ok(());
        }
        check_owner_unchanged(&before, &entity)?;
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
        self.check_entity(&entity)?;
        match (&before, &entity) {
            (Entity::System(old), Entity::System(new)) => self.update_system(old, new.clone()),
            (Entity::Class(old), Entity::Class(new)) if old.system != new.system => {
                self.move_class(new.clone());
                self.check_implementations(id)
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
                self.create_or_replace(entity);
                Ok(())
            }
            _ => {
                // Un simple renommage ne ressuscite pas une dépendance retirée exprès.
                let retyped = before.typed_classes() != entity.typed_classes();
                self.create_or_replace(entity);
                if retyped {
                    self.check_implementations(id)?;
                    self.add_dependencies_for_type_of(id);
                }
                Ok(())
            }
        }
    }

    /// Règles communes à la création et à la modification.
    fn check_entity(&self, entity: &Entity) -> Outcome {
        match entity {
            Entity::System(e) => self.check_system(e),
            Entity::MetadataField(e) => {
                self.require_existing(EntityId::System(e.owner))?;
                let accepts_fields = !self.project.is_reference(e.owner);
                ensure(accepts_fields, CommandError::KindNotAllowedHere)?;
                self.check_options_are_unique(e)
            }
            Entity::MetadataValue(e) => {
                let field = self.require_applicable_field(e.system, e.field)?;
                let accepted = field.kind.accepts(&e.content);
                ensure(accepted, CommandError::MetadataTypeMismatch)
            }
            Entity::Dependency(e) => self.check_dependency(e),
            Entity::Class(e) => {
                self.require_existing(EntityId::System(e.system))?;
                self.require_kind_accepting(e.system, SystemKind::accepts_classes)
            }
            Entity::Attribute(_)
            | Entity::Method(_)
            | Entity::Parameter(_)
            | Entity::ReturnValue(_) => (entity.required_entities().into_iter())
                .try_for_each(|owner| self.require_existing(owner)),
            Entity::IoValue(e) => {
                self.require_existing(EntityId::System(e.owner))?;
                self.require_kind_accepting(e.owner, |k| k.accepts_io(e.direction))
            }
        }?;
        let shallow = |ty: &TypeRef| ty.depth() <= MAX_TYPE_DEPTH;
        ensure(
            entity.types().iter().all(shallow),
            CommandError::TypeTooDeep,
        )?;
        (entity.typed_classes().into_iter())
            .try_for_each(|class| self.require_existing(EntityId::Class(class)))
    }

    /// Le genre de `system` doit admettre ce qu'on y met.
    fn require_kind_accepting(
        &self,
        system: SystemId,
        accepts: impl Fn(SystemKind) -> bool,
    ) -> Outcome {
        let kind = self.project.system(system).map(|s| s.kind);
        ensure(kind.is_some_and(accepts), CommandError::KindNotAllowedHere)
    }

    /// Parent, genre, contenu et cible d'un système créé ou modifié. La place d'une référence par
    /// rapport à sa cible se contrôle une fois en place ([`CommandExecution::check_reference_placements`]).
    fn check_system(&self, system: &System) -> Outcome {
        let project = &*self.project;
        match system.parent {
            Some(parent) => {
                self.require_existing(EntityId::System(parent))?;
                self.require_kind_accepting(parent, |k| k.accepts_child(system.kind))?;
            }
            // La racine reste un système classique.
            None if system.kind != SystemKind::Standard => return Err(CommandError::RootIsFixed),
            None => {}
        }
        let mut children = project.child_systems(system.id);
        let accepts_content = children.all(|c| system.kind.accepts_child(c.kind))
            && (system.kind.accepts_classes() || project.classes_of(system.id).next().is_none());
        ensure(accepts_content, CommandError::KindNotAllowedHere)?;
        match (system.kind, system.target) {
            (SystemKind::Reference, Some(target)) => {
                self.require_existing(EntityId::System(target))?;
                // Une cible ne mène nulle part plus loin : un système visé ne devient pas
                // lui-même une référence.
                let valid = target != project.root()
                    && !project.is_reference(target)
                    && target != system.id
                    && project.references_to(system.id).is_empty();
                ensure(valid, CommandError::InvalidReference)
            }
            (SystemKind::Reference, None) | (_, Some(_)) => Err(CommandError::InvalidReference),
            (_, None) => Ok(()),
        }
    }

    /// Une référence n'est jamais plus haut que sa cible : son parent n'est ni le parent de la
    /// cible ni l'un de ses ancêtres. À contrôler pour ces systèmes une fois en place, comme pour
    /// toute référence qui les vise.
    fn check_reference_placements(&self, systems: &[SystemId]) -> Outcome {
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
            let own = project.is_reference(*id).then_some(*id);
            let pointing = project.references_to(*id).into_iter();
            if own.into_iter().chain(pointing).any(above) {
                return Err(CommandError::ReferenceAboveTarget);
            }
        }
        Ok(())
    }

    fn require_existing(&self, id: EntityId) -> Outcome {
        let exists = self.project.entity(id).is_some();
        ensure(exists, CommandError::NotFound(id))
    }

    /// Une option n'a qu'une ligne en base : elle n'appartient qu'à un champ, une seule fois.
    fn check_options_are_unique(&self, field: &MetadataField) -> Outcome {
        let MetadataKind::Enumeration(options) = &field.kind else {
            return Ok(());
        };
        let mut seen = HashSet::new();
        let already_exists = |id| CommandError::AlreadyExists(EntityId::MetadataField(id));
        let distinct = options.iter().all(|o| seen.insert(o.id));
        ensure(distinct, already_exists(field.id))?;
        let taken = self.project.metadata_fields().find(|other| {
            matches!(&other.kind, MetadataKind::Enumeration(options)
                if other.id != field.id && options.iter().any(|o| seen.contains(&o.id)))
        });
        taken.map_or(Ok(()), |other| Err(already_exists(other.id)))
    }

    fn check_dependency(&self, dependency: &Dependency) -> Outcome {
        let (from, to) = (dependency.from, dependency.to);
        self.require_existing(EntityId::System(from))?;
        self.require_existing(EntityId::System(to))?;
        let project = &self.project;
        if project.is_reference(from) || project.is_reference(to) {
            Err(CommandError::ReferenceNotAnEndpoint)
        } else if from == to {
            Err(CommandError::SelfDependency)
        } else if project.is_ancestor_or_self(from, to) || project.is_ancestor_or_self(to, from) {
            Err(CommandError::DependencyAcrossHierarchy)
        } else if project.has_other_dependency(dependency) {
            Err(CommandError::DuplicateDependency)
        } else {
            (dependency.linked.iter()).try_for_each(|element| {
                let linkable = Dependency::accepts_link_to(*element);
                ensure(linkable, CommandError::NotLinkable)?;
                self.require_existing(*element)
            })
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
                    for field in project.fields_with_scope(id, scope) {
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
        if old.parent == new.parent {
            self.create_or_replace(new.into());
            return self.check_reference_placements(&[id]);
        }
        self.move_system(new)?;
        let subtree = self.project.subtree(id);
        self.check_reference_placements(&subtree)
    }

    // --- Déplacement ---

    fn move_node(&mut self, node: NodeId, position: Position) -> Outcome {
        if node == NodeId::System(self.project.root()) {
            return Err(CommandError::RootIsFixed);
        }
        let mut entity = self
            .project
            .entity(node.into())
            .ok_or(CommandError::NotFound(node.into()))?;
        if let Some(current) = entity.position_mut() {
            *current = position;
        }
        self.create_or_replace(entity);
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
        let acyclic = !ancestors.contains(&system.id);
        ensure(acyclic, CommandError::CyclicHierarchy)?;
        // Le dernier du parcours est parmi les plus profonds.
        let deepest = subtree.last().copied().unwrap_or(system.id);
        let levels = project
            .ancestors_or_self(deepest)
            .take_while(|s| s.id != system.id)
            .count();
        let depth = ancestors.len() + levels + 1;
        ensure(depth <= MAX_DEPTH, CommandError::TooDeep)?;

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
        let inputs = subtree
            .iter()
            .flat_map(|s| type_uses_of_io_values(project, *s));
        let crossing: Vec<_> = classes
            .flat_map(|c| type_uses_of_class(project, c.id))
            .chain(inputs)
            .filter(|(from, to)| moved.contains(from) != moved.contains(to))
            .collect();

        stale.into_iter().for_each(|id| self.remove(id));
        self.create_or_replace(system.into());
        self.add_missing_dependencies(crossing);
        Ok(())
    }

    fn move_class(&mut self, class: Class) {
        let id = class.id;
        self.create_or_replace(class.into());
        self.add_missing_dependencies(type_uses_of_class(self.project, id));
    }

    // --- Dépendances automatiques ---

    fn add_dependencies_for_type_of(&mut self, id: EntityId) {
        let project = &*self.project;
        let (Some(user), Some(entity)) = (project.system_using_type(id), project.entity(id)) else {
            return;
        };
        let classes = entity.typed_classes().into_iter();
        let targets = classes.filter_map(|c| project.class(c));
        let pairs: Vec<_> = targets.map(|t| (user, t.system)).collect();
        self.add_missing_dependencies(pairs);
    }

    /// Crée les dépendances qui manquent à ces couples (système utilisateur, système du type).
    fn add_missing_dependencies(
        &mut self,
        references: impl IntoIterator<Item = (SystemId, SystemId)>,
    ) {
        let mut seen = HashSet::new();
        for (from, to) in references {
            if seen.insert((from, to)) && !self.project.can_use_types_of(from, to) {
                self.create_or_replace(Dependency::new(from, to).into());
            }
        }
    }

    // --- Métadonnées ---

    fn require_applicable_field(
        &self,
        system: SystemId,
        field: MetadataFieldId,
    ) -> Result<&MetadataField, CommandError> {
        self.require_existing(EntityId::System(system))?;
        let id = EntityId::MetadataField(field);
        let field = self
            .project
            .metadata_field(field)
            .ok_or(CommandError::NotFound(id))?;
        let applies = self.project.field_applies(field, system);
        ensure(applies, CommandError::MetadataNotApplicable)?;
        Ok(field)
    }

    fn set_metadata(
        &mut self,
        system: SystemId,
        field: MetadataFieldId,
        content: Option<MetadataContent>,
    ) -> Outcome {
        self.require_applicable_field(system, field)?;
        let blank =
            |c: &MetadataContent| matches!(c, MetadataContent::Text(t) if t.trim().is_empty());
        match content.filter(|c| !blank(c)) {
            Some(content) => {
                let value = Entity::MetadataValue(MetadataValue {
                    system,
                    field,
                    content,
                });
                self.check_entity(&value)?;
                self.create_or_replace(value);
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
            self.require_existing(*id)?;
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
        // Une classe part avant celles qu'elle implémente.
        let classes = order.iter().filter_map(|id| match id {
            EntityId::Class(id) => project.class(*id),
            _ => None,
        });
        let depths = implementation_depths(classes);
        order.sort_by_cached_key(|id| {
            let (rank, depth) = deletion_rank(project, *id);
            let depth = match id {
                EntityId::Class(id) => Reverse(depths.get(id).copied().unwrap_or(0)),
                _ => depth,
            };
            (rank, depth, *id)
        });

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
                    Entry::Vacant(entry) => match project.entity(survivor) {
                        Some(entity) => entry.insert(entity),
                        None => continue,
                    },
                };
                entity.detach_class(class, name);
            }
        }
        // Une dépendance oublie de même ce qui lui était lié.
        for id in &order {
            let survivors = project.linked_by(*id).map(EntityId::Dependency);
            for survivor in survivors.filter(|id| !doomed.contains(id)) {
                let known = freed.remove(&survivor).or_else(|| project.entity(survivor));
                if let Some(Entity::Dependency(mut dependency)) = known {
                    dependency.linked.retain(|element| element != id);
                    freed.insert(survivor, dependency.into());
                }
            }
        }
        freed
            .into_values()
            .for_each(|entity| self.create_or_replace(entity));
        order.into_iter().for_each(|id| self.remove(id));
        Ok(())
    }
}

fn remove_duplicates<T: PartialEq>(list: &mut Vec<T>) {
    let mut kept = Vec::with_capacity(list.len());
    for item in list.drain(..) {
        if !kept.contains(&item) {
            kept.push(item);
        }
    }
    *list = kept;
}

/// Seuls `System::parent` et `Class::system` peuvent changer, et pas pour la racine. Le
/// propriétaire d'une valeur ou d'un retour fait partie de son identifiant.
fn check_owner_unchanged(before: &Entity, after: &Entity) -> Outcome {
    let same = match (before, after) {
        (Entity::System(a), Entity::System(b)) => {
            let root_status_kept = a.parent.is_some() == b.parent.is_some();
            return ensure(root_status_kept, CommandError::RootIsFixed);
        }
        // Une classe se déplace, une dépendance se rebranche.
        (Entity::Class(_) | Entity::Dependency(_), _) => true,
        _ => before.required_entities() == after.required_entities(),
    };
    ensure(same, CommandError::OwnerIsFixed)
}

/// Références entrantes et sortantes d'une classe : (système utilisateur, système du type).
fn type_uses_of_class(project: &Project, class: ClassId) -> Vec<(SystemId, SystemId)> {
    let system = |id| project.class(id).map(|c| c.system);
    let Some(home) = system(class) else {
        return Vec::new();
    };
    let outgoing = project.types_used_by(class).into_iter();
    let outgoing = outgoing.filter_map(|target| Some((home, system(target)?)));
    let incoming = project.typed_by(class);
    let incoming = incoming.filter_map(|id| Some((project.system_using_type(id)?, home)));
    outgoing.chain(incoming).collect()
}

/// Types visés par les entrées et sorties de `system` : (lui, système du type).
fn type_uses_of_io_values(project: &Project, system: SystemId) -> Vec<(SystemId, SystemId)> {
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
        EntityId::System(id) if project.reference_target_or_self(id) != id => 4,
        EntityId::System(_) => 5,
    };
    let depth = match id {
        EntityId::System(id) => project.ancestors_or_self(id).count(),
        _ => 0,
    };
    (rank, Reverse(depth))
}

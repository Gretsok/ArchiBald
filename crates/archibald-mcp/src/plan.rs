//! Des opérations demandées par l'IA aux commandes du cœur.
//!
//! Le plan est calculé sur une copie du projet où chaque commande est exécutée aussitôt : une
//! opération voit l'effet des précédentes et une erreur désigne la fautive. Les changements obtenus,
//! mis bout à bout, forment un seul [`ChangeSet`] à écrire, donc une seule étape indivisible.
//! Rejouer les commandes en un `Command::Batch` donnerait d'autres identifiants aux dépendances
//! créées d'office, que des opérations suivantes peuvent viser.

use crate::{
    ResultForAi,
    ops::*,
    placement,
    refs::{
        Aliases, Kind, describe_entity, path_of, resolve_reference, system_kind_label, system_of,
    },
    text::quoted,
};
use archibald_core::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub struct CommitPlan {
    /// Le projet une fois le plan appliqué.
    pub after: Project,
    pub changes: ChangeSet,
    /// Entités créées à la demande de l'IA, dans l'ordre.
    pub created: Vec<CreatedEntity>,
    /// Éléments dont l'IA a explicitement demandé la suppression.
    pub deleted: BTreeSet<EntityId>,
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub struct CreatedEntity {
    pub operation_index: usize,
    pub alias: Option<String>,
    pub id: EntityId,
}

/// `operations` : chaque opération avec son nom, rappelé dans les erreurs. `local_paths` : faux pour
/// un projet sans fichier (PostgreSQL), où un chemin local ne mène nulle part.
pub fn plan_operations(
    project: &Project,
    operations: &[(String, Operation)],
    local_paths: bool,
) -> Result<CommitPlan, OperationError> {
    let error_at = |index: usize, message| OperationError {
        index,
        operation: operations[index].0.clone(),
        message,
    };
    let mut planner = Planner {
        operation_index: 0,
        workspace: Workspace::new(project.clone()),
        changes: ChangeSet::default(),
        aliases: Aliases::new(),
        pending_class_types: BTreeMap::new(),
        pending_implementations: BTreeMap::new(),
        local_paths,
        free_text_types: Vec::new(),
        nodes_to_place: BTreeSet::new(),
        steps_in_order: Vec::new(),
        created: Vec::new(),
        deleted: BTreeSet::new(),
        warnings: Vec::new(),
    };
    for (index, (_, operation)) in operations.iter().enumerate() {
        planner.operation_index = index;
        planner
            .apply_operation(operation.clone())
            .map_err(|e| error_at(index, e))?;
    }
    planner
        .link_pending_class_types()
        .and_then(|()| planner.link_pending_implementations())
        .map_err(|(index, e)| error_at(index, e))?;
    planner.warn_about_types_named_like_classes();
    planner.place_new_nodes();
    Ok(CommitPlan {
        after: planner.workspace.project().clone(),
        changes: planner.changes,
        created: planner.created,
        deleted: planner.deleted,
        warnings: planner.warnings,
    })
}

struct Planner {
    /// Rang de l'opération en cours, cité dans les erreurs et les avertissements.
    operation_index: usize,
    workspace: Workspace,
    changes: ChangeSet,
    aliases: Aliases,
    /// Types qui visent une classe, même au fond d'une collection, posés à la fin : la classe peut
    /// être créée plus loin dans l'appel, et les dépendances déclarées explicitement évitent alors
    /// d'en créer d'office.
    pending_class_types: BTreeMap<EntityId, (usize, TypeInput)>,
    /// De même pour ce qu'une classe implémente.
    pending_implementations: BTreeMap<ClassId, (usize, Vec<TypeInput>)>,
    /// Les chemins locaux n'ont de sens qu'à côté d'un fichier de projet (SQLite).
    local_paths: bool,
    /// Types en texte libre, pour signaler ceux qui portent le nom d'une classe du projet.
    free_text_types: Vec<(usize, String)>,
    nodes_to_place: BTreeSet<NodeId>,
    /// Couples (avant, après) demandés, à placer de gauche à droite.
    steps_in_order: Vec<(NodeId, NodeId)>,
    created: Vec<CreatedEntity>,
    deleted: BTreeSet<EntityId>,
    warnings: Vec<String>,
}

fn set_if_given<T>(target: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *target = value;
    }
}

fn metadata_scope(own: bool) -> MetadataScope {
    match own {
        true => MetadataScope::Own,
        false => MetadataScope::Descendants,
    }
}

/// Copie de l'entité visée, à modifier puis à renvoyer dans [`Command::Update`] ;
/// [`resolve_reference`] a déjà vérifié le genre.
macro_rules! find_entity {
    ($self:ident, $reference:expr, $kind:ident) => {
        match $self.find_entity($reference, Kind::$kind)? {
            Entity::$kind(e) => e,
            _ => return Err(format!("\"{}\" has an unexpected kind.", $reference)),
        }
    };
}

macro_rules! find_id {
    ($self:ident, $reference:expr, $kind:ident) => {
        match resolve_reference($self.project(), &$self.aliases, $reference, &[Kind::$kind])? {
            EntityId::$kind(id) => id,
            _ => return Err(format!("\"{}\" has an unexpected kind.", $reference)),
        }
    };
}

impl Planner {
    fn project(&self) -> &Project {
        self.workspace.project()
    }

    fn execute(&mut self, command: Command) -> ResultForAi {
        match self.workspace.execute(command) {
            Ok(changes) => {
                self.changes.0.extend(changes.0);
                Ok(())
            }
            Err(e) => Err(explain_command_error(self.project(), &e)),
        }
    }

    fn find_entity(&self, reference: &str, kind: Kind) -> ResultForAi<Entity> {
        let id = resolve_reference(self.project(), &self.aliases, reference, &[kind])?;
        let entity = self.project().entity(id);
        entity.ok_or_else(|| format!("\"{reference}\" no longer exists."))
    }

    fn find_system(&self, reference: &str) -> ResultForAi<SystemId> {
        Ok(find_id!(self, reference, System))
    }

    fn apply_operation(&mut self, operation: Operation) -> ResultForAi {
        match operation {
            Operation::CreateSystem(new) => self.create_system(new),
            Operation::UpdateSystem(changes) => self.update_system(changes),
            Operation::CreateClass(new) => self.create_class(new),
            Operation::UpdateClass(changes) => self.update_class(changes),
            Operation::CreateAttribute {
                alias,
                class,
                name,
                description,
                comment,
                ty,
                passing,
            } => {
                let class = find_id!(self, &class, Class);
                let new = NewAttribute {
                    alias,
                    name,
                    description,
                    comment,
                    ty,
                    passing,
                };
                self.create_attribute(class, new)
            }
            Operation::UpdateAttribute(changes) => {
                let attribute = self.find_entity(&changes.target, Kind::Attribute)?;
                self.update_member(attribute, changes)
            }
            Operation::CreateMethod {
                alias,
                class,
                name,
                description,
                comment,
                parameters,
                returns,
            } => {
                let class = find_id!(self, &class, Class);
                let new = NewMethod {
                    alias,
                    name,
                    description,
                    comment,
                    parameters,
                    returns,
                };
                self.create_method(class, new)
            }
            Operation::UpdateMethod {
                target,
                name,
                description,
                comment,
                index,
            } => {
                let method = self.find_entity(&target, Kind::Method)?;
                let changes = MemberChanges {
                    name,
                    description,
                    comment,
                    index,
                    ..MemberChanges::default()
                };
                self.update_member(method, changes)
            }
            Operation::CreateParameter {
                alias,
                method,
                name,
                description,
                comment,
                ty,
                passing,
            } => {
                let method = find_id!(self, &method, Method);
                let new = NewParameter {
                    alias,
                    name,
                    description,
                    comment,
                    ty,
                    passing,
                };
                self.create_parameter(method, new)
            }
            Operation::UpdateParameter {
                target,
                name,
                description,
                comment,
                ty,
                passing,
                index,
            } => {
                let parameter = self.find_entity(&target, Kind::Parameter)?;
                let changes = MemberChanges {
                    target,
                    name,
                    description,
                    comment,
                    ty,
                    passing,
                    index,
                };
                self.update_member(parameter, changes)
            }
            Operation::SetReturn {
                method,
                description,
                comment,
                ty,
                passing,
            } => {
                let method = find_id!(self, &method, Method);
                let new = NewReturn {
                    description,
                    comment,
                    ty,
                    passing,
                };
                self.set_return_value(method, new)
            }
            Operation::DeleteReturn { method } => {
                let id = EntityId::ReturnValue(find_id!(self, &method, Method));
                if self.project().entity(id).is_none() {
                    return Err(format!("\"{method}\" has no return value."));
                }
                self.delete_entity(id)
            }
            Operation::CreateIoValue {
                alias,
                owner,
                direction,
                name,
                description,
                comment,
                ty,
                passing,
            } => {
                let owner = self.find_system(&owner)?;
                let direction = direction.into();
                self.check_owner_accepts(owner, "inputs and outputs")?;
                self.check_owner_accepts(owner, values_field(direction))?;
                let new = NewIoValue {
                    alias,
                    name,
                    description,
                    comment,
                    ty,
                    passing,
                };
                self.create_io_value(owner, direction, new)
            }
            Operation::UpdateIoValue {
                target,
                direction,
                name,
                description,
                comment,
                ty,
                passing,
                index,
            } => {
                let mut value = find_entity!(self, &target, IoValue);
                if let Some(direction) = direction.map(IoDirection::from)
                    && direction != value.direction
                {
                    self.check_owner_accepts(value.owner, values_field(direction))?;
                    value.direction = direction;
                    // Il rejoint la fin de son nouveau groupe.
                    value.order = order_after_siblings(self.project(), &value.clone().into());
                }
                let changes = MemberChanges {
                    target,
                    name,
                    description,
                    comment,
                    ty,
                    passing,
                    index,
                };
                self.update_member(value.into(), changes)
            }
            Operation::CreateDependency {
                alias,
                from,
                to,
                description,
                linked,
            } => {
                let (from, to) = (self.find_system(&from)?, self.find_system(&to)?);
                // Une référence n'est qu'un renvoi : la dépendance relie sa cible.
                let project = self.project();
                let (from, to) = (
                    project.reference_target_or_self(from),
                    project.reference_target_or_self(to),
                );
                let mut dependency = Dependency::new(from, to);
                dependency.description = description;
                dependency.linked = self.find_linked(&dependency, &linked)?;
                self.create_entity(alias, dependency.into())
            }
            Operation::UpdateDependency {
                target,
                description,
                linked,
            } => {
                let mut dependency = find_entity!(self, &target, Dependency);
                set_if_given(&mut dependency.description, description);
                if let Some(linked) = linked {
                    dependency.linked = self.find_linked(&dependency, &linked)?;
                }
                self.execute(Command::Update(dependency.into()))
            }
            Operation::CreateMetadataField {
                alias,
                owner,
                name,
                description,
                options,
                required,
                own,
            } => {
                let field = MetadataField {
                    id: MetadataFieldId::new(),
                    owner: self.find_system(&owner)?,
                    name,
                    description,
                    kind: metadata_kind_from_choices(&options, &[])?,
                    scope: metadata_scope(own),
                    required,
                    order: 0,
                };
                self.create_last(alias, field.into())
            }
            Operation::UpdateMetadataField {
                target,
                name,
                description,
                options,
                rename_options,
                required,
                own,
                index,
            } => {
                let mut field = find_entity!(self, &target, MetadataField);
                set_if_given(&mut field.name, name);
                set_if_given(&mut field.description, description);
                set_if_given(&mut field.required, required);
                set_if_given(&mut field.scope, own.map(metadata_scope));
                field.kind = updated_metadata_kind(field.kind, options, &rename_options)?;
                self.update_and_move(field.into(), index)
            }
            Operation::SetMetadata {
                system,
                field,
                value,
            } => {
                let system = self.find_system(&system)?;
                let field = self.find_applicable_field(system, &field)?;
                let value = value.filter(|v| !v.trim().is_empty());
                if value.is_none() {
                    // Effacer est demandé : ce n'est pas une suppression en cascade.
                    self.deleted
                        .insert(EntityId::MetadataValue(system, field.id));
                }
                let content = value.map(|v| metadata_content(&field, &v));
                self.execute(Command::SetMetadata {
                    system,
                    field: field.id,
                    content: content.transpose()?,
                })
            }
            Operation::Delete { target } => {
                let id = resolve_reference(self.project(), &self.aliases, &target, &Kind::ALL)?;
                self.delete_entity(id)
            }
        }
    }

    // --- Systèmes et classes ---

    fn create_system(&mut self, new: NewSystem) -> ResultForAi {
        let parent = match &new.parent {
            Some(parent) => self.find_system(parent)?,
            None => self.project().root(),
        };
        let kind = match (new.kind, &new.target) {
            (Some(kind), _) => kind.into(),
            (None, Some(_)) => SystemKind::Reference,
            (None, None) => SystemKind::Standard,
        };
        let mut system = System::new(Some(parent), new.name, Position::default());
        system.kind = kind;
        let unless_blank = |text: String| Some(text).filter(|t| !t.trim().is_empty());
        let fields = SystemChanges {
            description: Some(new.description),
            comment: Some(new.comment),
            links: Some(new.links),
            strict_dependencies: Some(new.strict_dependencies),
            reference_target: new.target,
            input: unless_blank(new.input),
            output: unless_blank(new.output),
            schedule: unless_blank(new.schedule),
            recurrence: unless_blank(new.recurrence),
            http_method: new.http_method,
            route: unless_blank(new.route),
            destination: unless_blank(new.destination),
            ..SystemChanges::default()
        };
        self.fill_system(&mut system, fields)?;
        let io_values = [
            (IoDirection::Input, new.inputs),
            (IoDirection::Output, new.outputs),
        ];
        for (direction, values) in &io_values {
            if !values.is_empty() {
                check_kind_accepts(kind, values_field(*direction))?;
            }
        }
        let id = system.id;
        self.nodes_to_place.insert(NodeId::System(id));
        self.create_entity(new.alias, system.into())?;
        if let Some(before) = &new.after {
            self.place_after(id, before)?;
        }
        for (direction, values) in io_values {
            for value in values {
                self.create_io_value(id, direction, value)?;
            }
        }
        Ok(())
    }

    fn update_system(&mut self, changes: SystemChanges) -> ResultForAi {
        let before = find_entity!(self, &changes.target, System);
        let mut system = before.clone();
        if let Some(parent) = &changes.parent {
            system.parent = Some(self.find_system(parent)?);
            if system.parent != before.parent {
                self.nodes_to_place.insert(NodeId::System(system.id));
            }
        }
        let after = changes.after.clone();
        self.fill_system(&mut system, changes)?;
        self.execute(Command::Update(system.into()))?;
        self.warn_about_cleared_fields(&before);
        match after {
            Some(previous) => self.place_after(before.id, &previous),
            None => Ok(()),
        }
    }

    /// Range un système juste à droite de celui qui le précède dans le temps.
    fn place_after(&mut self, system: SystemId, before: &str) -> ResultForAi {
        let before_id = self.find_system(before)?;
        let parent = |id| self.project().system(id).and_then(|s| s.parent);
        if before_id == system || parent(before_id).is_none() || parent(before_id) != parent(system)
        {
            return Err(format!(
                "\"after\" must be another node of the same parent, and \"{before}\" is not."
            ));
        }
        let system = NodeId::System(system);
        self.nodes_to_place.insert(system);
        self.steps_in_order
            .push((NodeId::System(before_id), system));
        Ok(())
    }

    /// Pose les champs donnés, sauf le parent ; refuse ceux que le genre final n'a pas.
    fn fill_system(&self, system: &mut System, changes: SystemChanges) -> ResultForAi {
        set_if_given(&mut system.kind, changes.kind.map(SystemKind::from));
        let has_text =
            |value: &Option<String>| value.as_deref().is_some_and(|text| !text.trim().is_empty());
        let method = changes.http_method.map(HttpMethod::from);
        let given = [
            ("input", has_text(&changes.input)),
            ("output", has_text(&changes.output)),
            ("schedule", has_text(&changes.schedule)),
            ("recurrence", has_text(&changes.recurrence)),
            (
                "http_method",
                method.is_some_and(|m| m != HttpMethod::Unspecified),
            ),
            ("route", has_text(&changes.route)),
            ("destination", has_text(&changes.destination)),
            ("target", changes.reference_target.is_some()),
        ];
        for (field, _) in given.iter().filter(|(_, given)| *given) {
            check_kind_accepts(system.kind, field)?;
        }
        if let Some(links) = &changes.links {
            system.links = self.build_links(&system.links, links)?;
        }
        if let Some(target) = &changes.reference_target {
            system.target = Some(self.find_system(target)?);
        }
        set_if_given(&mut system.name, changes.name);
        set_if_given(&mut system.description, changes.description);
        set_if_given(&mut system.comment, changes.comment);
        set_if_given(&mut system.strict_dependencies, changes.strict_dependencies);
        set_if_given(&mut system.input, changes.input);
        set_if_given(&mut system.output, changes.output);
        set_if_given(&mut system.schedule, changes.schedule);
        set_if_given(&mut system.recurrence, changes.recurrence);
        set_if_given(&mut system.http_method, method);
        set_if_given(&mut system.route, changes.route);
        set_if_given(&mut system.destination, changes.destination);
        Ok(())
    }

    /// Changer de genre efface ce que le nouveau n'a pas : l'IA doit le savoir.
    fn warn_about_cleared_fields(&mut self, before: &System) {
        let Some(after) = self.project().system(before.id) else {
            return;
        };
        let cleared: Vec<_> = kind_specific_fields(before)
            .into_iter()
            .zip(kind_specific_fields(after))
            .filter(|((_, was_filled), (_, is_filled))| *was_filled && !is_filled)
            .map(|((field, _), _)| field)
            .collect();
        if !cleared.is_empty() {
            let system = describe_entity(self.project(), EntityId::System(before.id));
            self.warnings.push(format!(
                "operations[{}]: the {system} no longer has these fields, which its kind does not \
                 have: {}.",
                self.operation_index,
                cleared.join(", ")
            ));
        }
    }

    fn create_class(&mut self, new: NewClass) -> ResultForAi {
        let class = Class {
            description: new.description,
            attributes_exhaustive: new.attributes_exhaustive,
            methods_exhaustive: new.methods_exhaustive,
            kind: new.kind.map(ClassKind::from).unwrap_or_default(),
            comment: new.comment,
            links: self.build_links(&[], &new.links)?,
            ..Class::new(
                self.find_system(&new.system)?,
                new.name,
                Position::default(),
            )
        };
        let id = class.id;
        self.nodes_to_place.insert(NodeId::Class(id));
        self.create_entity(new.alias, class.into())?;
        for attribute in new.attributes {
            self.create_attribute(id, attribute)?;
        }
        for method in new.methods {
            self.create_method(id, method)?;
        }
        self.set_implementations(id, new.implements);
        Ok(())
    }

    /// Retenu pour la fin du plan : l'interface peut être créée plus loin dans l'appel.
    fn set_implementations(&mut self, class: ClassId, implements: Vec<TypeInput>) {
        let asked = (self.operation_index, implements);
        self.pending_implementations.insert(class, asked);
    }

    /// Ce que désigne `linked` dans une dépendance. Un bout de la dépendance n'y ajoute rien.
    fn find_linked(
        &self,
        dependency: &Dependency,
        linked: &[String],
    ) -> ResultForAi<Vec<EntityId>> {
        const KINDS: [Kind; 3] = [Kind::System, Kind::Attribute, Kind::Method];
        let ends = [dependency.from, dependency.to];
        let mut found = Vec::new();
        for reference in linked {
            let project = self.project();
            let id = resolve_reference(project, &self.aliases, reference, &KINDS)?;
            let within = system_of(project, id);
            let is_inside = |end| within.is_some_and(|s| project.is_ancestor_or_self(end, s));
            if !ends.into_iter().any(is_inside) {
                return Err(format!(
                    "{} is neither inside the \"from\" nor inside the \"to\" of the dependency: \
                     \"linked\" only names the actions, attributes and methods, inside these two \
                     systems, that the dependency is about.",
                    quoted(reference)
                ));
            }
            if !ends.map(EntityId::System).contains(&id) {
                found.push(id);
            }
        }
        Ok(found)
    }

    fn update_class(&mut self, changes: ClassChanges) -> ResultForAi {
        let mut class = find_entity!(self, &changes.target, Class);
        if let Some(system) = &changes.system {
            let system = self.find_system(system)?;
            if class.system != system {
                class.system = system;
                self.nodes_to_place.insert(NodeId::Class(class.id));
            }
        }
        if let Some(links) = &changes.links {
            class.links = self.build_links(&class.links, links)?;
        }
        set_if_given(&mut class.name, changes.name);
        set_if_given(&mut class.description, changes.description);
        set_if_given(&mut class.comment, changes.comment);
        set_if_given(&mut class.kind, changes.kind.map(ClassKind::from));
        set_if_given(
            &mut class.attributes_exhaustive,
            changes.attributes_exhaustive,
        );
        set_if_given(&mut class.methods_exhaustive, changes.methods_exhaustive);
        if let Some(implements) = changes.implements {
            self.set_implementations(class.id, implements);
        }
        self.execute(Command::Update(class.into()))
    }

    /// La liste voulue ; un lien qui garde sa cible garde son identifiant.
    fn build_links(
        &self,
        current: &[ContextLink],
        wanted: &[LinkInput],
    ) -> ResultForAi<Vec<ContextLink>> {
        let mut out: Vec<ContextLink> = Vec::new();
        for link in wanted {
            let target = link.target.trim();
            if target.is_empty() {
                return Err("a link needs a non-empty \"target\".".into());
            }
            let kind = match link.kind {
                Some(kind) => kind.into(),
                None if has_url_scheme(target) => LinkKind::Url,
                None => LinkKind::LocalPath,
            };
            if kind == LinkKind::LocalPath && !self.local_paths {
                return Err(format!(
                    "{} would be a local path, but this project is stored in a database, not in \
                     a file: a relative path would lead nowhere. Give a URL (\"https://…\").",
                    quoted(target)
                ));
            }
            if out.iter().any(|l| l.target == target) {
                return Err(format!("the link {} is listed twice.", quoted(target)));
            }
            let same = current
                .iter()
                .find(|c| c.target == target && c.kind == kind);
            out.push(ContextLink {
                id: same.map_or_else(ContextLinkId::new, |c| c.id),
                kind,
                target: target.to_owned(),
                label: link.label.trim().to_owned(),
            });
        }
        Ok(out)
    }

    // --- Membres, entrées et sorties ---

    fn create_attribute(&mut self, class: ClassId, new: NewAttribute) -> ResultForAi {
        let attribute = Attribute {
            id: AttributeId::new(),
            class,
            name: new.name,
            description: new.description,
            spec: TypeSpec::default(),
            order: 0,
            comment: new.comment,
        };
        self.create_typed_member(new.alias, attribute.into(), new.ty, new.passing)
    }

    fn create_parameter(&mut self, method: MethodId, new: NewParameter) -> ResultForAi {
        let parameter = Parameter {
            id: ParameterId::new(),
            method,
            name: new.name,
            description: new.description,
            spec: TypeSpec::default(),
            order: 0,
            comment: new.comment,
        };
        self.create_typed_member(new.alias, parameter.into(), new.ty, new.passing)
    }

    fn create_io_value(
        &mut self,
        owner: SystemId,
        direction: IoDirection,
        new: NewIoValue,
    ) -> ResultForAi {
        let value = IoValue {
            id: IoValueId::new(),
            owner,
            direction,
            name: new.name,
            description: new.description,
            comment: new.comment,
            spec: TypeSpec::default(),
            order: 0,
        };
        self.create_typed_member(new.alias, value.into(), new.ty, new.passing)
    }

    fn create_typed_member(
        &mut self,
        alias: Option<String>,
        mut member: Entity,
        ty: Option<TypeInput>,
        passing: Option<PassingInput>,
    ) -> ResultForAi {
        self.set_type(&mut member, ty, passing);
        self.create_last(alias, member)
    }

    fn create_method(&mut self, class: ClassId, new: NewMethod) -> ResultForAi {
        let id = MethodId::new();
        let method = Method {
            id,
            class,
            name: new.name,
            description: new.description,
            order: 0,
            comment: new.comment,
        };
        self.create_last(new.alias, method.into())?;
        for parameter in new.parameters {
            self.create_parameter(id, parameter)?;
        }
        match new.returns {
            Some(returns) => self.set_return_value(id, returns),
            None => Ok(()),
        }
    }

    fn set_return_value(&mut self, method: MethodId, new: NewReturn) -> ResultForAi {
        let current = self.project().return_value(method).cloned();
        let exists = current.is_some();
        let mut value = current.unwrap_or(ReturnValue {
            method,
            description: String::new(),
            spec: TypeSpec::default(),
            comment: String::new(),
        });
        set_if_given(&mut value.description, new.description);
        set_if_given(&mut value.comment, new.comment);
        let mut value = Entity::from(value);
        self.set_type(&mut value, new.ty, new.passing);
        self.execute(if exists {
            Command::Update(value)
        } else {
            Command::Create(value)
        })
    }

    /// Modifie un attribut, une méthode, un paramètre ou une valeur d'entrée ou de sortie.
    fn update_member(&mut self, mut member: Entity, changes: MemberChanges) -> ResultForAi {
        if let Entity::Attribute(Attribute {
            name,
            description,
            comment,
            ..
        })
        | Entity::Method(Method {
            name,
            description,
            comment,
            ..
        })
        | Entity::Parameter(Parameter {
            name,
            description,
            comment,
            ..
        })
        | Entity::IoValue(IoValue {
            name,
            description,
            comment,
            ..
        }) = &mut member
        {
            set_if_given(name, changes.name);
            set_if_given(description, changes.description);
            set_if_given(comment, changes.comment);
        }
        self.set_type(&mut member, changes.ty, changes.passing);
        self.update_and_move(member, changes.index)
    }

    /// Un type qui vise une classe est retenu pour la fin du plan ([`Self::pending_class_types`]) ;
    /// le type actuel reste en attendant.
    fn set_type(
        &mut self,
        entity: &mut Entity,
        ty: Option<TypeInput>,
        passing: Option<PassingInput>,
    ) {
        let id = entity.id();
        let Some(spec) = entity.type_spec_mut() else {
            return;
        };
        match ty {
            None => {}
            Some(ty) if ty.mentions_class() => {
                self.pending_class_types
                    .insert(id, (self.operation_index, ty));
            }
            Some(ty) => {
                self.pending_class_types.remove(&id);
                // Sans classe, la résolution ne peut pas échouer.
                spec.ty = self.resolve_type(&ty).unwrap_or_default();
            }
        }
        set_if_given(&mut spec.passing, passing.map(Passing::from));
    }

    /// Le type demandé, classes résolues. Récursif : `serde_json` borne déjà la profondeur d'un
    /// texte reçu, et le cœur refuse au-delà de [`MAX_TYPE_DEPTH`].
    fn resolve_type(&mut self, ty: &TypeInput) -> ResultForAi<TypeRef> {
        Ok(match ty {
            TypeInput::Text(text) => match text.trim() {
                "" => TypeRef::Unspecified,
                text => {
                    self.free_text_types
                        .push((self.operation_index, text.to_owned()));
                    TypeRef::External(text.to_owned())
                }
            },
            TypeInput::Class(c) => TypeRef::Class(find_id!(self, &c.class, Class)),
            TypeInput::List(l) => TypeRef::List(Box::new(self.resolve_type(&l.list)?)),
            TypeInput::Map(m) => TypeRef::Map(
                Box::new(self.resolve_type(&m.map.key)?),
                Box::new(self.resolve_type(&m.map.value)?),
            ),
        })
    }

    // --- Toute entité ---

    fn create_entity(&mut self, alias: Option<String>, entity: Entity) -> ResultForAi {
        let id = entity.id();
        self.execute(Command::Create(entity))?;
        let alias = alias.map(|a| a.trim().trim_start_matches('$').to_owned());
        if let Some(alias) = &alias {
            if alias.is_empty() {
                return Err("\"ref\" must not be empty.".into());
            }
            if self.aliases.insert(alias.clone(), id).is_some() {
                return Err(format!(
                    "the \"ref\" \"{alias}\" is already used in this call; choose another."
                ));
            }
        }
        self.created.push(CreatedEntity {
            operation_index: self.operation_index,
            alias,
            id,
        });
        Ok(())
    }

    /// Crée une entité ordonnée à la fin de sa fratrie.
    fn create_last(&mut self, alias: Option<String>, mut entity: Entity) -> ResultForAi {
        let last = order_after_siblings(self.project(), &entity);
        if let Some(order) = order_mut(&mut entity) {
            *order = last;
        }
        self.create_entity(alias, entity)
    }

    /// Enregistre l'entité modifiée puis, si `index` est donné, l'amène à ce rang de sa fratrie en
    /// ne réécrivant que les rangs qui changent.
    fn update_and_move(&mut self, entity: Entity, index: Option<usize>) -> ResultForAi {
        self.execute(Command::Update(entity.clone()))?;
        let Some(index) = index else { return Ok(()) };
        let mut siblings = siblings_in_order(self.project(), &entity);
        let Some(from) = siblings.iter().position(|s| s.id() == entity.id()) else {
            return Ok(());
        };
        let moved = siblings.remove(from);
        siblings.insert(index.min(siblings.len()), moved);
        for (rank, mut sibling) in (0..).zip(siblings) {
            if let Some(order) = order_mut(&mut sibling)
                && *order != rank
            {
                *order = rank;
                self.execute(Command::Update(sibling))?;
            }
        }
        Ok(())
    }

    fn delete_entity(&mut self, id: EntityId) -> ResultForAi {
        self.execute(Command::Delete(vec![id]))?;
        self.deleted.insert(id);
        Ok(())
    }

    fn check_owner_accepts(&self, owner: SystemId, field: &str) -> ResultForAi {
        let owner = self.project().system(owner);
        owner.map_or(Ok(()), |s| check_kind_accepts(s.kind, field))
    }

    /// Le nom suffit : les champs possibles sont ceux des ancêtres du système.
    fn find_applicable_field(
        &self,
        system: SystemId,
        reference: &str,
    ) -> ResultForAi<MetadataField> {
        let applicable = self.project().fields_applicable_to(system);
        let wanted = reference.trim();
        let named: Vec<_> = applicable.iter().filter(|f| f.name == wanted).collect();
        if let [field] = named[..] {
            return Ok((*field).clone());
        }
        if let Ok(Entity::MetadataField(field)) = self.find_entity(reference, Kind::MetadataField)
            && applicable.iter().any(|f| f.id == field.id)
        {
            return Ok(field);
        }
        let names: Vec<_> = applicable
            .iter()
            .map(|f| describe_entity(self.project(), EntityId::MetadataField(f.id)))
            .collect();
        let problem = if named.len() > 1 {
            "is ambiguous for"
        } else {
            "does not apply to"
        };
        let path = path_of(self.project(), EntityId::System(system));
        let names = if names.is_empty() {
            "none (a field applies to the descendants of the system that defines it, or to that \
             system alone if it is its own)"
                .into()
        } else {
            names.join(", ")
        };
        Err(format!(
            "the field \"{reference}\" {problem} system \"{path}\". Applicable fields: {names}."
        ))
    }

    // --- Fin du plan ---

    fn link_pending_class_types(&mut self) -> Result<(), (usize, String)> {
        for (id, (index, ty)) in std::mem::take(&mut self.pending_class_types) {
            // Supprimé par une opération ultérieure : plus rien à typer.
            if let Some(entity) = self.project().entity(id) {
                self.operation_index = index;
                self.link_class_type(entity, &ty).map_err(|e| (index, e))?;
            }
        }
        Ok(())
    }

    fn link_class_type(&mut self, mut entity: Entity, ty: &TypeInput) -> ResultForAi {
        let resolved = self.resolve_type(ty)?;
        if let Some(spec) = entity.type_spec_mut() {
            spec.ty = resolved;
        }
        self.execute(Command::Update(entity))
    }

    fn link_pending_implementations(&mut self) -> Result<(), (usize, String)> {
        for (id, (index, wanted)) in std::mem::take(&mut self.pending_implementations) {
            self.operation_index = index;
            let Some(mut class) = self.project().class(id).cloned() else {
                continue;
            };
            let resolved = wanted.iter().map(|ty| self.resolve_implemented(ty));
            let resolved: ResultForAi<Vec<_>> = resolved.collect();
            class.implements = resolved.map_err(|e| (index, e))?;
            if self.project().class(id) != Some(&class) {
                let update = Command::Update(class.into());
                self.execute(update).map_err(|e| (index, e))?;
            }
        }
        Ok(())
    }

    /// Une IA écrit volontiers le seul nom d'une interface du projet : la relier vaut mieux que la
    /// garder en texte libre.
    fn resolve_implemented(&mut self, ty: &TypeInput) -> ResultForAi<TypeRef> {
        if let TypeInput::Text(name) = ty
            && let Ok(EntityId::Class(class)) =
                resolve_reference(self.project(), &self.aliases, name, &[Kind::Class])
        {
            return Ok(TypeRef::Class(class));
        }
        self.resolve_type(ty)
    }

    fn warn_about_types_named_like_classes(&mut self) {
        for (index, text) in std::mem::take(&mut self.free_text_types) {
            let class = self.project().classes().find(|c| c.name == text);
            if let Some(id) = class.map(|c| EntityId::Class(c.id)) {
                let path = path_of(self.project(), id);
                self.warnings.push(format!(
                    "operations[{index}]: the type {} was stored as free text although a \
                     class has this name. Use {{\"class\": \"{path}\"}} to link it.",
                    quoted(&text)
                ));
            }
        }
    }

    fn place_new_nodes(&mut self) {
        let moves =
            placement::place_nodes(self.project(), &self.nodes_to_place, &self.steps_in_order);
        // Placer est un confort : un échec ne doit pas faire perdre le travail demandé.
        if !moves.is_empty()
            && let Err(e) = self.execute(Command::MoveNodes(moves))
        {
            self.warnings
                .push(format!("new nodes were left at the origin: {e}"));
        }
    }
}

// --- Fratries ordonnées ---

fn order_mut(entity: &mut Entity) -> Option<&mut i32> {
    match entity {
        Entity::Attribute(e) => Some(&mut e.order),
        Entity::Method(e) => Some(&mut e.order),
        Entity::Parameter(e) => Some(&mut e.order),
        Entity::IoValue(e) => Some(&mut e.order),
        Entity::MetadataField(e) => Some(&mut e.order),
        _ => None,
    }
}

/// Entités rangées avec celle-ci, dans l'ordre ; vide pour un genre qui n'en a pas.
fn siblings_in_order(project: &Project, entity: &Entity) -> Vec<Entity> {
    fn to_entities<T: Clone + Into<Entity>>(siblings: Vec<&T>) -> Vec<Entity> {
        siblings.into_iter().cloned().map(Into::into).collect()
    }
    match entity {
        Entity::Attribute(e) => to_entities(project.attributes_of(e.class)),
        Entity::Method(e) => to_entities(project.methods_of(e.class)),
        Entity::Parameter(e) => to_entities(project.parameters_of(e.method)),
        Entity::IoValue(e) => to_entities(project.io_values(e.owner, e.direction)),
        Entity::MetadataField(e) => to_entities(project.fields_with_scope(e.owner, e.scope)),
        _ => Vec::new(),
    }
}

/// Le rang suivant, sans déborder si un rang extrême vient d'ailleurs.
fn order_after_siblings(project: &Project, entity: &Entity) -> i32 {
    let mut siblings = siblings_in_order(project, entity);
    let orders = siblings.iter_mut().filter_map(order_mut);
    orders.max().map_or(0, |order| order.saturating_add(1))
}

// --- Champs propres à certains genres ---

/// Champs que seuls certains genres possèdent, et s'ils sont remplis.
fn kind_specific_fields(system: &System) -> [(&'static str, bool); 8] {
    [
        ("input", !system.input.is_empty()),
        ("output", !system.output.is_empty()),
        ("schedule", !system.schedule.is_empty()),
        ("recurrence", !system.recurrence.is_empty()),
        ("http_method", system.http_method != HttpMethod::Unspecified),
        ("route", !system.route.is_empty()),
        ("destination", !system.destination.is_empty()),
        ("target", system.target.is_some()),
    ]
}

fn values_field(direction: IoDirection) -> &'static str {
    match direction {
        IoDirection::Input => "inputs",
        IoDirection::Output => "outputs",
    }
}

/// Refuse un champ donné à un genre qui ne l'a pas : le cœur l'effacerait sans rien dire.
fn check_kind_accepts(kind: SystemKind, field: &str) -> ResultForAi {
    let (accepted, owners) = match field {
        "input" | "inputs" | "inputs and outputs" => (
            kind.has_io(),
            "an action, an entry point (task, HTTP endpoint) or an exit point (HTTP call, file, \
             message, notification)",
        ),
        "output" | "outputs" => (
            kind.accepts_io(IoDirection::Output),
            "an action, a task, an HTTP endpoint or an HTTP call",
        ),
        "schedule" | "recurrence" => (kind == SystemKind::Task, "a task"),
        "http_method" | "route" => (kind.has_route(), "an HTTP endpoint or an HTTP call"),
        "destination" => (
            kind.has_destination(),
            "a file, a message or a notification",
        ),
        _ => (kind == SystemKind::Reference, "a reference"),
    };
    if accepted {
        return Ok(());
    }
    let label = system_kind_label(kind);
    let article = if label.starts_with(['a', 'e', 'H']) {
        "an"
    } else {
        "a"
    };
    // Là où un point de sortie range ce que l'IA voulait dire.
    let advice = match field {
        "destination" if kind == SystemKind::HttpCall => {
            "Put the address it calls in \"route\".".to_owned()
        }
        "http_method" | "route" if kind.has_destination() => format!(
            "Say where the {label} goes in \"destination\"; if the program sends an HTTP request \
             and reads the response, use the kind \"http_call\"."
        ),
        "output" | "outputs" if kind.has_destination() => format!(
            "A {label} leaves without a response: describe its content in \"input\" or as typed \
             inputs. If a response is expected, use the kind \"http_call\"."
        ),
        _ => "Give the right \"kind\", or leave this field out.".to_owned(),
    };
    Err(format!(
        "\"{field}\" only applies to {owners}, not to {article} {label}. {advice}"
    ))
}

/// Un schéma (`https:`, `mailto:`) fait une URL ; `C:` est une lettre de lecteur.
fn has_url_scheme(target: &str) -> bool {
    target.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    })
}

// --- Métadonnées ---

/// Choix d'un champ ; ceux qui gardent leur libellé gardent leur identifiant, donc leurs valeurs.
fn metadata_kind_from_choices(
    labels: &[String],
    known: &[MetadataOption],
) -> ResultForAi<MetadataKind> {
    if labels.is_empty() {
        return Ok(MetadataKind::FreeText);
    }
    let mut options: Vec<MetadataOption> = Vec::new();
    for label in labels {
        if options.iter().any(|o| o.label == *label) {
            return Err(format!("the choice \"{label}\" is listed twice."));
        }
        let same = known.iter().find(|o| o.label == *label);
        options.push(same.cloned().unwrap_or_else(|| MetadataOption {
            id: MetadataOptionId::new(),
            label: label.clone(),
        }));
    }
    Ok(MetadataKind::Enumeration(options))
}

/// Renomme des choix, puis remplace la liste si `labels` est donné.
fn updated_metadata_kind(
    current: MetadataKind,
    labels: Option<Vec<String>>,
    renames: &BTreeMap<String, String>,
) -> ResultForAi<MetadataKind> {
    let mut known = match current {
        MetadataKind::FreeText => Vec::new(),
        MetadataKind::Enumeration(options) => options,
    };
    if let Some(unknown) = renames
        .keys()
        .find(|old| !known.iter().any(|o| o.label == **old))
    {
        return Err(format!("no choice is labelled \"{unknown}\"."));
    }
    for option in &mut known {
        if let Some(label) = renames.get(&option.label) {
            option.label.clone_from(label);
        }
    }
    let labels = labels.unwrap_or_else(|| known.iter().map(|o| o.label.clone()).collect());
    metadata_kind_from_choices(&labels, &known)
}

fn metadata_content(field: &MetadataField, value: &str) -> ResultForAi<MetadataContent> {
    let MetadataKind::Enumeration(options) = &field.kind else {
        return Ok(MetadataContent::Text(value.to_owned()));
    };
    let exact = options.iter().find(|o| o.label == value);
    let lowercase = value.trim().to_lowercase();
    let close = || options.iter().find(|o| o.label.to_lowercase() == lowercase);
    if let Some(option) = exact.or_else(close) {
        return Ok(MetadataContent::Option(option.id));
    }
    let choices: Vec<_> = options.iter().map(|o| quoted(&o.label)).collect();
    Err(format!(
        "{} is not a choice of {}. Choices: {}.",
        quoted(value),
        quoted(&field.name),
        choices.join(", ")
    ))
}

/// Erreur du cœur, avec la marche à suivre.
pub fn explain_command_error(project: &Project, error: &CommandError) -> String {
    match error {
        CommandError::NotFound(id) => format!(
            "the {} does not exist (anymore). Call get_overview for the current state.",
            describe_entity(project, *id)
        ),
        CommandError::RootIsFixed => "the root system is the project itself: it can be renamed, \
                                      described, commented and linked, but not moved, deleted or \
                                      given another kind than \"standard\"."
            .into(),
        CommandError::KindNotAllowedHere => "this kind of node is not allowed here. The root, \
             standard systems and applications contain anything; an external system contains only \
             actions; actions, entry points (tasks, HTTP endpoints), exit points (HTTP calls, \
             files, messages, notifications) and references contain nothing (no system, class or \
             metadata field for a reference). Classes only go in the root, a standard system or \
             an application; inputs and outputs only in an action, an entry point or an exit \
             point, and a file, a message or a notification has no output. A node that has content cannot become one that does not accept it: move \
             or delete that content first."
            .into(),
        CommandError::InvalidReference => "a reference needs a \"target\": an existing system \
             other than the root and other than a reference. Only a reference has a target, and a \
             system that is itself referenced cannot become a reference."
            .into(),
        CommandError::ReferenceAboveTarget => "a reference cannot be placed in the system that \
             contains its target, nor in one of that system's ancestors: the target is already \
             visible there. Put the reference in the graph that needs it: another branch, or \
             inside the target."
            .into(),
        CommandError::ReferenceNotAnEndpoint => "a reference cannot be the end of a dependency: \
             name the system it stands for instead."
            .into(),
        CommandError::TypeTooDeep => format!(
            "types cannot be nested more than {MAX_TYPE_DEPTH} levels deep. Introduce a struct \
             for the inner part."
        ),
        CommandError::CyclicHierarchy => {
            "a system cannot be moved into itself or one of its descendants.".into()
        }
        CommandError::DependencyAcrossHierarchy => {
            "a system cannot depend on one of its ancestors or descendants: a system may already \
             use what it contains and what contains it."
                .into()
        }
        CommandError::TooDeep => format!(
            "systems cannot be nested more than {MAX_DEPTH} levels deep. Such a hierarchy is \
             hard to read: group by responsibility on a few levels, with systems side by side."
        ),
        CommandError::DuplicateDependency => {
            "this dependency already exists; use update_dependency to describe it.".into()
        }
        CommandError::SelfImplementation => "a class, an interface or a trait cannot implement or \
             extend itself, even through another one: remove one of the \"implements\" of the loop."
            .into(),
        CommandError::NotLinkable => "\"linked\" only takes actions and other systems, attributes \
             and methods."
            .into(),
        other => format!("{other}."),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::refs::tests::shop;
    use serde_json::{Value, json};

    /// Le projet après ces opérations, pour les tests des autres modules.
    pub fn after(project: &Project, ops: Value) -> Project {
        run(project, ops).0
    }

    /// Une application, ses points d'entrée, un système externe et une référence.
    pub fn with_kinds() -> Project {
        kinds().0
    }

    fn parsed(ops: &Value) -> Vec<(String, Operation)> {
        let raw = ops.as_array().unwrap();
        let names = raw.iter().map(operation_name);
        names.zip(parse_operations(raw).unwrap()).collect()
    }

    fn plan(
        project: &Project,
        operations: &[(String, Operation)],
    ) -> Result<CommitPlan, OperationError> {
        plan_operations(project, operations, true)
    }

    fn error(project: &Project, ops: Value) -> String {
        plan(project, &parsed(&ops)).unwrap_err().to_string()
    }

    /// Calcule le plan et vérifie que ses changements, appliqués à l'original, y mènent bien.
    fn run(project: &Project, ops: Value) -> (Project, CommitPlan) {
        let plan = plan(project, &parsed(&ops)).unwrap();
        let mut replayed = project.clone();
        replayed.apply(&plan.changes);
        assert_eq!(replayed, plan.after);
        replayed.apply(&plan.changes.inverse());
        assert_eq!(&replayed, project);
        (plan.after.clone(), plan)
    }

    fn position(project: &Project, path: &str) -> Position {
        match project.entity(get(project, path)) {
            Some(Entity::System(s)) => s.position,
            _ => panic!("{path}"),
        }
    }

    #[test]
    fn actions_are_placed_in_the_order_they_happen() {
        let (p, _) = run(
            &shop(),
            json!([
                {"op": "create_system", "ref": "app", "name": "Extractor", "kind": "application"},
                {"op": "create_system", "ref": "run", "parent": "$app", "kind": "action",
                 "name": "Extract"},
                {"op": "create_system", "ref": "find", "parent": "$app", "kind": "action",
                 "name": "Find"},
                {"op": "create_system", "ref": "read", "parent": "$app", "kind": "action",
                 "name": "Read"},
                {"op": "create_system", "ref": "csv", "parent": "$app", "kind": "file",
                 "name": "Csv"},
                // Déclarées dans le désordre : c'est la création des étapes qui compte.
                {"op": "create_dependency", "from": "$run", "to": "$csv"},
                {"op": "create_dependency", "from": "$run", "to": "$read"},
                {"op": "create_dependency", "from": "$run", "to": "$find"},
            ]),
        );
        let at = |name: &str| position(&p, &format!("Extractor/{name}"));
        assert!(at("Extract").x < at("Find").x);
        assert!(at("Find").x < at("Read").x && at("Read").x < at("Csv").x);
        assert!(at("Find").y == at("Read").y && at("Read").y == at("Csv").y);

        // Une étape ajoutée ou déplacée ensuite se range derrière celle qu'on nomme.
        let ops = json!([
            {"op": "create_system", "parent": "Extractor", "kind": "action", "name": "Send",
             "after": "Extractor/Csv"},
            {"op": "update_system", "target": "Extractor/Find", "after": "Send"},
        ]);
        let (q, _) = run(&p, ops);
        let at = |name: &str| position(&q, &format!("Extractor/{name}"));
        assert!(at("Csv").x < at("Send").x && at("Send").x < at("Find").x);
        assert_eq!((at("Send").y, at("Find").y), (at("Csv").y, at("Csv").y));
        assert_eq!(at("Read"), position(&p, "Extractor/Read"));

        for before in ["Billing", "Extractor/Read", "/"] {
            let ops = json!([{"op": "update_system", "target": "Extractor/Read", "after": before}]);
            let e = error(&p, ops);
            assert!(e.contains("another node of the same parent"), "{e}");
        }
    }

    #[test]
    fn nesting_too_deep_is_refused_with_advice() {
        let mut ops = vec![json!({"op": "create_system", "ref": "s0", "name": "S"})];
        ops.extend((1..=MAX_DEPTH).map(|i| {
            json!({"op": "create_system", "ref": format!("s{i}"), "name": "S",
                   "parent": format!("$s{}", i - 1)})
        }));
        let e = error(&shop(), ops.into());
        assert!(e.contains("64 levels") && e.contains("side by side"), "{e}");
    }

    fn get(project: &Project, path: &str) -> EntityId {
        resolve_reference(project, &Aliases::new(), path, &Kind::ALL).unwrap()
    }

    fn attribute(project: &Project, path: &str) -> Attribute {
        match project.entity(get(project, path)) {
            Some(Entity::Attribute(a)) => a,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn builds_an_architecture_with_aliases_and_forward_types() {
        let (p, plan) = run(
            &Project::new("Shop"),
            json!([
                {"op": "create_system", "ref": "orders", "name": "Orders"},
                {"op": "create_system", "ref": "people", "name": "People"},
                {"op": "create_class", "ref": "order", "system": "$orders", "name": "Order",
                 "attributes": [{"name": "buyer", "type": {"class": "$person"}, "passing": "reference"}],
                 "methods": [{"name": "pay",
                    "parameters": [{"name": "amount", "type": "Money"}],
                    "returns": {"type": {"class": "People/Person"}}}]},
                {"op": "create_class", "ref": "person", "system": "$people", "name": "Person"},
            ]),
        );
        let buyer = attribute(&p, "Orders/Order/buyer");
        let EntityId::Class(person) = get(&p, "People/Person") else {
            panic!()
        };
        assert_eq!(buyer.spec.ty, TypeRef::Class(person));
        assert_eq!(buyer.spec.passing, Passing::Reference);
        let dependency = get(&p, "Orders -> People");
        assert!(plan.created.iter().all(|c| c.id != dependency));
        assert_eq!(plan.created[0].alias.as_deref(), Some("orders"));
        assert_eq!(plan.created.len(), 7);
        assert_eq!(p.class_member_type_uses().count(), 2);
    }

    #[test]
    fn an_explicit_dependency_prevents_the_automatic_one() {
        let (p, _) = run(
            &shop(),
            json!([
                {"op": "create_attribute", "class": "Price", "name": "from",
                 "type": {"class": "Invoice"}},
                {"op": "create_dependency", "from": "Catalog", "to": "Billing",
                 "description": "origin"},
            ]),
        );
        let all: Vec<_> = p.dependencies().map(|d| &d.description[..]).collect();
        assert_eq!(all, ["prices", "origin"]);
    }

    #[test]
    fn updates_only_touch_the_given_fields() {
        let before = shop();
        let (p, _) = run(
            &before,
            json!([
                {"op": "update_attribute", "target": "Invoice/total", "type": "u64"},
                {"op": "update_attribute", "target": "Invoice/total", "description": "cents"},
                {"op": "update_system", "target": "Billing", "name": "Invoicing"},
            ]),
        );
        let total = attribute(&p, "Invoice/total");
        assert_eq!(total.name, "total");
        assert_eq!(total.description, "cents");
        assert_eq!(total.spec.ty, TypeRef::External("u64".into()));
        let EntityId::System(id) = get(&p, "Invoicing") else {
            panic!()
        };
        let expected = System {
            name: "Invoicing".into(),
            ..before.system(id).unwrap().clone()
        };
        assert_eq!(p.system(id), Some(&expected));
    }

    #[test]
    fn index_reorders_siblings() {
        let (p, _) = run(
            &shop(),
            json!([
                {"op": "create_parameter", "method": "Invoice/pay", "name": "to"},
                {"op": "create_parameter", "method": "Invoice/pay", "name": "when"},
                {"op": "update_parameter", "target": "Invoice/pay/when", "index": 0},
                {"op": "update_parameter", "target": "Invoice/pay/amount", "index": 99},
            ]),
        );
        let EntityId::Method(pay) = get(&p, "Invoice/pay") else {
            panic!()
        };
        let names: Vec<_> = p.parameters_of(pay).iter().map(|p| &p.name[..]).collect();
        assert_eq!(names, ["when", "to", "amount"]);
    }

    #[test]
    fn metadata_values_and_choices() {
        let (p, _) = run(
            &shop(),
            json!([
                {"op": "set_metadata", "system": "Billing", "field": "Layer", "value": "domain"},
                {"op": "update_metadata_field", "target": "Layer",
                 "rename_options": {"Domain": "Infra", "Infra": "Domain"}},
            ]),
        );
        let EntityId::System(billing) = get(&p, "Billing") else {
            panic!()
        };
        let field = p.fields_applicable_to(billing)[0];
        let MetadataKind::Enumeration(options) = &field.kind else {
            panic!()
        };
        let labels: Vec<_> = options.iter().map(|o| &o.label[..]).collect();
        assert_eq!(labels, ["Infra", "Domain"]);
        let value = p.metadata_value(billing, field.id).unwrap();
        assert_eq!(value.content, MetadataContent::Option(options[0].id));
    }

    #[test]
    fn own_metadata_is_filled_by_its_owner_only() {
        let (p, _) = run(
            &shop(),
            json!([
                {"op": "create_metadata_field", "owner": "Billing", "name": "Owner team",
                 "own": true},
                {"op": "set_metadata", "system": "Billing", "field": "Owner team",
                 "value": "Payments"},
            ]),
        );
        let EntityId::System(billing) = get(&p, "Billing") else {
            panic!()
        };
        let field = p.own_fields(billing)[0];
        assert_eq!(field.scope, MetadataScope::Own);
        let value = p.metadata_value(billing, field.id).unwrap();
        assert_eq!(value.content, MetadataContent::Text("Payments".into()));
        assert!(p.fields_transmitted_by(billing).is_empty());
        // Le passer au contenu efface la valeur du système lui-même.
        let (p, _) = run(
            &p,
            json!([{"op": "update_metadata_field", "target": "Billing/Owner team", "own": false}]),
        );
        assert!(p.own_fields(billing).is_empty());
        assert_eq!(
            p.metadata_values().filter(|v| v.system == billing).count(),
            0
        );
    }

    #[test]
    fn errors_name_the_operation_and_the_remedy() {
        let p = shop();
        let e = error(
            &p,
            json!([{"op": "create_system", "name": "A"}, {"op": "delete", "target": "/"}]),
        );
        assert!(
            e.contains("operations[1] (delete)") && e.contains("renamed"),
            "{e}"
        );
        let e = error(
            &p,
            json!([{"op": "create_dependency", "from": "Billing", "to": "Catalog"}]),
        );
        assert!(e.contains("update_dependency"), "{e}");
        let e = error(
            &p,
            json!([{"op": "set_metadata", "system": "Billing", "field": "Layer", "value": "UI"}]),
        );
        assert!(e.contains("\"Domain\", \"Infra\""), "{e}");
        let e = error(
            &p,
            json!([{"op": "set_metadata", "system": "/", "field": "Layer", "value": "Infra"}]),
        );
        assert!(e.contains("does not apply"), "{e}");
        let e = error(
            &p,
            json!([{"op": "create_attribute", "class": "Invoice", "name": "x",
                    "type": {"class": "$later"}}]),
        );
        assert!(e.contains("operations[0]") && e.contains("$later"), "{e}");
        let e = error(
            &p,
            json!([{"op": "create_system", "ref": "a", "name": "A"},
                   {"op": "create_system", "ref": "a", "name": "B"}]),
        );
        assert!(
            e.contains("operations[1]") && e.contains("already used"),
            "{e}"
        );
    }

    #[test]
    fn moving_a_system_out_creates_dependencies_that_can_be_described_at_once() {
        let (p, _) = run(
            &shop(),
            json!([
                {"op": "create_class", "system": "Billing/Common", "name": "Money"},
                {"op": "update_attribute", "target": "Invoice/total", "type": {"class": "Money"}},
            ]),
        );
        let (p, _) = run(
            &p,
            json!([
                {"op": "update_system", "target": "Billing/Common", "parent": "/"},
                {"op": "update_dependency", "target": "Billing -> /Common", "description": "money"},
            ]),
        );
        assert!(p.dependencies().any(|d| d.description == "money"));
    }

    #[test]
    fn a_typed_class_can_move() {
        let (p, _) = run(
            &shop(),
            json!([
                {"op": "create_system", "name": "Archive"},
                {"op": "create_attribute", "class": "Invoice", "name": "price",
                 "type": {"class": "Price"}},
                {"op": "update_class", "target": "Invoice", "system": "Archive"},
            ]),
        );
        assert_eq!(path_of(&p, get(&p, "Invoice")), "Archive/Invoice");
    }

    #[test]
    fn free_text_naming_a_class_is_reported() {
        let (_, plan) = run(
            &shop(),
            json!([{"op": "set_return", "method": "Invoice/pay", "type": "Price"}]),
        );
        assert!(plan.warnings[0].contains("{\"class\": \"Catalog/Common/Price\"}"));
    }

    #[test]
    fn new_nodes_are_placed_apart() {
        let (p, _) = run(
            &Project::new("P"),
            json!([
                {"op": "create_system", "name": "A"},
                {"op": "create_system", "name": "B"},
                {"op": "create_system", "name": "C"},
                {"op": "create_dependency", "from": "A", "to": "B"},
            ]),
        );
        let at = |n: &str| match p.entity(get(&p, n)) {
            Some(Entity::System(s)) => s.position,
            _ => panic!(),
        };
        assert!(at("A").x < at("B").x && at("A").y == at("B").y);
        assert!(at("C").y > at("A").y);
    }
    fn system(project: &Project, path: &str) -> System {
        match project.entity(get(project, path)) {
            Some(Entity::System(s)) => s,
            other => panic!("{other:?}"),
        }
    }

    /// Un projet avec une application, ses points d'entrée et un système externe.
    fn kinds() -> (Project, CommitPlan) {
        run(
            &shop(),
            json!([
                {"op": "create_system", "ref": "app", "name": "Backend", "kind": "application",
                 "comment": "Runs on **one** server.\nNo cluster.",
                 "links": [{"target": "https://wiki/backend", "label": "Wiki"},
                           {"target": "docs/backend.md"}]},
                {"op": "create_system", "parent": "$app", "name": "Get invoice",
                 "kind": "http_endpoint", "http_method": "get", "route": "/invoices/{id}",
                 "input": "The invoice id", "inputs": [{"name": "id", "type": "Uuid"}],
                 "outputs": [{"ref": "out", "name": "invoice", "type": {"class": "Invoice"},
                              "comment": "as stored"}]},
                {"op": "create_system", "parent": "$app", "name": "Purge", "kind": "task",
                 "schedule": "every night at 3 am", "recurrence": "every 5 minutes",
                 "output": "Nothing"},
                {"op": "create_system", "name": "Stripe", "kind": "external"},
                {"op": "create_system", "parent": "Stripe", "name": "Charge", "kind": "action"},
                {"op": "create_system", "parent": "Catalog", "name": "Billing",
                 "target": "/Billing"},
            ]),
        )
    }

    #[test]
    fn every_kind_of_node_with_its_own_fields() {
        let (p, plan) = kinds();
        assert_eq!(system(&p, "Backend").kind, SystemKind::Application);
        assert!(system(&p, "Backend").comment.contains("No cluster"));
        let links = system(&p, "Backend").links;
        assert_eq!(links[0].kind, LinkKind::Url);
        assert_eq!(links[0].label, "Wiki");
        assert_eq!(links[1].kind, LinkKind::LocalPath);
        let endpoint = system(&p, "Backend/Get invoice");
        assert_eq!(endpoint.kind, SystemKind::HttpEndpoint);
        assert_eq!(
            (endpoint.http_method, &endpoint.route[..]),
            (HttpMethod::Get, "/invoices/{id}")
        );
        assert_eq!(endpoint.input, "The invoice id");
        let outputs = p.io_values(endpoint.id, IoDirection::Output);
        let EntityId::Class(invoice) = get(&p, "Billing/Invoice") else {
            panic!()
        };
        assert_eq!(outputs[0].spec.ty, TypeRef::Class(invoice));
        assert_eq!(outputs[0].comment, "as stored");
        assert_eq!(p.io_values(endpoint.id, IoDirection::Input)[0].name, "id");
        // Utiliser une classe d'ailleurs crée la dépendance, comme pour un attribut.
        assert!(p.dependencies().any(|d| d.from == endpoint.id));
        let purge = system(&p, "Purge");
        assert_eq!(purge.schedule, "every night at 3 am");
        assert_eq!(purge.recurrence, "every 5 minutes");
        assert_eq!(system(&p, "Stripe/Charge").kind, SystemKind::Action);
        let reference = system(&p, "Catalog/Billing");
        assert_eq!(reference.kind, SystemKind::Reference);
        assert_eq!(reference.target, Some(system(&p, "/Billing").id));
        assert!(
            plan.created
                .iter()
                .any(|c| c.alias.as_deref() == Some("out"))
        );
        // Une entrée ou sortie se désigne par son chemin.
        let path = path_of(&p, get(&p, "Get invoice/invoice"));
        assert_eq!(path, "Backend/Get invoice/invoice");
    }

    #[test]
    fn fields_of_another_kind_are_refused_not_dropped() {
        let p = shop();
        for (op, field) in [
            (
                json!({"op": "create_system", "name": "A", "schedule": "daily"}),
                "\"schedule\"",
            ),
            (
                json!({"op": "create_system", "name": "A", "kind": "task", "route": "/a"}),
                "\"route\"",
            ),
            (
                json!({"op": "create_system", "name": "A", "kind": "application",
                    "inputs": [{"name": "x"}]}),
                "\"inputs\"",
            ),
            (
                json!({"op": "create_system", "name": "A", "kind": "action", "target": "Billing"}),
                "\"target\"",
            ),
            (
                json!({"op": "update_system", "target": "Billing", "http_method": "POST"}),
                "\"http_method\"",
            ),
            (
                json!({"op": "create_io_value", "owner": "Billing", "direction": "input",
                    "name": "x"}),
                "inputs and outputs",
            ),
        ] {
            let e = error(&p, json!([op]));
            assert!(e.contains(field) && e.contains("only applies"), "{e}");
        }
    }

    /// Une application et ses quatre points de sortie.
    pub fn with_exits() -> Project {
        after(
            &shop(),
            json!([
                {"op": "create_system", "ref": "app", "name": "Backend", "kind": "application"},
                {"op": "create_system", "ref": "pay", "name": "Stripe", "kind": "external"},
                {"op": "create_system", "ref": "call", "parent": "$app", "name": "Charge card",
                 "kind": "http_call", "http_method": "POST",
                 "route": "https://api.stripe.com/v1/charges", "input": "The card",
                 "inputs": [{"name": "amount", "type": "u64"}], "output": "The payment",
                 "outputs": [{"name": "id", "type": "String"}]},
                {"op": "create_dependency", "from": "$call", "to": "$pay"},
                {"op": "create_system", "parent": "$app", "name": "Invoice PDF", "kind": "file",
                 "destination": "invoices/{month}.pdf",
                 "inputs": [{"name": "invoice", "type": {"class": "Invoice"}}]},
                {"op": "create_system", "parent": "$app", "name": "Order paid", "kind": "message",
                 "destination": "orders.paid", "input": "The order id"},
                {"op": "create_system", "parent": "$app", "name": "Receipt",
                 "kind": "notification"},
            ]),
        )
    }

    #[test]
    fn exit_points_have_an_address_or_a_destination() {
        let p = with_exits();
        let call = system(&p, "Backend/Charge card");
        assert_eq!(call.kind, SystemKind::HttpCall);
        assert_eq!(call.http_method, HttpMethod::Post);
        assert_eq!(call.route, "https://api.stripe.com/v1/charges");
        assert_eq!(p.io_values(call.id, IoDirection::Output)[0].name, "id");
        let file = system(&p, "Invoice PDF");
        assert_eq!(file.kind, SystemKind::File);
        assert_eq!(file.destination, "invoices/{month}.pdf");
        assert_eq!(system(&p, "Order paid").kind, SystemKind::Message);
        assert_eq!(system(&p, "Receipt").kind, SystemKind::Notification);
        let q = after(
            &p,
            json!([{"op": "update_system", "target": "Receipt", "destination": "email, buyer"}]),
        );
        assert_eq!(system(&q, "Receipt").destination, "email, buyer");
    }

    #[test]
    fn a_field_misplaced_on_an_exit_point_says_where_it_goes() {
        let p = with_exits();
        let new = |kind: &str, field: &str, value: Value| {
            let mut op = json!({"op": "create_system", "name": "A", "kind": kind});
            op[field] = value;
            op
        };
        for (op, field, advice) in [
            (
                new("http_call", "destination", json!("https://a")),
                "\"destination\"",
                "in \"route\"",
            ),
            (
                new("file", "route", json!("/a")),
                "\"route\"",
                "in \"destination\"",
            ),
            (
                new("message", "http_method", json!("POST")),
                "\"http_method\"",
                "in \"destination\"",
            ),
            (
                new("file", "output", json!("ok")),
                "\"output\"",
                "in \"input\"",
            ),
            (
                new("notification", "outputs", json!([{"name": "x"}])),
                "\"outputs\"",
                "in \"input\"",
            ),
            (
                new("standard", "destination", json!("a.txt")),
                "\"destination\"",
                "a file, a message or a notification",
            ),
            (
                json!({"op": "create_io_value", "owner": "Invoice PDF", "direction": "output",
                       "name": "x"}),
                "\"outputs\"",
                "in \"input\"",
            ),
            (
                json!({"op": "update_io_value", "target": "Invoice PDF/invoice",
                       "direction": "output"}),
                "\"outputs\"",
                "in \"input\"",
            ),
        ] {
            let e = error(&p, json!([op]));
            for expected in [field, advice, "only applies"] {
                assert!(e.contains(expected), "{expected}: {e}");
            }
        }
        let e = error(&p, json!([new("http_call", "destination", json!("x"))]));
        assert!(e.contains("not to an HTTP call"), "{e}");
    }

    #[test]
    fn changing_the_kind_of_an_exit_point_reports_what_is_lost() {
        let p = with_exits();
        let to_file = json!([{"op": "update_system", "target": "Charge card", "kind": "file",
                              "destination": "charges.csv"}]);
        let (q, plan) = run(&p, to_file);
        let file = system(&q, "Charge card");
        assert_eq!(file.destination, "charges.csv");
        assert_eq!((&file.input[..], &file.output[..]), ("The card", ""));
        assert!(q.io_values(file.id, IoDirection::Output).is_empty());
        assert_eq!(q.io_values(file.id, IoDirection::Input).len(), 1);
        let warnings = plan.warnings.join("\n");
        assert!(
            warnings.contains("output, http_method, route"),
            "{warnings}"
        );
        let to_call = json!([{"op": "update_system", "target": "Order paid", "kind": "http_call"}]);
        let warnings = run(&p, to_call).1.warnings.join("\n");
        assert!(warnings.contains("destination"), "{warnings}");
        // D'un fichier à un message, la destination reste.
        let same = json!([{"op": "update_system", "target": "Invoice PDF", "kind": "message"}]);
        let (q, plan) = run(&p, same);
        assert_eq!(
            system(&q, "Invoice PDF").destination,
            "invoices/{month}.pdf"
        );
        assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    }

    #[test]
    fn new_rules_of_the_core_are_explained() {
        let (p, _) = kinds();
        let cases = [
            (
                json!({"op": "create_system", "parent": "Stripe", "name": "Sub"}),
                "external system contains only",
            ),
            (
                json!({"op": "create_class", "system": "Purge", "name": "C"}),
                "Classes only go",
            ),
            (
                json!({"op": "create_system", "name": "R", "kind": "reference"}),
                "needs a \"target\"",
            ),
            (
                json!({"op": "create_system", "name": "R", "target": "Billing"}),
                "nor in one of that",
            ),
            (
                json!({"op": "update_system", "target": "/", "kind": "application"}),
                "\"standard\"",
            ),
        ];
        for (op, expected) in cases {
            let e = error(&p, json!([op]));
            assert!(e.contains(expected), "{e}");
        }
        let deep = (0..MAX_TYPE_DEPTH).fold(json!("u8"), |t, _| json!({"list": t}));
        let e = error(
            &p,
            json!([{"op": "create_attribute", "class": "Invoice", "name": "x", "type": deep}]),
        );
        assert!(e.contains("struct"), "{e}");
    }

    #[test]
    fn a_dependency_given_on_a_reference_goes_to_its_target() {
        let (p, _) = kinds();
        let (p, _) = run(
            &p,
            json!([{"op": "create_dependency", "from": "Backend", "to": "Catalog/Billing",
                    "description": "invoices"}]),
        );
        let billing = system(&p, "/Billing").id;
        let backend = system(&p, "Backend").id;
        assert!(
            p.dependencies()
                .any(|d| (d.from, d.to) == (backend, billing))
        );
        // Le chemin par la référence la retrouve aussi.
        assert!(matches!(
            get(&p, "Backend -> Catalog/Billing"),
            EntityId::Dependency(_)
        ));
    }

    #[test]
    fn collections_link_their_classes_at_any_depth() {
        let (p, plan) = run(
            &shop(),
            json!([
                {"op": "create_attribute", "class": "Invoice", "name": "lines",
                 "type": {"map": {"key": "String", "value": {"list": {"class": "$line"}}}}},
                {"op": "create_class", "ref": "line", "system": "Billing", "name": "Line",
                 "kind": "struct"},
                {"op": "create_class", "system": "Billing", "name": "Status",
                 "kind": "enumeration", "variants": [{"name": "Paid"},
                 {"name": "Late", "type": "Days", "comment": "since the due date"}],
                 "attributes_exhaustive": true},
            ]),
        );
        let EntityId::Class(line) = get(&p, "Billing/Line") else {
            panic!()
        };
        let expected = TypeRef::Map(
            Box::new(TypeRef::External("String".into())),
            Box::new(TypeRef::List(Box::new(TypeRef::Class(line)))),
        );
        assert_eq!(attribute(&p, "Invoice/lines").spec.ty, expected);
        assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
        let EntityId::Class(status) = get(&p, "Billing/Status") else {
            panic!()
        };
        assert_eq!(p.class(status).unwrap().kind, ClassKind::Enumeration);
        assert_eq!(attribute(&p, "Status/Late").comment, "since the due date");
        assert_eq!(p.class(line).unwrap().kind, ClassKind::Struct);
    }

    #[test]
    fn a_class_implements_an_interface_created_later_in_the_call() {
        let ops = json!([
            {"op": "create_class", "ref": "order", "system": "Billing", "name": "Order",
             "implements": [{"class": "$payable"}, "Dated", "Iterator", ""]},
            {"op": "create_class", "ref": "payable", "system": "Catalog", "name": "Payable",
             "kind": "interface", "methods": [{"name": "pay"}]},
            {"op": "create_class", "system": "Billing", "name": "Dated", "kind": "trait"},
        ]);
        let (p, plan) = run(&shop(), ops);
        let class = |path| match get(&p, path) {
            EntityId::Class(id) => p.class(id).unwrap(),
            _ => panic!(),
        };
        let (payable, dated) = (class("Payable"), class("Dated"));
        assert_eq!(
            (payable.kind, dated.kind),
            (ClassKind::Interface, ClassKind::Trait)
        );
        let expected = [
            TypeRef::Class(payable.id),
            TypeRef::Class(dated.id),
            TypeRef::External("Iterator".into()),
        ];
        assert_eq!(class("Order").implements, expected);
        assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
        get(&p, "Billing -> Catalog");

        let ops = json!([{"op": "update_class", "target": "Dated", "implements": ["Order"]}]);
        let e = error(&p, ops);
        assert!(e.contains("cannot implement or extend itself"), "{e}");
        let ops = json!([{"op": "update_class", "target": "Order", "implements": []}]);
        let (p, _) = run(&p, ops);
        let EntityId::Class(order) = get(&p, "Order") else {
            panic!()
        };
        assert!(p.class(order).unwrap().implements.is_empty());
    }

    #[test]
    fn a_dependency_names_the_elements_it_is_about() {
        let (p, _) = run(
            &shop(),
            json!([
                {"op": "create_system", "ref": "find", "parent": "Catalog", "name": "Find a product",
                 "kind": "action"},
                {"op": "create_dependency", "from": "Catalog", "to": "Billing",
                 "linked": ["$find", "Invoice/total", "Catalog"]},
            ]),
        );
        let linked = |p: &Project| match get(p, "Catalog -> Billing") {
            EntityId::Dependency(id) => p.dependency(id).unwrap().linked.clone(),
            _ => panic!(),
        };
        let expected = [get(&p, "Find a product"), get(&p, "Invoice/total")];
        assert_eq!(BTreeSet::from_iter(linked(&p)), BTreeSet::from(expected));

        let update = |linked: Value| json!([{"op": "update_dependency", "target": "Catalog -> Billing", "linked": linked}]);
        let e = error(&p, update(json!(["/"])));
        assert!(e.contains("neither inside"), "{e}");
        let (p, _) = run(&p, update(json!(["Invoice/pay"])));
        assert_eq!(linked(&p), [get(&p, "Invoice/pay")]);
    }

    #[test]
    fn comments_and_links_are_updated_and_links_keep_their_ids() {
        let (p, _) = kinds();
        let before = system(&p, "Backend").links;
        let (p, _) = run(
            &p,
            json!([
                {"op": "update_system", "target": "Backend", "comment": "Two servers.",
                 "links": [{"target": "docs/backend.md", "label": "Notes"}]},
                {"op": "update_class", "target": "Invoice", "kind": "struct", "comment": "c",
                 "links": [{"target": "https://x"}]},
                {"op": "update_attribute", "target": "Invoice/total", "comment": "cents"},
                {"op": "update_method", "target": "Invoice/pay", "comment": "once"},
                {"op": "update_parameter", "target": "Invoice/pay/amount", "comment": "> 0"},
                {"op": "set_return", "method": "Invoice/pay", "comment": "receipt"},
            ]),
        );
        let after = system(&p, "Backend");
        assert_eq!(after.comment, "Two servers.");
        assert_eq!(after.links.len(), 1);
        assert_eq!(after.links[0].id, before[1].id);
        assert_eq!(after.links[0].label, "Notes");
        let EntityId::Class(invoice) = get(&p, "Billing/Invoice") else {
            panic!()
        };
        let invoice = p.class(invoice).unwrap();
        assert_eq!(
            (invoice.kind, &invoice.comment[..]),
            (ClassKind::Struct, "c")
        );
        assert_eq!(attribute(&p, "Invoice/total").comment, "cents");
        let EntityId::Method(pay) = get(&p, "Invoice/pay") else {
            panic!()
        };
        assert_eq!(p.method(pay).unwrap().comment, "once");
        assert_eq!(p.parameters_of(pay)[0].comment, "> 0");
        assert_eq!(p.return_value(pay).unwrap().comment, "receipt");
    }

    #[test]
    fn local_paths_need_a_project_file() {
        let ops = parsed(&json!([{"op": "update_system", "target": "Billing",
                                   "links": [{"target": "docs/a.md"}]}]));
        let e = plan_operations(&shop(), &ops, false)
            .unwrap_err()
            .to_string();
        assert!(e.contains("URL"), "{e}");
        let ops = parsed(&json!([{"op": "update_system", "target": "Billing",
                                   "links": [{"target": "https://a"}]}]));
        assert!(plan_operations(&shop(), &ops, false).is_ok());
    }

    #[test]
    fn io_values_are_updated_moved_and_reordered() {
        let (p, _) = kinds();
        let (p, _) = run(
            &p,
            json!([
                {"op": "create_io_value", "owner": "Get invoice", "direction": "input",
                 "name": "lang", "type": {"list": "String"}},
                {"op": "update_io_value", "target": "Get invoice/lang", "index": 0,
                 "description": "accepted languages"},
                {"op": "update_io_value", "target": "Get invoice/invoice", "direction": "input"},
            ]),
        );
        let endpoint = system(&p, "Get invoice").id;
        let names: Vec<_> = p
            .io_values(endpoint, IoDirection::Input)
            .iter()
            .map(|v| &v.name[..])
            .collect();
        assert_eq!(names, ["lang", "id", "invoice"]);
        assert!(p.io_values(endpoint, IoDirection::Output).is_empty());
    }

    #[test]
    fn changing_the_kind_reports_the_cleared_fields() {
        let (p, _) = kinds();
        let (_, plan) = run(
            &p,
            json!([{"op": "update_system", "target": "Purge", "kind": "action"}]),
        );
        assert!(
            plan.warnings[0].contains("schedule, recurrence"),
            "{:?}",
            plan.warnings
        );
    }
}

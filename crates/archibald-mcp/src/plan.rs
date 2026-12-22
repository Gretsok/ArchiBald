//! Des opérations demandées par l'IA aux commandes du cœur.
//!
//! Le plan est calculé sur une copie du projet où chaque commande est exécutée aussitôt : une
//! opération voit l'effet des précédentes et une erreur désigne la fautive. Les changements obtenus,
//! mis bout à bout, forment un seul [`ChangeSet`] à écrire, donc une seule étape indivisible.
//! Rejouer les commandes en un `Command::Batch` donnerait d'autres identifiants aux dépendances
//! créées d'office, que des opérations suivantes peuvent viser.

use crate::{
    ops::*,
    placement,
    refs::{Aliases, Kind, describe_entity, path_of, resolve, system_kind_label},
    text::quoted,
};
use archibald_core::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub struct Plan {
    /// Le projet une fois le plan appliqué.
    pub after: Project,
    pub changes: ChangeSet,
    /// Entités créées à la demande de l'IA, dans l'ordre.
    pub created: Vec<Created>,
    /// Éléments dont l'IA a explicitement demandé la suppression.
    pub deleted: BTreeSet<EntityId>,
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub struct Created {
    pub operation: usize,
    pub alias: Option<String>,
    pub id: EntityId,
}

/// `operations` : chaque opération avec son nom, rappelé dans les erreurs.
#[cfg(test)]
pub fn plan(project: &Project, operations: &[(String, Operation)]) -> Result<Plan, OpError> {
    plan_with(project, operations, true)
}

/// `local_paths` : faux pour un projet sans fichier (PostgreSQL), où un chemin local ne mène nulle
/// part.
pub fn plan_with(
    project: &Project,
    operations: &[(String, Operation)],
    local_paths: bool,
) -> Result<Plan, OpError> {
    let at = |index: usize, message| OpError {
        index,
        op: operations[index].0.clone(),
        message,
    };
    let mut planner = Planner::new(project);
    planner.local_paths = local_paths;
    for (index, (_, operation)) in operations.iter().enumerate() {
        planner.index = index;
        planner.run(operation).map_err(|e| at(index, e))?;
    }
    planner.link_types().map_err(|(index, e)| at(index, e))?;
    planner.place_nodes();
    Ok(Plan {
        after: planner.scratch.project().clone(),
        changes: planner.changes,
        created: planner.created,
        deleted: planner.deleted,
        warnings: planner.warnings,
    })
}

struct Planner {
    index: usize,
    scratch: Workspace,
    changes: ChangeSet,
    aliases: Aliases,
    /// Types qui visent une classe, même au fond d'une collection, posés à la fin : la classe peut
    /// être créée plus loin dans l'appel, et les dépendances déclarées explicitement évitent alors
    /// d'en créer d'office.
    class_types: BTreeMap<EntityId, (usize, TypeInput)>,
    /// Les chemins locaux n'ont de sens qu'à côté d'un fichier de projet (SQLite).
    local_paths: bool,
    /// Types en texte libre, pour signaler ceux qui portent le nom d'une classe du projet.
    text_types: Vec<(usize, String)>,
    to_place: BTreeSet<NodeId>,
    created: Vec<Created>,
    deleted: BTreeSet<EntityId>,
    warnings: Vec<String>,
}

type Outcome<T = ()> = Result<T, String>;

fn set<T: Clone>(target: &mut T, value: &Option<T>) {
    if let Some(value) = value {
        target.clone_from(value);
    }
}

fn passing_of(input: PassingInput) -> Passing {
    match input {
        PassingInput::Unspecified => Passing::Unspecified,
        PassingInput::Copy => Passing::Copy,
        PassingInput::Reference => Passing::Reference,
    }
}

/// Le rang suivant, sans déborder si un rang extrême vient d'ailleurs.
fn scope_of(own: bool) -> MetadataScope {
    match own {
        true => MetadataScope::Own,
        false => MetadataScope::Descendants,
    }
}

fn next_order(orders: impl Iterator<Item = i32>) -> i32 {
    orders.max().map_or(0, |o| o.saturating_add(1))
}

/// Entité attendue par une opération ; `resolve` a déjà vérifié le genre.
macro_rules! entity {
    ($self:ident, $target:expr, $kind:ident) => {
        match $self.entity($target, Kind::$kind)? {
            Entity::$kind(e) => e,
            _ => return Err(format!("\"{}\" has an unexpected kind.", $target)),
        }
    };
}

macro_rules! typed_id {
    ($self:ident, $target:expr, $kind:ident) => {
        match resolve($self.project(), &$self.aliases, $target, &[Kind::$kind])? {
            EntityId::$kind(id) => id,
            _ => return Err(format!("\"{}\" has an unexpected kind.", $target)),
        }
    };
}

impl Planner {
    fn new(project: &Project) -> Self {
        Self {
            index: 0,
            scratch: Workspace::new(project.clone()),
            changes: ChangeSet::default(),
            aliases: Aliases::new(),
            class_types: BTreeMap::new(),
            local_paths: true,
            text_types: Vec::new(),
            to_place: BTreeSet::new(),
            created: Vec::new(),
            deleted: BTreeSet::new(),
            warnings: Vec::new(),
        }
    }

    fn project(&self) -> &Project {
        self.scratch.project()
    }

    fn execute(&mut self, command: Command) -> Outcome {
        match self.scratch.execute(command) {
            Ok(changes) => {
                self.changes.0.extend(changes.0);
                Ok(())
            }
            Err(e) => Err(explain(self.project(), &e)),
        }
    }

    /// Copie de l'entité visée, à modifier puis à renvoyer dans [`Command::Update`].
    fn entity(&self, reference: &str, kind: Kind) -> Outcome<Entity> {
        let id = resolve(self.project(), &self.aliases, reference, &[kind])?;
        let entity = self.project().get(id);
        entity.ok_or_else(|| format!("\"{reference}\" no longer exists."))
    }

    fn system(&self, reference: &str) -> Outcome<SystemId> {
        Ok(typed_id!(self, reference, System))
    }

    // --- Créations ---

    fn create(&mut self, alias: &Option<String>, entity: Entity) -> Outcome {
        let id = entity.id();
        self.execute(Command::Create(entity))?;
        let alias = alias
            .as_ref()
            .map(|a| a.trim().trim_start_matches('$').to_owned());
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
        self.created.push(Created {
            operation: self.index,
            alias,
            id,
        });
        Ok(())
    }

    /// Nouveau type. Un type « classe » est retenu pour la fin du plan ; le type actuel reste en
    /// attendant.
    fn spec(
        &mut self,
        id: EntityId,
        ty: &Option<TypeInput>,
        passing: Option<PassingInput>,
        mut spec: TypeSpec,
    ) -> TypeSpec {
        match ty {
            None => {}
            Some(ty) if !ty.class_references().is_empty() => {
                self.class_types.insert(id, (self.index, ty.clone()));
            }
            Some(ty) => {
                self.class_types.remove(&id);
                // Sans classe, la résolution ne peut pas échouer.
                spec.ty = self.type_ref(ty).unwrap_or_default();
            }
        }
        if let Some(passing) = passing {
            spec.passing = passing_of(passing);
        }
        spec
    }

    /// Le type demandé, classes résolues. Récursif : `serde_json` borne déjà la profondeur d'un
    /// texte reçu, et le cœur refuse au-delà de [`MAX_TYPE_DEPTH`].
    fn type_ref(&mut self, ty: &TypeInput) -> Outcome<TypeRef> {
        Ok(match ty {
            TypeInput::Text(text) => match text.trim() {
                "" => TypeRef::Unspecified,
                text => {
                    self.text_types.push((self.index, text.to_owned()));
                    TypeRef::External(text.to_owned())
                }
            },
            TypeInput::Class(c) => TypeRef::Class(typed_id!(self, &c.class, Class)),
            TypeInput::List(l) => TypeRef::List(Box::new(self.type_ref(&l.list)?)),
            TypeInput::Map(m) => TypeRef::Map(
                Box::new(self.type_ref(&m.map.key)?),
                Box::new(self.type_ref(&m.map.value)?),
            ),
        })
    }

    fn add_attribute(&mut self, class: ClassId, new: &NewAttribute) -> Outcome {
        let id = AttributeId::new();
        let typed = EntityId::Attribute(id);
        let attribute = Attribute {
            id,
            class,
            name: new.name.clone(),
            description: new.description.clone(),
            spec: self.spec(typed, &new.ty, new.passing, TypeSpec::default()),
            order: next_order(self.project().attributes_of(class).iter().map(|a| a.order)),
            comment: new.comment.clone(),
        };
        self.create(&new.alias, attribute.into())
    }

    fn add_io_value(
        &mut self,
        owner: SystemId,
        direction: IoDirection,
        new: &NewIoValue,
    ) -> Outcome {
        let id = IoValueId::new();
        let siblings = self.project().io_values(owner, direction);
        let order = next_order(siblings.iter().map(|v| v.order));
        let value = IoValue {
            id,
            owner,
            direction,
            name: new.name.clone(),
            description: new.description.clone(),
            comment: new.comment.clone(),
            spec: self.spec(
                EntityId::IoValue(id),
                &new.ty,
                new.passing,
                TypeSpec::default(),
            ),
            order,
        };
        self.create(&new.alias, value.into())
    }

    fn add_method(&mut self, class: ClassId, new: &NewMethod) -> Outcome {
        let method = Method {
            id: MethodId::new(),
            class,
            name: new.name.clone(),
            description: new.description.clone(),
            order: next_order(self.project().methods_of(class).iter().map(|m| m.order)),
            comment: new.comment.clone(),
        };
        let id = method.id;
        self.create(&new.alias, method.into())?;
        for parameter in &new.parameters {
            self.add_parameter(id, parameter)?;
        }
        new.returns
            .as_ref()
            .map_or(Ok(()), |r| self.set_return(id, r))
    }

    fn add_parameter(&mut self, method: MethodId, new: &NewParameter) -> Outcome {
        let id = ParameterId::new();
        let typed = EntityId::Parameter(id);
        let parameter = Parameter {
            id,
            method,
            name: new.name.clone(),
            description: new.description.clone(),
            spec: self.spec(typed, &new.ty, new.passing, TypeSpec::default()),
            order: next_order(self.project().parameters_of(method).iter().map(|p| p.order)),
            comment: new.comment.clone(),
        };
        self.create(&new.alias, parameter.into())
    }

    fn set_return(&mut self, method: MethodId, new: &NewReturn) -> Outcome {
        let current = self.project().return_value(method).cloned();
        let exists = current.is_some();
        let mut value = current.unwrap_or(ReturnValue {
            method,
            description: String::new(),
            spec: TypeSpec::default(),
            comment: String::new(),
        });
        set(&mut value.description, &new.description);
        set(&mut value.comment, &new.comment);
        let typed = EntityId::ReturnValue(method);
        value.spec = self.spec(typed, &new.ty, new.passing, value.spec);
        self.execute(if exists {
            Command::Update(value.into())
        } else {
            Command::Create(value.into())
        })
    }

    /// Amène `moved` au rang `index` de sa fratrie en ne réécrivant que les rangs qui changent.
    fn reorder<E: Into<Entity>, I: PartialEq>(
        &mut self,
        mut siblings: Vec<E>,
        moved: I,
        index: usize,
        key: impl Fn(&mut E) -> (I, &mut i32),
    ) -> Outcome {
        let Some(from) = siblings.iter_mut().position(|e| key(e).0 == moved) else {
            return Ok(());
        };
        let entity = siblings.remove(from);
        siblings.insert(index.min(siblings.len()), entity);
        for (rank, mut entity) in (0..).zip(siblings) {
            let order = key(&mut entity).1;
            if *order != rank {
                *order = rank;
                self.execute(Command::Update(entity.into()))?;
            }
        }
        Ok(())
    }

    // --- Opérations ---

    fn run(&mut self, operation: &Operation) -> Outcome {
        match operation {
            Operation::CreateSystem {
                alias,
                parent,
                name,
                kind,
                description,
                comment,
                links,
                strict_dependencies,
                target,
                input,
                output,
                inputs,
                outputs,
                schedule,
                recurrence,
                http_method,
                route,
                destination,
            } => {
                let parent = match parent {
                    Some(p) => self.system(p)?,
                    None => self.project().root(),
                };
                let kind = match (kind, target) {
                    (Some(kind), _) => system_kind(*kind),
                    (None, Some(_)) => SystemKind::Reference,
                    (None, None) => SystemKind::Standard,
                };
                let mut system = System {
                    description: description.clone(),
                    strict_dependencies: *strict_dependencies,
                    kind,
                    ..System::new(Some(parent), name, Position::default())
                };
                let given = |text: &String| Some(text.clone()).filter(|t| !t.trim().is_empty());
                let fields = SystemFields {
                    kind: None,
                    comment: Some(comment.clone()),
                    links: Some(links.clone()),
                    target: target.clone(),
                    input: given(input),
                    output: given(output),
                    schedule: given(schedule),
                    recurrence: given(recurrence),
                    http_method: *http_method,
                    route: given(route),
                    destination: given(destination),
                };
                self.fill_system(&mut system, &fields)?;
                for (values, direction) in
                    [(inputs, IoDirection::Input), (outputs, IoDirection::Output)]
                {
                    if !values.is_empty() {
                        accepts_values(kind, direction)?;
                    }
                }
                let id = system.id;
                self.to_place.insert(NodeId::System(id));
                self.create(alias, system.into())?;
                for value in inputs {
                    self.add_io_value(id, IoDirection::Input, value)?;
                }
                for value in outputs {
                    self.add_io_value(id, IoDirection::Output, value)?;
                }
                Ok(())
            }
            Operation::UpdateSystem {
                target,
                parent,
                name,
                kind,
                description,
                comment,
                links,
                strict_dependencies,
                reference_target,
                input,
                output,
                schedule,
                recurrence,
                http_method,
                route,
                destination,
            } => {
                let mut system = entity!(self, target, System);
                let before = system.clone();
                if let Some(parent) = parent {
                    let parent = Some(self.system(parent)?);
                    if system.parent != parent {
                        system.parent = parent;
                        self.to_place.insert(NodeId::System(system.id));
                    }
                }
                set(&mut system.name, name);
                set(&mut system.description, description);
                set(&mut system.strict_dependencies, strict_dependencies);
                let fields = SystemFields {
                    kind: *kind,
                    comment: comment.clone(),
                    links: links.clone(),
                    target: reference_target.clone(),
                    input: input.clone(),
                    output: output.clone(),
                    schedule: schedule.clone(),
                    recurrence: recurrence.clone(),
                    http_method: *http_method,
                    route: route.clone(),
                    destination: destination.clone(),
                };
                self.fill_system(&mut system, &fields)?;
                let id = system.id;
                self.execute(Command::Update(system.into()))?;
                self.report_cleared(&before, id);
                Ok(())
            }
            Operation::CreateClass {
                alias,
                system,
                name,
                kind,
                description,
                comment,
                links,
                attributes_exhaustive,
                methods_exhaustive,
                attributes,
                methods,
            } => {
                let class = Class {
                    description: description.clone(),
                    attributes_exhaustive: *attributes_exhaustive,
                    methods_exhaustive: *methods_exhaustive,
                    kind: kind.map_or(ClassKind::Class, class_kind),
                    comment: comment.clone(),
                    links: self.links(&[], links)?,
                    ..Class::new(self.system(system)?, name, Position::default())
                };
                let id = class.id;
                self.to_place.insert(NodeId::Class(id));
                self.create(alias, class.into())?;
                for attribute in attributes {
                    self.add_attribute(id, attribute)?;
                }
                for method in methods {
                    self.add_method(id, method)?;
                }
                Ok(())
            }
            Operation::UpdateClass {
                target,
                system,
                name,
                kind,
                description,
                comment,
                links,
                attributes_exhaustive,
                methods_exhaustive,
            } => {
                let mut class = entity!(self, target, Class);
                if let Some(system) = system {
                    let system = self.system(system)?;
                    if class.system != system {
                        class.system = system;
                        self.to_place.insert(NodeId::Class(class.id));
                    }
                }
                set(&mut class.name, name);
                set(&mut class.description, description);
                set(&mut class.comment, comment);
                if let Some(kind) = kind {
                    class.kind = class_kind(*kind);
                }
                if let Some(links) = links {
                    class.links = self.links(&class.links, links)?;
                }
                set(&mut class.attributes_exhaustive, attributes_exhaustive);
                set(&mut class.methods_exhaustive, methods_exhaustive);
                self.execute(Command::Update(class.into()))
            }
            Operation::CreateAttribute {
                alias,
                class,
                name,
                description,
                comment,
                ty,
                passing,
            } => {
                let class = typed_id!(self, class, Class);
                let new = new_member(alias, name, description, comment, ty, *passing);
                self.add_attribute(class, &new)
            }
            Operation::UpdateAttribute {
                target,
                name,
                description,
                comment,
                ty,
                passing,
                index,
            } => {
                let mut a = entity!(self, target, Attribute);
                let (id, class) = (a.id, a.class);
                set(&mut a.name, name);
                set(&mut a.description, description);
                set(&mut a.comment, comment);
                a.spec = self.spec(EntityId::Attribute(id), ty, *passing, a.spec);
                self.execute(Command::Update(a.into()))?;
                let Some(index) = *index else { return Ok(()) };
                let all = self.project().attributes_of(class);
                let all = all.into_iter().cloned().collect();
                self.reorder(all, id, index, |a: &mut Attribute| (a.id, &mut a.order))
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
                let class = typed_id!(self, class, Class);
                let new = NewMethod {
                    alias: alias.clone(),
                    name: name.clone(),
                    description: description.clone(),
                    comment: comment.clone(),
                    parameters: parameters.clone(),
                    returns: returns.clone(),
                };
                self.add_method(class, &new)
            }
            Operation::UpdateMethod {
                target,
                name,
                description,
                comment,
                index,
            } => {
                let mut m = entity!(self, target, Method);
                let (id, class) = (m.id, m.class);
                set(&mut m.name, name);
                set(&mut m.description, description);
                set(&mut m.comment, comment);
                self.execute(Command::Update(m.into()))?;
                let Some(index) = *index else { return Ok(()) };
                let all = self.project().methods_of(class);
                let all = all.into_iter().cloned().collect();
                self.reorder(all, id, index, |m: &mut Method| (m.id, &mut m.order))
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
                let method = typed_id!(self, method, Method);
                let new = new_member(alias, name, description, comment, ty, *passing);
                self.add_parameter(method, &new)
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
                let mut p = entity!(self, target, Parameter);
                let (id, method) = (p.id, p.method);
                set(&mut p.name, name);
                set(&mut p.description, description);
                set(&mut p.comment, comment);
                p.spec = self.spec(EntityId::Parameter(id), ty, *passing, p.spec);
                self.execute(Command::Update(p.into()))?;
                let Some(index) = *index else { return Ok(()) };
                let all = self.project().parameters_of(method);
                let all = all.into_iter().cloned().collect();
                self.reorder(all, id, index, |p: &mut Parameter| (p.id, &mut p.order))
            }
            Operation::SetReturn {
                method,
                description,
                comment,
                ty,
                passing,
            } => {
                let method = typed_id!(self, method, Method);
                let new = NewReturn {
                    description: description.clone(),
                    comment: comment.clone(),
                    ty: ty.clone(),
                    passing: *passing,
                };
                self.set_return(method, &new)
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
                let owner = self.system(owner)?;
                let kind = self.project().system(owner).map(|s| s.kind);
                if let Some(kind) = kind {
                    if !kind.has_io() {
                        return Err(misplaced("inputs and outputs", kind, IO_OWNERS));
                    }
                    accepts_values(kind, direction_of(*direction))?;
                }
                let new = new_member(alias, name, description, comment, ty, *passing);
                self.add_io_value(owner, direction_of(*direction), &new)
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
                let mut v = entity!(self, target, IoValue);
                let (id, owner) = (v.id, v.owner);
                if let Some(direction) = direction.map(direction_of)
                    && direction != v.direction
                {
                    if let Some(kind) = self.project().system(owner).map(|s| s.kind) {
                        accepts_values(kind, direction)?;
                    }
                    // Il rejoint la fin de son nouveau groupe.
                    let others = self.project().io_values(owner, direction);
                    v.order = next_order(others.iter().map(|o| o.order));
                    v.direction = direction;
                }
                let direction = v.direction;
                set(&mut v.name, name);
                set(&mut v.description, description);
                set(&mut v.comment, comment);
                v.spec = self.spec(EntityId::IoValue(id), ty, *passing, v.spec);
                self.execute(Command::Update(v.into()))?;
                let Some(index) = *index else { return Ok(()) };
                let all = self.project().io_values(owner, direction);
                let all = all.into_iter().cloned().collect();
                self.reorder(all, id, index, |v: &mut IoValue| (v.id, &mut v.order))
            }
            Operation::DeleteReturn { method } => {
                let id = EntityId::ReturnValue(typed_id!(self, method, Method));
                if self.project().get(id).is_none() {
                    return Err(format!("\"{method}\" has no return value."));
                }
                self.delete(id)
            }
            Operation::CreateDependency {
                alias,
                from,
                to,
                description,
            } => {
                // Une référence n'est qu'un renvoi : la dépendance relie sa cible.
                let dependency = Dependency {
                    id: DependencyId::new(),
                    from: self.project().resolve(self.system(from)?),
                    to: self.project().resolve(self.system(to)?),
                    description: description.clone(),
                };
                self.create(alias, dependency.into())
            }
            Operation::UpdateDependency {
                target,
                description,
            } => {
                let mut dependency = entity!(self, target, Dependency);
                dependency.description.clone_from(description);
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
                let owner = self.system(owner)?;
                let scope = scope_of(*own);
                let defined = self.project().fields_of(owner, scope);
                let field = MetadataField {
                    id: MetadataFieldId::new(),
                    owner,
                    name: name.clone(),
                    description: description.clone(),
                    kind: metadata_kind(options, &[])?,
                    scope,
                    required: *required,
                    order: next_order(defined.iter().map(|f| f.order)),
                };
                self.create(alias, field.into())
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
                let mut f = entity!(self, target, MetadataField);
                let (id, owner) = (f.id, f.owner);
                set(&mut f.name, name);
                set(&mut f.description, description);
                set(&mut f.required, required);
                if let Some(own) = *own {
                    f.scope = scope_of(own);
                }
                let scope = f.scope;
                f.kind = changed_kind(f.kind, options, rename_options)?;
                self.execute(Command::Update(f.into()))?;
                let Some(index) = *index else { return Ok(()) };
                let all = self.project().fields_of(owner, scope);
                let all = all.into_iter().cloned().collect();
                self.reorder(all, id, index, |f: &mut MetadataField| (f.id, &mut f.order))
            }
            Operation::SetMetadata {
                system,
                field,
                value,
            } => {
                let system = self.system(system)?;
                let field = self.applicable_field(system, field)?;
                let value = value.as_deref().filter(|v| !v.trim().is_empty());
                if value.is_none() {
                    // Effacer est demandé : ce n'est pas une suppression en cascade.
                    self.deleted
                        .insert(EntityId::MetadataValue(system, field.id));
                }
                let content = value.map(|v| content_for(&field, v));
                self.execute(Command::SetMetadata {
                    system,
                    field: field.id,
                    content: content.transpose()?,
                })
            }
            Operation::Delete { target } => {
                let id = resolve(self.project(), &self.aliases, target, &Kind::ALL)?;
                self.delete(id)
            }
        }
    }

    /// Pose les champs donnés ; refuse ceux que le genre final n'a pas.
    fn fill_system(&mut self, system: &mut System, fields: &SystemFields) -> Outcome {
        if let Some(kind) = fields.kind {
            system.kind = system_kind(kind);
        }
        let kind = system.kind;
        let text = |value: &Option<String>| value.as_deref().is_some_and(|t| !t.trim().is_empty());
        let method = fields.http_method;
        let checks = [
            ("input", text(&fields.input), kind.has_io(), IO_OWNERS),
            (
                "output",
                text(&fields.output),
                kind.accepts_io(IoDirection::Output),
                OUTPUT_OWNERS,
            ),
            (
                "schedule",
                text(&fields.schedule),
                kind == SystemKind::Task,
                "a task",
            ),
            (
                "recurrence",
                text(&fields.recurrence),
                kind == SystemKind::Task,
                "a task",
            ),
            (
                "http_method",
                method.is_some_and(|m| m != HttpMethodInput::Unspecified),
                kind.has_route(),
                ROUTE_OWNERS,
            ),
            ("route", text(&fields.route), kind.has_route(), ROUTE_OWNERS),
            (
                "destination",
                text(&fields.destination),
                kind.has_destination(),
                "a file, a message or a notification",
            ),
            (
                "target",
                fields.target.is_some(),
                kind == SystemKind::Reference,
                "a reference",
            ),
        ];
        if let Some((field, .., owners)) = checks.iter().find(|c| c.1 && !c.2) {
            return Err(misplaced(field, kind, owners));
        }
        set(&mut system.comment, &fields.comment);
        if let Some(links) = &fields.links {
            system.links = self.links(&system.links, links)?;
        }
        if let Some(target) = &fields.target {
            system.target = Some(self.system(target)?);
        }
        set(&mut system.input, &fields.input);
        set(&mut system.output, &fields.output);
        set(&mut system.schedule, &fields.schedule);
        set(&mut system.recurrence, &fields.recurrence);
        if let Some(method) = method {
            system.http_method = http_method(method);
        }
        set(&mut system.route, &fields.route);
        set(&mut system.destination, &fields.destination);
        Ok(())
    }

    /// La liste voulue ; un lien qui garde sa cible garde son identifiant.
    fn links(&self, current: &[ContextLink], wanted: &[LinkInput]) -> Outcome<Vec<ContextLink>> {
        let mut out: Vec<ContextLink> = Vec::new();
        for link in wanted {
            let target = link.target.trim();
            if target.is_empty() {
                return Err("a link needs a non-empty \"target\".".into());
            }
            let kind = match link.kind {
                Some(LinkKindInput::Url) => LinkKind::Url,
                Some(LinkKindInput::LocalPath) => LinkKind::LocalPath,
                None if has_scheme(target) => LinkKind::Url,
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

    /// Changer de genre efface ce que le nouveau n'a pas : l'IA doit le savoir.
    fn report_cleared(&mut self, before: &System, id: SystemId) {
        let Some(after) = self.project().system(id) else {
            return;
        };
        let lost = [
            ("input", before.input.is_empty() || !after.input.is_empty()),
            (
                "output",
                before.output.is_empty() || !after.output.is_empty(),
            ),
            (
                "schedule",
                before.schedule.is_empty() || !after.schedule.is_empty(),
            ),
            (
                "recurrence",
                before.recurrence.is_empty() || !after.recurrence.is_empty(),
            ),
            (
                "http_method",
                before.http_method == HttpMethod::Unspecified
                    || after.http_method != HttpMethod::Unspecified,
            ),
            ("route", before.route.is_empty() || !after.route.is_empty()),
            (
                "destination",
                before.destination.is_empty() || !after.destination.is_empty(),
            ),
            ("target", before.target.is_none() || after.target.is_some()),
        ];
        let lost: Vec<_> = lost.iter().filter(|l| !l.1).map(|l| l.0).collect();
        if !lost.is_empty() {
            let what = describe_entity(self.project(), EntityId::System(id));
            self.warnings.push(format!(
                "operations[{}]: the {what} no longer has these fields, which its kind does not \
                 have: {}.",
                self.index,
                lost.join(", ")
            ));
        }
    }

    fn delete(&mut self, id: EntityId) -> Outcome {
        self.execute(Command::Delete(vec![id]))?;
        self.deleted.insert(id);
        Ok(())
    }

    /// Le nom suffit : les champs possibles sont ceux des ancêtres du système.
    fn applicable_field(&self, system: SystemId, reference: &str) -> Outcome<MetadataField> {
        let applicable = self.project().fields_applicable_to(system);
        let wanted = reference.trim();
        let named: Vec<_> = applicable.iter().filter(|f| f.name == wanted).collect();
        if let [field] = named[..] {
            return Ok((*field).clone());
        }
        if let Ok(Entity::MetadataField(field)) = self.entity(reference, Kind::MetadataField)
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

    fn link_types(&mut self) -> Result<(), (usize, String)> {
        for (id, (index, ty)) in std::mem::take(&mut self.class_types) {
            // Supprimé par une opération ultérieure : plus rien à typer.
            let Some(entity) = self.project().get(id) else {
                continue;
            };
            self.index = index;
            self.link_type(entity, &ty).map_err(|e| (index, e))?;
        }
        for (index, text) in std::mem::take(&mut self.text_types) {
            let class = self.project().classes().find(|c| c.name == text);
            let class = class.map(|c| EntityId::Class(c.id));
            if let Some(class) = class {
                let path = path_of(self.project(), class);
                self.warnings.push(format!(
                    "operations[{index}]: the type {} was stored as free text although a \
                     class has this name. Use {{\"class\": \"{path}\"}} to link it.",
                    quoted(&text)
                ));
            }
        }
        Ok(())
    }

    fn link_type(&mut self, mut entity: Entity, ty: &TypeInput) -> Outcome {
        let resolved = self.type_ref(ty)?;
        if let Some(spec) = entity.type_spec_mut() {
            spec.ty = resolved;
        }
        self.execute(Command::Update(entity))
    }

    fn place_nodes(&mut self) {
        let moves = placement::positions(self.project(), &self.to_place);
        // Placer est un confort : un échec ne doit pas faire perdre le travail demandé.
        if !moves.is_empty()
            && let Err(e) = self.execute(Command::MoveNodes(moves))
        {
            self.warnings
                .push(format!("new nodes were left at the origin: {e}"));
        }
    }
}

fn new_member(
    alias: &Option<String>,
    name: &str,
    description: &str,
    comment: &str,
    ty: &Option<TypeInput>,
    passing: Option<PassingInput>,
) -> NewAttribute {
    NewAttribute {
        alias: alias.clone(),
        name: name.to_owned(),
        description: description.to_owned(),
        comment: comment.to_owned(),
        ty: ty.clone(),
        passing,
    }
}

// --- Genres ---

fn system_kind(input: SystemKindInput) -> SystemKind {
    match input {
        SystemKindInput::Standard => SystemKind::Standard,
        SystemKindInput::Application => SystemKind::Application,
        SystemKindInput::External => SystemKind::External,
        SystemKindInput::Action => SystemKind::Action,
        SystemKindInput::Task => SystemKind::Task,
        SystemKindInput::HttpEndpoint => SystemKind::HttpEndpoint,
        SystemKindInput::HttpCall => SystemKind::HttpCall,
        SystemKindInput::File => SystemKind::File,
        SystemKindInput::Message => SystemKind::Message,
        SystemKindInput::Notification => SystemKind::Notification,
        SystemKindInput::Reference => SystemKind::Reference,
    }
}

fn class_kind(input: ClassKindInput) -> ClassKind {
    match input {
        ClassKindInput::Class => ClassKind::Class,
        ClassKindInput::Struct => ClassKind::Struct,
        ClassKindInput::Enumeration => ClassKind::Enumeration,
    }
}

fn http_method(input: HttpMethodInput) -> HttpMethod {
    match input {
        HttpMethodInput::Unspecified => HttpMethod::Unspecified,
        HttpMethodInput::Get => HttpMethod::Get,
        HttpMethodInput::Post => HttpMethod::Post,
        HttpMethodInput::Put => HttpMethod::Put,
        HttpMethodInput::Patch => HttpMethod::Patch,
        HttpMethodInput::Delete => HttpMethod::Delete,
        HttpMethodInput::Head => HttpMethod::Head,
        HttpMethodInput::Options => HttpMethod::Options,
    }
}

fn direction_of(input: DirectionInput) -> IoDirection {
    match input {
        DirectionInput::Input => IoDirection::Input,
        DirectionInput::Output => IoDirection::Output,
    }
}

const IO_OWNERS: &str = "an action, an entry point (task, HTTP endpoint) or an exit point (HTTP \
                         call, file, message, notification)";
const OUTPUT_OWNERS: &str = "an action, a task, an HTTP endpoint or an HTTP call";
const ROUTE_OWNERS: &str = "an HTTP endpoint or an HTTP call";

/// Un champ donné à un genre qui ne l'a pas : le cœur l'effacerait sans rien dire.
fn misplaced(field: &str, kind: SystemKind, owners: &str) -> String {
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
    format!("\"{field}\" only applies to {owners}, not to {article} {label}. {advice}")
}

/// Ce genre porte-t-il des valeurs typées dans ce sens ?
fn accepts_values(kind: SystemKind, direction: IoDirection) -> Outcome {
    if kind.accepts_io(direction) {
        return Ok(());
    }
    Err(match direction {
        IoDirection::Input => misplaced("inputs", kind, IO_OWNERS),
        IoDirection::Output => misplaced("outputs", kind, OUTPUT_OWNERS),
    })
}

/// Un schéma (`https:`, `mailto:`) fait une URL ; `C:` est une lettre de lecteur.
fn has_scheme(target: &str) -> bool {
    target.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    })
}

// --- Métadonnées ---

/// Choix d'un champ ; ceux qui gardent leur libellé gardent leur identifiant, donc leurs valeurs.
fn metadata_kind(labels: &[String], known: &[MetadataOption]) -> Outcome<MetadataKind> {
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

fn changed_kind(
    current: MetadataKind,
    options: &Option<Vec<String>>,
    renames: &BTreeMap<String, String>,
) -> Outcome<MetadataKind> {
    let before = match &current {
        MetadataKind::FreeText => &[][..],
        MetadataKind::Enumeration(options) => options,
    };
    if let Some(unknown) = renames
        .keys()
        .find(|old| !before.iter().any(|o| o.label == **old))
    {
        return Err(format!("no choice is labelled \"{unknown}\"."));
    }
    let mut known = before.to_vec();
    for option in &mut known {
        if let Some(label) = renames.get(&option.label) {
            option.label.clone_from(label);
        }
    }
    match options {
        Some(labels) => metadata_kind(labels, &known),
        None => {
            let labels: Vec<_> = known.iter().map(|o| o.label.clone()).collect();
            metadata_kind(&labels, &known)
        }
    }
}

fn content_for(field: &MetadataField, value: &str) -> Outcome<MetadataContent> {
    let MetadataKind::Enumeration(options) = &field.kind else {
        return Ok(MetadataContent::Text(value.to_owned()));
    };
    let exact = options.iter().find(|o| o.label == value);
    let wanted = value.trim().to_lowercase();
    let close = || options.iter().find(|o| o.label.to_lowercase() == wanted);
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
pub fn explain(project: &Project, error: &CommandError) -> String {
    match error {
        CommandError::NotFound(id) => format!(
            "the {} does not exist (anymore). Call get_overview for the current state.",
            describe_entity(project, *id)
        ),
        CommandError::RootIsFixed => "the root system is the project itself: it can be renamed \
                                      but not moved, deleted or given another kind than \
                                      \"standard\"."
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
        let names = raw.iter().map(op_name);
        names.zip(parse_operations(raw).unwrap()).collect()
    }

    fn error(project: &Project, ops: Value) -> String {
        plan(project, &parsed(&ops)).unwrap_err().to_string()
    }

    /// Calcule le plan et vérifie que ses changements, appliqués à l'original, y mènent bien.
    fn run(project: &Project, ops: Value) -> (Project, Plan) {
        let plan = plan(project, &parsed(&ops)).unwrap();
        let mut replayed = project.clone();
        replayed.apply(&plan.changes);
        assert_eq!(replayed, plan.after);
        replayed.apply(&plan.changes.inverse());
        assert_eq!(&replayed, project);
        (plan.after.clone(), plan)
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
        resolve(project, &Aliases::new(), path, &Kind::ALL).unwrap()
    }

    fn attribute(project: &Project, path: &str) -> Attribute {
        match project.get(get(project, path)) {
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
        assert_eq!(p.type_references().count(), 2);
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
        assert!(p.fields_defined_by(billing).is_empty());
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
        let at = |n: &str| match p.get(get(&p, n)) {
            Some(Entity::System(s)) => s.position,
            _ => panic!(),
        };
        assert!(at("A").x < at("B").x && at("A").y == at("B").y);
        assert!(at("C").y > at("A").y);
    }
    fn system(project: &Project, path: &str) -> System {
        match project.get(get(project, path)) {
            Some(Entity::System(s)) => s,
            other => panic!("{other:?}"),
        }
    }

    /// Un projet avec une application, ses points d'entrée et un système externe.
    fn kinds() -> (Project, Plan) {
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
        let e = plan_with(&shop(), &ops, false).unwrap_err().to_string();
        assert!(e.contains("URL"), "{e}");
        let ops = parsed(&json!([{"op": "update_system", "target": "Billing",
                                   "links": [{"target": "https://a"}]}]));
        assert!(plan_with(&shop(), &ops, false).is_ok());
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

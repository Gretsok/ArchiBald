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
    refs::{Aliases, Kind, describe_entity, path_of, resolve},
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
pub fn plan(project: &Project, operations: &[(String, Operation)]) -> Result<Plan, OpError> {
    let at = |index: usize, message| OpError {
        index,
        op: operations[index].0.clone(),
        message,
    };
    let mut planner = Planner::new(project);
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
    /// Types qui visent une classe, posés à la fin : la classe peut être créée plus loin dans
    /// l'appel, et les dépendances déclarées explicitement évitent alors d'en créer d'office.
    class_types: BTreeMap<EntityId, (usize, String)>,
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
            Some(TypeInput::Class(c)) => {
                self.class_types.insert(id, (self.index, c.class.clone()));
            }
            Some(TypeInput::Text(text)) => {
                self.class_types.remove(&id);
                let text = text.trim();
                spec.ty = if text.is_empty() {
                    TypeRef::Unspecified
                } else {
                    self.text_types.push((self.index, text.to_owned()));
                    TypeRef::External(text.to_owned())
                };
            }
        }
        if let Some(passing) = passing {
            spec.passing = passing_of(passing);
        }
        spec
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
            comment: String::new(),
        };
        self.create(&new.alias, attribute.into())
    }

    fn add_method(&mut self, class: ClassId, new: &NewMethod) -> Outcome {
        let method = Method {
            id: MethodId::new(),
            class,
            name: new.name.clone(),
            description: new.description.clone(),
            order: next_order(self.project().methods_of(class).iter().map(|m| m.order)),
            comment: String::new(),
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
            comment: String::new(),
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
                description,
                strict_dependencies,
            } => {
                let parent = match parent {
                    Some(p) => self.system(p)?,
                    None => self.project().root(),
                };
                let system = System {
                    description: description.clone(),
                    strict_dependencies: *strict_dependencies,
                    ..System::new(Some(parent), name, Position::default())
                };
                self.to_place.insert(NodeId::System(system.id));
                self.create(alias, system.into())
            }
            Operation::UpdateSystem {
                target,
                parent,
                name,
                description,
                strict_dependencies,
            } => {
                let mut system = entity!(self, target, System);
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
                self.execute(Command::Update(system.into()))
            }
            Operation::CreateClass {
                alias,
                system,
                name,
                description,
                attributes_exhaustive,
                methods_exhaustive,
                attributes,
                methods,
            } => {
                let class = Class {
                    description: description.clone(),
                    attributes_exhaustive: *attributes_exhaustive,
                    methods_exhaustive: *methods_exhaustive,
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
                description,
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
                set(&mut class.attributes_exhaustive, attributes_exhaustive);
                set(&mut class.methods_exhaustive, methods_exhaustive);
                self.execute(Command::Update(class.into()))
            }
            Operation::CreateAttribute {
                alias,
                class,
                name,
                description,
                ty,
                passing,
            } => {
                let class = typed_id!(self, class, Class);
                let new = new_member(alias, name, description, ty, *passing);
                self.add_attribute(class, &new)
            }
            Operation::UpdateAttribute {
                target,
                name,
                description,
                ty,
                passing,
                index,
            } => {
                let mut a = entity!(self, target, Attribute);
                let (id, class) = (a.id, a.class);
                set(&mut a.name, name);
                set(&mut a.description, description);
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
                parameters,
                returns,
            } => {
                let class = typed_id!(self, class, Class);
                let new = NewMethod {
                    alias: alias.clone(),
                    name: name.clone(),
                    description: description.clone(),
                    parameters: parameters.clone(),
                    returns: returns.clone(),
                };
                self.add_method(class, &new)
            }
            Operation::UpdateMethod {
                target,
                name,
                description,
                index,
            } => {
                let mut m = entity!(self, target, Method);
                let (id, class) = (m.id, m.class);
                set(&mut m.name, name);
                set(&mut m.description, description);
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
                ty,
                passing,
            } => {
                let method = typed_id!(self, method, Method);
                let new = new_member(alias, name, description, ty, *passing);
                self.add_parameter(method, &new)
            }
            Operation::UpdateParameter {
                target,
                name,
                description,
                ty,
                passing,
                index,
            } => {
                let mut p = entity!(self, target, Parameter);
                let (id, method) = (p.id, p.method);
                set(&mut p.name, name);
                set(&mut p.description, description);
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
                ty,
                passing,
            } => {
                let method = typed_id!(self, method, Method);
                let new = NewReturn {
                    description: description.clone(),
                    ty: ty.clone(),
                    passing: *passing,
                };
                self.set_return(method, &new)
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
                let dependency = Dependency {
                    id: DependencyId::new(),
                    from: self.system(from)?,
                    to: self.system(to)?,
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
        for (id, (index, reference)) in std::mem::take(&mut self.class_types) {
            // Supprimé par une opération ultérieure : plus rien à typer.
            let Some(entity) = self.project().get(id) else {
                continue;
            };
            self.link_type(entity, &reference).map_err(|e| (index, e))?;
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

    fn link_type(&mut self, mut entity: Entity, reference: &str) -> Outcome {
        let class = typed_id!(self, reference, Class);
        if let Some(spec) = entity.type_spec_mut() {
            spec.ty = TypeRef::Class(class);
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
    ty: &Option<TypeInput>,
    passing: Option<PassingInput>,
) -> NewAttribute {
    NewAttribute {
        alias: alias.clone(),
        name: name.to_owned(),
        description: description.to_owned(),
        ty: ty.clone(),
        passing,
    }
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
                                      but not moved or deleted."
            .into(),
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
mod tests {
    use super::*;
    use crate::refs::tests::shop;
    use serde_json::{Value, json};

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
}

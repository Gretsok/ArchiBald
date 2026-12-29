//! Saisie de texte en cours.
//!
//! Un champ garde son texte dans un brouillon, rattaché à l'élément qu'il décrit et non au widget
//! affiché. La commande est calculée à partir du projet au moment d'écrire : la saisie atteint donc
//! toujours le bon élément, même si la sélection a changé entre-temps.

use crate::types::ClassLabels;
use archibald_core::{
    Attribute, AttributeId, Command, ContextLink, ContextLinkId, Entity, EntityId, IoDirection,
    IoValue, IoValueId, LinkKind, MetadataContent, MetadataField, MetadataFieldId, MetadataKind,
    MetadataOption, MetadataOptionId, MetadataScope, Method, MethodId, Parameter, ParameterId,
    Project, ReturnValue, SystemId, SystemKind, TypeRef, TypeSpec,
};

/// Propriété éditée d'un élément. Les variantes `New…` sont les champs d'ajout rapide : `target`
/// est alors l'élément qui recevra le nouveau.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EditedProperty {
    Name,
    Description,
    /// Notes libres pour l'IA, sur un nœud ou un membre.
    Comment,
    /// Entrée et sortie d'une action ou d'un point d'entrée, en langage naturel.
    Input,
    Output,
    /// Quand se lance une tâche, et sa répétition.
    Schedule,
    Recurrence,
    /// Route d'un endpoint HTTP, ou adresse d'un appel HTTP.
    Route,
    /// Où va ce qui sort d'un point de sortie : chemin, canal ou destinataire.
    Destination,
    /// Cible (URL ou chemin) et libellé d'un lien de contexte d'un système ou d'une classe.
    LinkTarget(ContextLinkId),
    LinkLabel(ContextLinkId),
    Type,
    /// Valeur de métadonnée en texte libre.
    Value,
    Option(MetadataOptionId),
    NewAttribute,
    NewMethod,
    /// Ce qu'une classe implémente ou étend.
    NewImplemented,
    NewParameter,
    /// Champ transmis au contenu du système.
    NewField,
    /// Champ propre au système.
    NewOwnField,
    NewOption,
    /// Valeur d'entrée ou de sortie typée (`nom: Type`) d'un système qui en a.
    NewIoValue(IoDirection),
    /// Lien de contexte d'un système ou d'une classe : on tape sa cible.
    NewLink(LinkKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FieldKey {
    pub target: EntityId,
    pub slot: EditedProperty,
}

impl FieldKey {
    pub fn new(target: impl Into<EntityId>, slot: EditedProperty) -> Self {
        Self {
            target: target.into(),
            slot,
        }
    }

    pub fn id(self) -> egui::Id {
        egui::Id::unique(("field", self))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub key: FieldKey,
    pub text: String,
}

/// Le brouillon du champ actif et ceux à écrire à la fin de l'image.
#[derive(Default)]
pub struct Drafts {
    active: Option<Draft>,
    ready: Vec<Draft>,
}

impl Drafts {
    /// Vrai si une saisie n'est pas encore écrite dans le projet.
    pub fn has_unwritten_text(&self) -> bool {
        self.active.is_some() || !self.ready.is_empty()
    }

    pub fn active(&self) -> Option<&Draft> {
        self.active.as_ref()
    }

    pub fn text(&self, key: FieldKey) -> Option<&str> {
        let active = self.active.as_ref().filter(|d| d.key == key);
        active.map(|d| d.text.as_str())
    }

    /// Nouveau texte tapé dans ce champ. Un brouillon d'un autre champ est d'abord validé.
    pub fn edit(&mut self, key: FieldKey, text: String) {
        if self.active.as_ref().is_some_and(|d| d.key != key) {
            self.validate();
        }
        self.active = Some(Draft { key, text });
    }

    pub fn validate(&mut self) {
        self.ready.extend(self.active.take());
    }

    /// Échap : le champ reprend sa valeur d'origine.
    pub fn cancel(&mut self, key: FieldKey) {
        self.active.take_if(|d| d.key == key);
    }

    /// Les saisies validées, à écrire maintenant.
    pub fn take_validated(&mut self) -> Vec<Draft> {
        std::mem::take(&mut self.ready)
    }
}

/// Commande qui écrit cette saisie. `None` si l'élément n'existe plus ou si rien ne change.
pub fn command_for_draft(
    project: &Project,
    labels: &ClassLabels,
    draft: &Draft,
) -> Option<Command> {
    let FieldKey { target, slot } = draft.key;
    if !accepts_slot(project, target, slot) {
        return None;
    }
    let text = draft.text.trim();
    match (slot, target) {
        (
            EditedProperty::Name
            | EditedProperty::Description
            | EditedProperty::Comment
            | EditedProperty::Input
            | EditedProperty::Output
            | EditedProperty::Schedule
            | EditedProperty::Recurrence
            | EditedProperty::Route
            | EditedProperty::Destination,
            _,
        ) => {
            let before = project.entity(target);
            let mut entity = before
                .clone()
                .or_else(|| default_return_value(project, target))?;
            text.clone_into(text_of(&mut entity, slot)?);
            write_command(before, entity)
        }
        (EditedProperty::Type, _) => {
            let ty = labels.parse(text, system_of(project, target)?);
            with_type_spec(project, target, |spec| spec.ty = ty)
        }
        (EditedProperty::Value, EntityId::MetadataValue(system, field)) => {
            Some(Command::SetMetadata {
                system,
                field,
                content: (!text.is_empty()).then(|| MetadataContent::Text(text.to_owned())),
            })
        }
        // Seul le libellé d'un lien peut être vide. Une option sans nom serait impossible à choisir
        // et un lien sans cible ne mènerait nulle part : l'ancien texte reste.
        (EditedProperty::LinkLabel(link), _) => with_links(project, target, |links| {
            if let Some(l) = links.iter_mut().find(|l| l.id == link) {
                text.clone_into(&mut l.label);
            }
        }),
        _ if text.is_empty() => None,
        (EditedProperty::Option(option), _) => with_options(project, target, |options| {
            if let Some(o) = options.iter_mut().find(|o| o.id == option) {
                text.clone_into(&mut o.label);
            }
        }),
        (EditedProperty::LinkTarget(link), _) => with_links(project, target, |links| {
            if let Some(l) = links.iter_mut().find(|l| l.id == link) {
                text.clone_into(&mut l.target);
            }
        }),
        (EditedProperty::NewLink(kind), _) => with_links(project, target, |links| {
            links.push(ContextLink {
                id: ContextLinkId::new(),
                kind,
                target: text.to_owned(),
                label: String::new(),
            });
        }),
        (EditedProperty::NewOption, _) => with_options(project, target, |options| {
            options.push(MetadataOption {
                id: MetadataOptionId::new(),
                label: text.to_owned(),
            });
        }),
        (EditedProperty::NewIoValue(direction), EntityId::System(owner)) => {
            let (name, spec) = split_name_and_type(project, labels, target, text)?;
            let last = project.io_values(owner, direction).last().map(|v| v.order);
            create(IoValue {
                id: IoValueId::new(),
                owner,
                direction,
                name,
                description: String::new(),
                comment: String::new(),
                spec,
                order: order_after(last),
            })
        }
        (EditedProperty::NewAttribute, EntityId::Class(class)) => {
            let (name, spec) = split_name_and_type(project, labels, target, text)?;
            let last = project.attributes_of(class).last().map(|a| a.order);
            create(Attribute {
                id: AttributeId::new(),
                class,
                name,
                description: String::new(),
                spec,
                order: order_after(last),
                comment: String::new(),
            })
        }
        (EditedProperty::NewMethod, EntityId::Class(class)) => {
            // « calculer() » et « calculer » désignent la même méthode.
            let name = text.strip_suffix("()").unwrap_or(text).to_owned();
            let last = project.methods_of(class).last().map(|m| m.order);
            create(Method {
                id: MethodId::new(),
                class,
                name,
                description: String::new(),
                order: order_after(last),
                comment: String::new(),
            })
        }
        (EditedProperty::NewImplemented, EntityId::Class(class)) => {
            let class = project.class(class)?;
            let ty = labels.parse(text, class.system);
            let is_new = !class.implements.contains(&ty);
            is_new.then(|| {
                let mut class = class.clone();
                class.implements.push(ty);
                Command::Update(class.into())
            })
        }
        (EditedProperty::NewParameter, EntityId::Method(method)) => {
            let (name, spec) = split_name_and_type(project, labels, target, text)?;
            let last = project.parameters_of(method).last().map(|p| p.order);
            create(Parameter {
                id: ParameterId::new(),
                method,
                name,
                description: String::new(),
                spec,
                order: order_after(last),
                comment: String::new(),
            })
        }
        (EditedProperty::NewField | EditedProperty::NewOwnField, EntityId::System(owner)) => {
            let scope = match slot {
                EditedProperty::NewOwnField => MetadataScope::Own,
                _ => MetadataScope::Descendants,
            };
            let last = project
                .fields_with_scope(owner, scope)
                .last()
                .map(|f| f.order);
            create(MetadataField {
                id: MetadataFieldId::new(),
                owner,
                name: text.to_owned(),
                description: String::new(),
                kind: MetadataKind::FreeText,
                scope,
                required: false,
                order: order_after(last),
            })
        }
        // Ce champ n'existe pas sur cet élément.
        _ => None,
    }
}

/// Faux si le genre du système n'a plus ce champ : la saisie date d'avant un changement de genre,
/// l'écrire n'aurait pas d'effet ou serait refusé.
fn accepts_slot(project: &Project, target: EntityId, slot: EditedProperty) -> bool {
    let EntityId::System(id) = target else {
        return true;
    };
    let Some(kind) = project.system(id).map(|s| s.kind) else {
        return true;
    };
    match slot {
        EditedProperty::Input => kind.accepts_io(IoDirection::Input),
        EditedProperty::Output => kind.accepts_io(IoDirection::Output),
        EditedProperty::NewIoValue(direction) => kind.accepts_io(direction),
        EditedProperty::Schedule | EditedProperty::Recurrence => kind == SystemKind::Task,
        EditedProperty::Route => kind.has_route(),
        EditedProperty::Destination => kind.has_destination(),
        _ => true,
    }
}

fn order_after(last: Option<i32>) -> i32 {
    last.map_or(0, |order| order.saturating_add(1))
}

fn create(entity: impl Into<Entity>) -> Option<Command> {
    Some(Command::Create(entity.into()))
}

/// Crée ou remplace ; rien si l'élément est déjà ainsi. Un retour vidé de tout contenu disparaît :
/// la méthode ne renvoie plus rien.
fn write_command(before: Option<Entity>, entity: Entity) -> Option<Command> {
    let empty_return = matches!(
        &entity,
        Entity::ReturnValue(r)
            if r.spec == TypeSpec::default() && r.description.is_empty() && r.comment.is_empty()
    );
    match before {
        Some(before) if before == entity => None,
        Some(before) if empty_return => Some(Command::Delete(vec![before.id()])),
        Some(_) => Some(Command::Update(entity)),
        None if empty_return => None,
        None => Some(Command::Create(entity)),
    }
}

/// Un retour n'existe dans le projet qu'une fois décrit : on part alors d'un retour vide.
fn default_return_value(project: &Project, id: EntityId) -> Option<Entity> {
    let EntityId::ReturnValue(method) = id else {
        return None;
    };
    project.method(method)?;
    Some(Entity::ReturnValue(ReturnValue {
        method,
        description: String::new(),
        spec: TypeSpec::default(),
        comment: String::new(),
    }))
}

/// Le texte que ce champ écrit dans l'élément ; `None` si l'élément n'a pas ce champ.
fn text_of(entity: &mut Entity, slot: EditedProperty) -> Option<&mut String> {
    let (name, description, comment) = match entity {
        Entity::System(e) => {
            return Some(match slot {
                EditedProperty::Name => &mut e.name,
                EditedProperty::Description => &mut e.description,
                EditedProperty::Comment => &mut e.comment,
                EditedProperty::Input => &mut e.input,
                EditedProperty::Output => &mut e.output,
                EditedProperty::Schedule => &mut e.schedule,
                EditedProperty::Recurrence => &mut e.recurrence,
                EditedProperty::Route => &mut e.route,
                EditedProperty::Destination => &mut e.destination,
                _ => return None,
            });
        }
        Entity::Class(e) => (Some(&mut e.name), &mut e.description, Some(&mut e.comment)),
        Entity::Attribute(e) => (Some(&mut e.name), &mut e.description, Some(&mut e.comment)),
        Entity::Method(e) => (Some(&mut e.name), &mut e.description, Some(&mut e.comment)),
        Entity::Parameter(e) => (Some(&mut e.name), &mut e.description, Some(&mut e.comment)),
        Entity::IoValue(e) => (Some(&mut e.name), &mut e.description, Some(&mut e.comment)),
        Entity::ReturnValue(e) => (None, &mut e.description, Some(&mut e.comment)),
        Entity::MetadataField(e) => (Some(&mut e.name), &mut e.description, None),
        Entity::Dependency(e) => (None, &mut e.description, None),
        Entity::MetadataValue(_) => return None,
    };
    match slot {
        EditedProperty::Name => name,
        EditedProperty::Description => Some(description),
        EditedProperty::Comment => comment,
        _ => None,
    }
}

/// Système de l'élément qui porte un type : celui de sa classe, ou le propriétaire d'une entrée
/// ou d'une sortie. Pour un système, lui-même.
pub fn system_of(project: &Project, id: EntityId) -> Option<SystemId> {
    match id {
        EntityId::System(system) => project.system(system).map(|s| s.id),
        _ => project.system_using_type(id),
    }
}

/// Modifie les liens de contexte d'un système ou d'une classe.
pub fn with_links(
    project: &Project,
    target: EntityId,
    edit: impl FnOnce(&mut Vec<ContextLink>),
) -> Option<Command> {
    let before = project.entity(target)?;
    let mut entity = before.clone();
    match &mut entity {
        Entity::System(e) => edit(&mut e.links),
        Entity::Class(e) => edit(&mut e.links),
        _ => return None,
    }
    write_command(Some(before), entity)
}

/// Modifie le type ou le passage d'un attribut, d'un paramètre ou d'un retour.
pub fn with_type_spec(
    project: &Project,
    target: EntityId,
    edit: impl FnOnce(&mut TypeSpec),
) -> Option<Command> {
    let before = project.entity(target);
    let mut entity = before
        .clone()
        .or_else(|| default_return_value(project, target))?;
    edit(match &mut entity {
        Entity::Attribute(e) => &mut e.spec,
        Entity::Parameter(e) => &mut e.spec,
        Entity::ReturnValue(e) => &mut e.spec,
        Entity::IoValue(e) => &mut e.spec,
        _ => return None,
    });
    write_command(before, entity)
}

/// Modifie les options d'un champ de métadonnées de type liste.
pub fn with_options(
    project: &Project,
    target: EntityId,
    edit: impl FnOnce(&mut Vec<MetadataOption>),
) -> Option<Command> {
    let before = project.entity(target)?;
    let mut entity = before.clone();
    match &mut entity {
        Entity::MetadataField(MetadataField {
            kind: MetadataKind::Enumeration(options),
            ..
        }) => edit(options),
        _ => return None,
    }
    write_command(Some(before), entity)
}

/// « quantité: u32 » crée d'un coup le nom et le type.
fn split_name_and_type(
    project: &Project,
    labels: &ClassLabels,
    owner: EntityId,
    text: &str,
) -> Option<(String, TypeSpec)> {
    let system = system_of(project, owner)?;
    let (name, ty) = match text.split_once(':') {
        Some((name, ty)) if !name.trim().is_empty() => (name.trim(), labels.parse(ty, system)),
        _ => (text, TypeRef::Unspecified),
    };
    let spec = TypeSpec {
        ty,
        ..TypeSpec::default()
    };
    Some((name.to_owned(), spec))
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Change, ChangeSet, Class, ClassId, Position, Workspace};
    use archibald_i18n::Lang;

    struct Fixture {
        workspace: Workspace,
        class: ClassId,
    }

    impl Fixture {
        fn new() -> Self {
            let mut project = Project::new("P");
            let class = Class::new(project.root(), "Panier", Position::default());
            let id = class.id;
            project.apply(&ChangeSet(vec![Change::created(class)]));
            Self {
                workspace: Workspace::new(project),
                class: id,
            }
        }

        fn project(&self) -> &Project {
            self.workspace.project()
        }

        fn type_in(&mut self, target: EntityId, slot: EditedProperty, text: &str) -> bool {
            let draft = Draft {
                key: FieldKey::new(target, slot),
                text: text.into(),
            };
            let labels = ClassLabels::new(self.project(), Lang::Fr);
            match command_for_draft(self.project(), &labels, &draft) {
                Some(command) => !self.workspace.execute(command).unwrap().is_empty(),
                None => false,
            }
        }
    }

    #[test]
    fn editing_another_field_validates_the_previous_one() {
        let project = Project::new("P");
        let key = |slot| FieldKey::new(EntityId::System(project.root()), slot);
        let mut drafts = Drafts::default();
        drafts.edit(key(EditedProperty::Name), "Nou".into());
        drafts.edit(key(EditedProperty::Name), "Nouveau".into());
        assert_eq!(drafts.text(key(EditedProperty::Name)), Some("Nouveau"));
        drafts.edit(key(EditedProperty::Description), "x".into());
        let ready = drafts.take_validated();
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].text, "Nouveau");
        drafts.cancel(key(EditedProperty::Name));
        assert!(
            drafts.has_unwritten_text(),
            "another field's Escape has no effect"
        );
        drafts.cancel(key(EditedProperty::Description));
        assert!(!drafts.has_unwritten_text());
    }

    #[test]
    fn a_name_is_trimmed_and_an_unchanged_one_writes_nothing() {
        let mut f = Fixture::new();
        let class = EntityId::Class(f.class);
        assert!(f.type_in(class, EditedProperty::Name, "  Chariot "));
        assert_eq!(f.project().class(f.class).unwrap().name, "Chariot");
        assert!(!f.type_in(class, EditedProperty::Name, "Chariot"));
    }

    #[test]
    fn quick_add_reads_name_and_type_and_keeps_the_order() {
        let mut f = Fixture::new();
        let class = EntityId::Class(f.class);
        assert!(f.type_in(class, EditedProperty::NewAttribute, "quantité : u32"));
        assert!(f.type_in(class, EditedProperty::NewAttribute, "parent: Panier"));
        assert!(f.type_in(class, EditedProperty::NewAttribute, "note"));
        assert!(!f.type_in(class, EditedProperty::NewAttribute, "   "));
        let all = f.project().attributes_of(f.class);
        let names: Vec<_> = all.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["quantité", "parent", "note"]);
        assert_eq!(all[0].spec.ty, TypeRef::External("u32".into()));
        assert_eq!(all[1].spec.ty, TypeRef::Class(f.class));
        assert_eq!(all[2].spec.ty, TypeRef::Unspecified);
    }

    #[test]
    fn a_class_implements_each_thing_once() {
        let mut f = Fixture::new();
        let class = EntityId::Class(f.class);
        assert!(f.type_in(class, EditedProperty::NewImplemented, "Iterator"));
        assert!(!f.type_in(class, EditedProperty::NewImplemented, " Iterator "));
        assert!(!f.type_in(class, EditedProperty::NewImplemented, " "));
        let implements = &f.project().class(f.class).unwrap().implements;
        assert_eq!(*implements, [TypeRef::External("Iterator".into())]);
    }

    #[test]
    fn a_return_value_appears_and_disappears_with_its_content() {
        let mut f = Fixture::new();
        f.type_in(
            EntityId::Class(f.class),
            EditedProperty::NewMethod,
            "total()",
        );
        let method = f.project().methods_of(f.class)[0].clone();
        assert_eq!(method.name, "total");
        let target = EntityId::ReturnValue(method.id);
        assert!(!f.type_in(target, EditedProperty::Type, ""));
        assert!(f.type_in(target, EditedProperty::Type, "Montant"));
        assert!(f.type_in(target, EditedProperty::Description, "TTC"));
        assert!(f.type_in(target, EditedProperty::Type, ""));
        assert!(f.project().return_value(method.id).is_some());
        assert!(f.type_in(target, EditedProperty::Description, ""));
        assert!(f.project().return_value(method.id).is_none());
    }

    #[test]
    fn own_fields_are_added_apart_and_valued_by_their_system() {
        let mut f = Fixture::new();
        let root = f.project().root();
        assert!(f.type_in(EntityId::System(root), EditedProperty::NewOwnField, "Dépôt"));
        assert!(f.project().fields_transmitted_by(root).is_empty());
        let field = f.project().own_fields(root)[0].clone();
        assert_eq!(field.name, "Dépôt");
        let value = EntityId::MetadataValue(root, field.id);
        assert!(f.type_in(value, EditedProperty::Value, "github.com/x"));
        assert!(f.project().metadata_value(root, field.id).is_some());
    }

    #[test]
    fn options_can_be_added_and_renamed_but_not_emptied() {
        let mut f = Fixture::new();
        let root = f.project().root();
        assert!(f.type_in(EntityId::System(root), EditedProperty::NewField, "Équipe"));
        let mut field = f.project().fields_transmitted_by(root)[0].clone();
        let target = EntityId::MetadataField(field.id);
        assert!(
            !f.type_in(target, EditedProperty::NewOption, "Web"),
            "free text"
        );
        field.kind = MetadataKind::Enumeration(Vec::new());
        f.workspace.execute(Command::Update(field.into())).unwrap();
        assert!(f.type_in(target, EditedProperty::NewOption, "Web"));
        let option = |f: &Fixture| match &f.project().fields_transmitted_by(root)[0].kind {
            MetadataKind::Enumeration(options) => options[0].clone(),
            MetadataKind::FreeText => panic!("enumeration expected"),
        };
        let id = option(&f).id;
        assert!(!f.type_in(target, EditedProperty::Option(id), " "));
        assert!(f.type_in(target, EditedProperty::Option(id), "Mobile"));
        assert_eq!(option(&f).label, "Mobile");
    }

    #[test]
    fn a_draft_for_a_vanished_element_writes_nothing() {
        let mut f = Fixture::new();
        let class = EntityId::Class(f.class);
        f.workspace.execute(Command::Delete(vec![class])).unwrap();
        assert!(!f.type_in(class, EditedProperty::Name, "Fantôme"));
        assert!(!f.type_in(class, EditedProperty::NewAttribute, "x: y"));
    }

    /// Une action dans la racine, prête à recevoir entrées et sorties.
    fn action(f: &mut Fixture) -> SystemId {
        let mut system =
            archibald_core::System::new(Some(f.project().root()), "Payer", Position::default());
        system.kind = archibald_core::SystemKind::Action;
        let id = system.id;
        f.workspace.execute(Command::Create(system.into())).unwrap();
        id
    }

    #[test]
    fn comments_reach_nodes_and_members() {
        let mut f = Fixture::new();
        let class = EntityId::Class(f.class);
        assert!(f.type_in(class, EditedProperty::Comment, " Garder l'ordre d'ajout. "));
        assert_eq!(
            f.project().class(f.class).unwrap().comment,
            "Garder l'ordre d'ajout."
        );
        f.type_in(class, EditedProperty::NewAttribute, "total: u32");
        let attribute = f.project().attributes_of(f.class)[0].id;
        assert!(f.type_in(
            EntityId::Attribute(attribute),
            EditedProperty::Comment,
            "TTC"
        ));
        assert_eq!(f.project().attribute(attribute).unwrap().comment, "TTC");
        f.type_in(class, EditedProperty::NewMethod, "payer");
        let method = f.project().methods_of(f.class)[0].id;
        let result = EntityId::ReturnValue(method);
        assert!(f.type_in(result, EditedProperty::Comment, "Jamais vide"));
        assert!(
            f.project().return_value(method).is_some(),
            "a comment alone keeps it"
        );
        assert!(f.type_in(result, EditedProperty::Comment, ""));
        assert!(f.project().return_value(method).is_none());
        let root = f.project().root();
        assert!(f.type_in(
            EntityId::System(root),
            EditedProperty::Comment,
            "Projet d'école"
        ));
        assert_eq!(f.project().system(root).unwrap().comment, "Projet d'école");
    }

    #[test]
    fn inputs_and_outputs_are_typed_values_and_free_text() {
        let mut f = Fixture::new();
        let owner = action(&mut f);
        let target = EntityId::System(owner);
        assert!(f.type_in(target, EditedProperty::Input, "Le panier validé"));
        assert!(f.type_in(
            target,
            EditedProperty::NewIoValue(IoDirection::Input),
            "panier: Panier"
        ));
        assert!(f.type_in(
            target,
            EditedProperty::NewIoValue(IoDirection::Input),
            "code"
        ));
        assert!(f.type_in(
            target,
            EditedProperty::NewIoValue(IoDirection::Output),
            "reçu: List<Panier>"
        ));
        let system = f.project().system(owner).unwrap().clone();
        assert_eq!(system.input, "Le panier validé");
        let inputs = f.project().io_values(owner, IoDirection::Input);
        let names: Vec<_> = inputs.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["panier", "code"]);
        assert_eq!(inputs[0].spec.ty, TypeRef::Class(f.class));
        let output = f.project().io_values(owner, IoDirection::Output)[0].clone();
        assert_eq!(
            output.spec.ty,
            TypeRef::List(Box::new(TypeRef::Class(f.class)))
        );
        let value = EntityId::IoValue(output.id);
        assert!(f.type_in(value, EditedProperty::Type, "Map<String, Panier>"));
        assert!(f.type_in(value, EditedProperty::Comment, "Signé"));
        assert!(f.type_in(value, EditedProperty::Name, "reçus"));
        let output = f.project().io_value(output.id).unwrap();
        assert_eq!(
            (output.name.as_str(), output.comment.as_str()),
            ("reçus", "Signé")
        );
    }

    #[test]
    fn entry_point_fields_are_written() {
        let mut f = Fixture::new();
        let owner = action(&mut f);
        let mut system = f.project().system(owner).unwrap().clone();
        system.kind = archibald_core::SystemKind::Task;
        f.workspace.execute(Command::Update(system.into())).unwrap();
        let target = EntityId::System(owner);
        assert!(f.type_in(target, EditedProperty::Schedule, "chaque nuit à 3 h"));
        assert!(f.type_in(target, EditedProperty::Recurrence, "toutes les 5 min"));
        let system = f.project().system(owner).unwrap();
        assert_eq!(system.schedule, "chaque nuit à 3 h");
        assert_eq!(system.recurrence, "toutes les 5 min");
    }

    #[test]
    fn a_draft_the_kind_no_longer_admits_writes_nothing() {
        let mut f = Fixture::new();
        let owner = action(&mut f);
        let target = EntityId::System(owner);
        assert!(!f.type_in(target, EditedProperty::Destination, "exports/a.csv"));
        assert!(!f.type_in(target, EditedProperty::Route, "/a"));
        let mut system = f.project().system(owner).unwrap().clone();
        system.kind = archibald_core::SystemKind::File;
        f.workspace.execute(Command::Update(system.into())).unwrap();
        assert!(f.type_in(target, EditedProperty::Destination, " exports/{jour}.csv "));
        assert_eq!(
            f.project().system(owner).unwrap().destination,
            "exports/{jour}.csv"
        );
        // Rien ne revient d'un fichier : une saisie commencée avant le changement est oubliée,
        // sans message d'erreur.
        assert!(!f.type_in(target, EditedProperty::Output, "Reçu"));
        assert!(!f.type_in(
            target,
            EditedProperty::NewIoValue(IoDirection::Output),
            "reçu"
        ));
        assert!(f.type_in(
            target,
            EditedProperty::NewIoValue(IoDirection::Input),
            "ligne"
        ));
    }

    #[test]
    fn context_links_are_added_edited_and_never_emptied() {
        let mut f = Fixture::new();
        let class = EntityId::Class(f.class);
        assert!(f.type_in(
            class,
            EditedProperty::NewLink(LinkKind::Url),
            "https://exemple.fr/doc"
        ));
        assert!(f.type_in(
            class,
            EditedProperty::NewLink(LinkKind::LocalPath),
            "docs/panier.md"
        ));
        assert!(!f.type_in(class, EditedProperty::NewLink(LinkKind::Url), "  "));
        let links = f.project().class(f.class).unwrap().links.clone();
        assert_eq!(links.len(), 2);
        assert_eq!(links[1].kind, LinkKind::LocalPath);
        assert!(f.type_in(
            class,
            EditedProperty::LinkLabel(links[0].id),
            "Documentation"
        ));
        assert!(!f.type_in(class, EditedProperty::LinkTarget(links[0].id), ""));
        assert!(f.type_in(
            class,
            EditedProperty::LinkTarget(links[0].id),
            "https://exemple.fr/v2"
        ));
        let link = &f.project().class(f.class).unwrap().links[0];
        assert_eq!(
            (link.label.as_str(), link.target.as_str()),
            ("Documentation", "https://exemple.fr/v2")
        );
    }
}

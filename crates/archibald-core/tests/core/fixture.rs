use archibald_core::*;

/// Petit projet que chaque test complète par de vraies commandes.
pub struct Fixture {
    pub ws: Workspace,
    pub root: SystemId,
}

impl Fixture {
    pub fn new() -> Self {
        let ws = Workspace::new(Project::new("Projet"));
        let root = ws.project().root();
        Self { ws, root }
    }

    pub fn project(&self) -> &Project {
        self.ws.project()
    }

    pub fn run(&mut self, command: Command) -> ChangeSet {
        self.ws.execute(command).expect("commande valide")
    }

    pub fn create(&mut self, entity: impl Into<Entity>) -> ChangeSet {
        self.run(Command::Create(entity.into()))
    }

    pub fn update(&mut self, entity: impl Into<Entity>) -> ChangeSet {
        self.run(Command::Update(entity.into()))
    }

    pub fn delete(&mut self, id: EntityId) -> ChangeSet {
        self.run(Command::Delete(vec![id]))
    }

    /// Vérifie l'erreur et que ni le projet ni l'historique n'ont bougé.
    pub fn fails(&mut self, command: Command, expected: CommandError) {
        let before = self.ws.clone();
        assert_eq!(self.ws.execute(command), Err(expected));
        assert_eq!(self.ws.project(), before.project());
        assert_eq!(self.ws.can_redo(), before.can_redo());
        // L'étape annulable est restée la même.
        assert_eq!(self.ws.clone().undo(), before.clone().undo());
    }

    pub fn system(&mut self, parent: SystemId, name: &str) -> SystemId {
        let mut system = System::new(Some(parent), name, Position::default());
        system.description = "Fait son travail".into();
        let id = system.id;
        self.create(system);
        id
    }

    pub fn class(&mut self, system: SystemId, name: &str) -> ClassId {
        let class = Class::new(system, name, Position::default());
        let id = class.id;
        self.create(class);
        id
    }

    pub fn attribute(&mut self, class: ClassId, name: &str, ty: TypeRef) -> AttributeId {
        let attribute = attribute(class, name, ty);
        let id = attribute.id;
        self.create(attribute);
        id
    }

    pub fn method(&mut self, class: ClassId, name: &str) -> MethodId {
        let method = Method {
            id: MethodId::new(),
            class,
            name: name.into(),
            description: String::new(),
            comment: String::new(),
            order: 0,
        };
        let id = method.id;
        self.create(method);
        id
    }

    pub fn parameter(&mut self, method: MethodId, name: &str, ty: TypeRef) -> ParameterId {
        let parameter = Parameter {
            id: ParameterId::new(),
            method,
            name: name.into(),
            description: String::new(),
            comment: String::new(),
            spec: spec(ty),
            order: 0,
        };
        let id = parameter.id;
        self.create(parameter);
        id
    }

    pub fn returns(&mut self, method: MethodId, ty: TypeRef) {
        self.create(ReturnValue {
            method,
            description: String::new(),
            comment: String::new(),
            spec: spec(ty),
        });
    }

    pub fn dependency(&mut self, from: SystemId, to: SystemId) -> DependencyId {
        let dependency = dependency(from, to);
        let id = dependency.id;
        self.create(dependency);
        id
    }

    pub fn field(&mut self, owner: SystemId, kind: MetadataKind) -> MetadataFieldId {
        self.scoped_field(owner, kind, MetadataScope::Descendants)
    }

    /// Champ propre à `owner`, qui ne se transmet pas.
    pub fn own_field(&mut self, owner: SystemId, kind: MetadataKind) -> MetadataFieldId {
        self.scoped_field(owner, kind, MetadataScope::Own)
    }

    fn scoped_field(
        &mut self,
        owner: SystemId,
        kind: MetadataKind,
        scope: MetadataScope,
    ) -> MetadataFieldId {
        let field = MetadataField {
            id: MetadataFieldId::new(),
            owner,
            name: "Champ".into(),
            description: String::new(),
            kind,
            scope,
            required: false,
            order: 0,
        };
        let id = field.id;
        self.create(field);
        id
    }

    pub fn set(&mut self, system: SystemId, field: MetadataFieldId, text: &str) -> ChangeSet {
        self.run(set_text(system, field, text))
    }

    pub fn move_system(&mut self, id: SystemId, parent: SystemId) -> ChangeSet {
        let mut system = self.project().system(id).expect("système").clone();
        system.parent = Some(parent);
        self.update(system)
    }

    pub fn move_class(&mut self, id: ClassId, system: SystemId) -> ChangeSet {
        let mut class = self.project().class(id).expect("classe").clone();
        class.system = system;
        self.update(class)
    }

    /// Système d'un genre donné, décrit.
    pub fn kind(&mut self, parent: SystemId, name: &str, kind: SystemKind) -> SystemId {
        let mut system = System::new(Some(parent), name, Position::default());
        system.description = "Fait son travail".into();
        system.kind = kind;
        let id = system.id;
        self.create(system);
        id
    }

    /// Référence à `target`, placée dans `parent`.
    pub fn reference(&mut self, parent: SystemId, target: SystemId) -> SystemId {
        let system = reference(parent, target);
        let id = system.id;
        self.create(system);
        id
    }

    /// Valeur d'entrée ou de sortie de `owner`.
    pub fn io(
        &mut self,
        owner: SystemId,
        direction: IoDirection,
        name: &str,
        ty: TypeRef,
    ) -> IoValueId {
        let value = io_value(owner, direction, name, ty);
        let id = value.id;
        self.create(value);
        id
    }

    /// Change le genre d'un système existant.
    pub fn set_kind(&mut self, id: SystemId, kind: SystemKind) -> ChangeSet {
        let mut system = self.project().system(id).expect("système").clone();
        system.kind = kind;
        self.update(system)
    }

    /// Couples de systèmes reliés par une dépendance.
    pub fn links(&self) -> Vec<(SystemId, SystemId)> {
        let links = self.project().dependencies();
        links.map(|d| (d.from, d.to)).collect()
    }
}

pub fn spec(ty: TypeRef) -> TypeSpec {
    TypeSpec {
        ty,
        passing: Passing::Unspecified,
    }
}

pub fn attribute(class: ClassId, name: &str, ty: TypeRef) -> Attribute {
    Attribute {
        id: AttributeId::new(),
        class,
        name: name.into(),
        description: String::new(),
        comment: String::new(),
        spec: spec(ty),
        order: 0,
    }
}

pub fn reference(parent: SystemId, target: SystemId) -> System {
    let mut system = System::new(Some(parent), "", Position::default());
    system.kind = SystemKind::Reference;
    system.target = Some(target);
    system
}

pub fn io_value(owner: SystemId, direction: IoDirection, name: &str, ty: TypeRef) -> IoValue {
    IoValue {
        id: IoValueId::new(),
        owner,
        direction,
        name: name.into(),
        description: String::new(),
        comment: String::new(),
        spec: spec(ty),
        order: 0,
    }
}

pub fn dependency(from: SystemId, to: SystemId) -> Dependency {
    Dependency {
        id: DependencyId::new(),
        from,
        to,
        description: "Pour une raison".into(),
        linked: Vec::new(),
    }
}

pub fn option(label: &str) -> MetadataOption {
    MetadataOption {
        id: MetadataOptionId::new(),
        label: label.into(),
    }
}

pub fn set_text(system: SystemId, field: MetadataFieldId, text: &str) -> Command {
    Command::SetMetadata {
        system,
        field,
        content: Some(MetadataContent::Text(text.into())),
    }
}

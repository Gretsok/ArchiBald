//! Constructeur compact de projets réalistes, avec des identifiants fixes.

use archibald_core::*;
use uuid::Uuid;

pub struct Build {
    entities: Vec<Entity>,
    next: u128,
    pub root: SystemId,
}

impl Build {
    pub fn new(name: &str, description: &str) -> Self {
        let mut root = System::new(None, name, Position::default());
        root.id = SystemId(Uuid::from_u128(1));
        root.description = description.into();
        Self {
            root: root.id,
            entities: vec![root.into()],
            next: 2,
        }
    }

    fn id(&mut self) -> Uuid {
        self.next += 1;
        Uuid::from_u128(self.next)
    }

    /// Ordre d'affichage = ordre de création.
    fn at(&self) -> Position {
        Position::new(self.next as f32, 0.0)
    }

    pub fn system(&mut self, parent: SystemId, name: &str, description: &str) -> SystemId {
        let mut s = System::new(Some(parent), name, self.at());
        s.id = SystemId(self.id());
        s.description = description.into();
        let id = s.id;
        self.entities.push(s.into());
        id
    }

    /// Un nœud d'un genre donné.
    pub fn node(
        &mut self,
        parent: SystemId,
        kind: SystemKind,
        name: &str,
        description: &str,
    ) -> SystemId {
        let id = self.system(parent, name, description);
        self.edit(id, |s| s.kind = kind);
        id
    }

    pub fn edit(&mut self, id: SystemId, f: impl FnOnce(&mut System)) {
        let found = self.entities.iter_mut().find_map(|e| match e {
            Entity::System(s) if s.id == id => Some(s),
            _ => None,
        });
        f(found.expect("system"));
    }

    pub fn edit_class(&mut self, id: ClassId, f: impl FnOnce(&mut Class)) {
        let found = self.entities.iter_mut().find_map(|e| match e {
            Entity::Class(c) if c.id == id => Some(c),
            _ => None,
        });
        f(found.expect("class"));
    }

    /// Commentaire du dernier élément ajouté dont le nom est `name` (membre ou valeur).
    pub fn comment(&mut self, name: &str, text: &str) {
        let found = self.entities.iter_mut().rev().find_map(|e| match e {
            Entity::Attribute(a) if a.name == name => Some(&mut a.comment),
            Entity::Method(m) if m.name == name => Some(&mut m.comment),
            Entity::Parameter(p) if p.name == name => Some(&mut p.comment),
            Entity::IoValue(v) if v.name == name => Some(&mut v.comment),
            _ => None,
        });
        *found.expect(name) = text.into();
    }

    pub fn reference(&mut self, parent: SystemId, target: SystemId) -> SystemId {
        let id = self.node(parent, SystemKind::Reference, "", "");
        self.edit(id, |s| s.target = Some(target));
        id
    }

    pub fn link(&mut self, kind: LinkKind, target: &str, label: &str) -> ContextLink {
        ContextLink {
            id: ContextLinkId(self.id()),
            kind,
            target: target.into(),
            label: label.into(),
        }
    }

    pub fn io(
        &mut self,
        owner: SystemId,
        direction: IoDirection,
        name: &str,
        spec: TypeSpec,
        description: &str,
    ) {
        let id = IoValueId(self.id());
        self.entities.push(
            IoValue {
                id,
                owner,
                direction,
                name: name.into(),
                description: description.into(),
                comment: String::new(),
                spec,
                order: self.next as i32,
            }
            .into(),
        );
    }

    pub fn strict(&mut self, id: SystemId) {
        for e in &mut self.entities {
            if let Entity::System(s) = e
                && s.id == id
            {
                s.strict_dependencies = true;
            }
        }
    }

    pub fn depends(&mut self, from: SystemId, to: SystemId, description: &str) {
        let id = DependencyId(self.id());
        self.entities.push(
            Dependency {
                id,
                from,
                to,
                description: description.into(),
                linked: Vec::new(),
            }
            .into(),
        );
    }

    /// `options` vide : texte libre.
    pub fn field(
        &mut self,
        owner: SystemId,
        name: &str,
        description: &str,
        options: &[&str],
        required: bool,
    ) -> MetadataField {
        let options: Vec<_> = options
            .iter()
            .map(|label| MetadataOption {
                id: MetadataOptionId(self.id()),
                label: (*label).into(),
            })
            .collect();
        let field = MetadataField {
            id: MetadataFieldId(self.id()),
            owner,
            name: name.into(),
            description: description.into(),
            kind: if options.is_empty() {
                MetadataKind::FreeText
            } else {
                MetadataKind::Enumeration(options)
            },
            scope: MetadataScope::Descendants,
            required,
            order: 0,
        };
        self.entities.push(field.clone().into());
        field
    }

    pub fn value(&mut self, system: SystemId, field: &MetadataField, value: &str) {
        let content = match &field.kind {
            MetadataKind::FreeText => MetadataContent::Text(value.into()),
            MetadataKind::Enumeration(options) => {
                MetadataContent::Option(options.iter().find(|o| o.label == value).expect(value).id)
            }
        };
        self.entities.push(
            MetadataValue {
                system,
                field: field.id,
                content,
            }
            .into(),
        );
    }

    /// `closed` : attributs exhaustifs, méthodes exhaustives.
    pub fn class(
        &mut self,
        system: SystemId,
        name: &str,
        description: &str,
        closed: (bool, bool),
    ) -> ClassId {
        let mut c = Class::new(system, name, self.at());
        c.id = ClassId(self.id());
        c.description = description.into();
        (c.attributes_exhaustive, c.methods_exhaustive) = closed;
        let id = c.id;
        self.entities.push(c.into());
        id
    }

    pub fn attribute(&mut self, class: ClassId, name: &str, spec: TypeSpec, description: &str) {
        let id = self.id();
        self.entities.push(
            Attribute {
                id: AttributeId(id),
                class,
                name: name.into(),
                description: description.into(),
                spec,
                order: self.next as i32,
                comment: String::new(),
            }
            .into(),
        );
    }

    pub fn method(
        &mut self,
        class: ClassId,
        name: &str,
        parameters: &[(&str, TypeSpec)],
        returns: Option<TypeSpec>,
        description: &str,
    ) {
        let method = MethodId(self.id());
        self.entities.push(
            Method {
                id: method,
                class,
                name: name.into(),
                description: description.into(),
                order: self.next as i32,
                comment: String::new(),
            }
            .into(),
        );
        for (name, spec) in parameters {
            let id = ParameterId(self.id());
            self.entities.push(
                Parameter {
                    id,
                    method,
                    name: (*name).into(),
                    description: String::new(),
                    spec: spec.clone(),
                    order: self.next as i32,
                    comment: String::new(),
                }
                .into(),
            );
        }
        if let Some(spec) = returns {
            self.entities.push(
                ReturnValue {
                    method,
                    description: String::new(),
                    spec,
                    comment: String::new(),
                }
                .into(),
            );
        }
    }

    pub fn done(self) -> Project {
        Project::from_entities(self.entities).expect("one root")
    }
}

pub fn ext(name: &str) -> TypeSpec {
    TypeSpec {
        ty: TypeRef::External(name.into()),
        passing: Passing::Unspecified,
    }
}

pub fn own(class: ClassId) -> TypeSpec {
    TypeSpec {
        ty: TypeRef::Class(class),
        passing: Passing::Unspecified,
    }
}

pub fn list(item: TypeSpec) -> TypeSpec {
    TypeSpec {
        ty: TypeRef::List(Box::new(item.ty)),
        passing: Passing::Unspecified,
    }
}

pub fn map(key: TypeSpec, value: TypeSpec) -> TypeSpec {
    TypeSpec {
        ty: TypeRef::Map(Box::new(key.ty), Box::new(value.ty)),
        passing: Passing::Unspecified,
    }
}

pub fn by(passing: Passing, mut spec: TypeSpec) -> TypeSpec {
    spec.passing = passing;
    spec
}

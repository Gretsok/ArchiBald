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

pub fn by(passing: Passing, mut spec: TypeSpec) -> TypeSpec {
    spec.passing = passing;
    spec
}

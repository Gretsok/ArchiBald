use crate::id::*;
use serde::{Deserialize, Serialize};

/// Position du coin haut-gauche d'un nœud, en unités du graphe.
///
/// Relue, elle est toujours finie et bornée (voir [`Position::sanitized`]) : JSON ne sait pas écrire
/// l'infini, et un projet peut venir de n'importe où.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "StoredPosition")]
pub struct Position {
    pub x: f32,
    pub y: f32,
}

impl Position {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Non fini → 0 ; borné à ±1 000 000.
    #[must_use]
    pub fn sanitized(self) -> Self {
        let fix = |v: f32| match v.is_finite() {
            true => v.clamp(-1.0e6, 1.0e6),
            false => 0.0,
        };
        Self::new(fix(self.x), fix(self.y))
    }
}

/// `null` est ce que JSON garde d'un nombre non fini.
#[derive(Deserialize)]
struct StoredPosition {
    x: Option<f32>,
    y: Option<f32>,
}

impl From<StoredPosition> for Position {
    fn from(p: StoredPosition) -> Self {
        Self::new(p.x.unwrap_or(0.0), p.y.unwrap_or(0.0)).sanitized()
    }
}

/// Groupe sémantique avec une responsabilité. La racine (`parent == None`) est le projet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct System {
    pub id: SystemId,
    pub parent: Option<SystemId>,
    pub name: String,
    /// Responsabilité du système, en quelques mots.
    pub description: String,
    /// Si vrai, l'implémentation ne doit utiliser aucune dépendance non déclarée depuis ce
    /// système.
    pub strict_dependencies: bool,
    pub position: Position,
}

impl System {
    pub fn new(parent: Option<SystemId>, name: impl Into<String>, position: Position) -> Self {
        Self {
            id: SystemId::new(),
            parent,
            name: name.into(),
            description: String::new(),
            strict_dependencies: false,
            position,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataOption {
    pub id: MetadataOptionId,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetadataKind {
    FreeText,
    /// Choix dans une liste ordonnée.
    Enumeration(Vec<MetadataOption>),
}

impl MetadataKind {
    pub fn accepts(&self, content: &MetadataContent) -> bool {
        match (self, content) {
            (Self::FreeText, MetadataContent::Text(_)) => true,
            (Self::Enumeration(options), MetadataContent::Option(id)) => {
                options.iter().any(|o| o.id == *id)
            }
            _ => false,
        }
    }
}

/// À qui s'applique un champ de métadonnées.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MetadataScope {
    /// Tous les descendants du système qui le définit, jamais ce système lui-même.
    #[default]
    Descendants,
    /// Le système qui le définit, et lui seul : rien ne se transmet.
    Own,
}

/// Champ défini par `owner`, pour ses descendants ou pour lui seul selon `scope`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataField {
    pub id: MetadataFieldId,
    pub owner: SystemId,
    pub name: String,
    pub description: String,
    pub kind: MetadataKind,
    /// Absent des historiques écrits avant les métadonnées propres : tout s'y transmettait.
    #[serde(default)]
    pub scope: MetadataScope,
    /// Les systèmes concernés doivent renseigner ce champ (signalé par un diagnostic, jamais
    /// bloquant).
    pub required: bool,
    pub order: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetadataContent {
    Text(String),
    Option(MetadataOptionId),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataValue {
    pub system: SystemId,
    pub field: MetadataFieldId,
    pub content: MetadataContent,
}

/// `from` fait appel à `to`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dependency {
    pub id: DependencyId,
    pub from: SystemId,
    pub to: SystemId,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Class {
    pub id: ClassId,
    pub system: SystemId,
    pub name: String,
    pub description: String,
    /// Vrai : la liste est complète, l'IA ne doit rien y ajouter.
    pub attributes_exhaustive: bool,
    pub methods_exhaustive: bool,
    pub position: Position,
}

impl Class {
    pub fn new(system: SystemId, name: impl Into<String>, position: Position) -> Self {
        Self {
            id: ClassId::new(),
            system,
            name: name.into(),
            description: String::new(),
            attributes_exhaustive: false,
            methods_exhaustive: false,
            position,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypeRef {
    #[default]
    Unspecified,
    /// Type absent du projet, stocké tel quel (`String`, `Vec<u8>`…).
    External(String),
    /// Type défini dans le projet.
    Class(ClassId),
}

/// « Type de référence » : façon dont la valeur est tenue ou transmise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Passing {
    #[default]
    Unspecified,
    Copy,
    Reference,
}

/// Partie commune aux attributs, paramètres et valeurs de retour.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeSpec {
    pub ty: TypeRef,
    pub passing: Passing,
}

impl TypeSpec {
    /// Classe du projet visée par ce type.
    pub fn class(&self) -> Option<ClassId> {
        match self.ty {
            TypeRef::Class(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attribute {
    pub id: AttributeId,
    pub class: ClassId,
    pub name: String,
    pub description: String,
    pub spec: TypeSpec,
    pub order: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Method {
    pub id: MethodId,
    pub class: ClassId,
    pub name: String,
    pub description: String,
    pub order: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parameter {
    pub id: ParameterId,
    pub method: MethodId,
    pub name: String,
    pub description: String,
    pub spec: TypeSpec,
    pub order: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReturnValue {
    pub method: MethodId,
    pub description: String,
    pub spec: TypeSpec,
}

/// Une entité complète, telle qu'elle circule dans les commandes et les changements.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Entity {
    System(System),
    MetadataField(MetadataField),
    MetadataValue(MetadataValue),
    Dependency(Dependency),
    Class(Class),
    Attribute(Attribute),
    Method(Method),
    Parameter(Parameter),
    ReturnValue(ReturnValue),
}

impl Entity {
    pub fn id(&self) -> EntityId {
        match self {
            Self::System(e) => EntityId::System(e.id),
            Self::MetadataField(e) => EntityId::MetadataField(e.id),
            Self::MetadataValue(e) => EntityId::MetadataValue(e.system, e.field),
            Self::Dependency(e) => EntityId::Dependency(e.id),
            Self::Class(e) => EntityId::Class(e.id),
            Self::Attribute(e) => EntityId::Attribute(e.id),
            Self::Method(e) => EntityId::Method(e.id),
            Self::Parameter(e) => EntityId::Parameter(e.id),
            Self::ReturnValue(e) => EntityId::ReturnValue(e.method),
        }
    }

    /// Le type porté par un attribut, un paramètre ou un retour.
    pub fn type_spec(&self) -> Option<&TypeSpec> {
        match self {
            Self::Attribute(e) => Some(&e.spec),
            Self::Parameter(e) => Some(&e.spec),
            Self::ReturnValue(e) => Some(&e.spec),
            _ => None,
        }
    }

    pub fn type_spec_mut(&mut self) -> Option<&mut TypeSpec> {
        match self {
            Self::Attribute(e) => Some(&mut e.spec),
            Self::Parameter(e) => Some(&mut e.spec),
            Self::ReturnValue(e) => Some(&mut e.spec),
            _ => None,
        }
    }
}

macro_rules! entity_from {
    ($($ty:ident),* $(,)?) => {$(
        impl From<$ty> for Entity {
            fn from(value: $ty) -> Self {
                Self::$ty(value)
            }
        }
    )*};
}
entity_from!(
    System,
    MetadataField,
    MetadataValue,
    Dependency,
    Class,
    Attribute,
    Method,
    Parameter,
    ReturnValue,
);

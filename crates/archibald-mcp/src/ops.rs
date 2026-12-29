//! Opérations de `commit_changes`. Les commentaires de documentation de ce fichier sont en anglais :
//! ils deviennent les descriptions du schéma JSON que lit l'IA.

use archibald_core::{ClassKind, HttpMethod, IoDirection, LinkKind, Passing, SystemKind};
use rmcp::schemars::{self, JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommitArgs {
    /// Why, in one sentence, like a Git commit message. The user reads it in the history.
    pub message: String,
    // Annoncées à l'IA comme des `Operation`, mais lues telles quelles : [`parse_operations`] peut
    // ainsi dire laquelle est mal formée.
    /// Executed in order.
    #[serde(deserialize_with = "list_or_json_text")]
    #[schemars(with = "Vec<Operation>")]
    pub operations: Vec<Value>,
    /// Validate and report what would happen, without writing anything.
    #[serde(default)]
    pub dry_run: bool,
    /// Accept that the operations also remove elements you did not name.
    #[serde(default)]
    pub confirm_cascade: bool,
}

/// Free text ("String", "" for unspecified), a project class, or a collection of types:
/// {"list": T} or {"map": {"key": K, "value": V}}, nested as needed.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(
    untagged,
    expecting = "`type` must be free text (\"String\"), a project class ({\"class\": \"<reference>\"}), \
                 a list ({\"list\": <type>}) or a map ({\"map\": {\"key\": <type>, \"value\": <type>}})"
)]
pub enum TypeInput {
    Text(String),
    Class(ClassType),
    List(ListType),
    Map(MapType),
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ClassType {
    pub class: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ListType {
    pub list: Box<TypeInput>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MapType {
    pub map: MapEntry,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MapEntry {
    pub key: Box<TypeInput>,
    pub value: Box<TypeInput>,
}

impl TypeInput {
    pub fn mentions_class(&self) -> bool {
        match self {
            Self::Text(_) => false,
            Self::Class(_) => true,
            Self::List(l) => l.list.mentions_class(),
            Self::Map(m) => m.map.key.mentions_class() || m.map.value.mentions_class(),
        }
    }
}

// Les genres n'ont pas de commentaire de documentation par variante : le schéma les répéterait à
// chaque opération. Ils sont expliqués une fois, dans les consignes et la description de l'outil.

/// Use the most specific kind; "standard" only when none fits.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemKindInput {
    Standard,
    Application,
    External,
    Action,
    Task,
    HttpEndpoint,
    HttpCall,
    File,
    Message,
    Notification,
    Reference,
}

/// "struct": data without behaviour; "enumeration": one value among a finite set, its
/// attributes being its variants; "interface" and "trait": methods that others promise to have.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassKindInput {
    Class,
    Struct,
    Enumeration,
    Interface,
    Trait,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum HttpMethodInput {
    #[serde(rename = "unspecified")]
    Unspecified,
    #[serde(alias = "get")]
    Get,
    #[serde(alias = "post")]
    Post,
    #[serde(alias = "put")]
    Put,
    #[serde(alias = "patch")]
    Patch,
    #[serde(alias = "delete")]
    Delete,
    #[serde(alias = "head")]
    Head,
    #[serde(alias = "options")]
    Options,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectionInput {
    Input,
    Output,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKindInput {
    Url,
    LocalPath,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LinkInput {
    /// URL, or path relative to the folder of the project file.
    pub target: String,
    /// Optional text shown instead of the target.
    #[serde(default)]
    pub label: String,
    /// Default: url if the target has a scheme, else local_path.
    #[serde(default)]
    pub kind: Option<LinkKindInput>,
}

/// How the value is held or passed.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PassingInput {
    Unspecified,
    Copy,
    Reference,
}

/// Convertit dans les deux sens un choix tel que l'IA l'écrit et son équivalent du cœur, dont le nom
/// enregistré est différent. Un genre ajouté au cœur et oublié ici empêche de compiler.
macro_rules! convert_choices {
    ($($input:ident <=> $core:ident { $($variant:ident),+ })+) => {$(
        impl From<$input> for $core {
            fn from(input: $input) -> Self {
                match input { $($input::$variant => Self::$variant),+ }
            }
        }

        impl From<$core> for $input {
            fn from(value: $core) -> Self {
                match value { $($core::$variant => Self::$variant),+ }
            }
        }
    )+};
}

convert_choices! {
    SystemKindInput <=> SystemKind {
        Standard, Application, External, Action, Task, HttpEndpoint, HttpCall, File, Message,
        Notification, Reference
    }
    ClassKindInput <=> ClassKind { Class, Struct, Enumeration, Interface, Trait }
    HttpMethodInput <=> HttpMethod { Unspecified, Get, Post, Put, Patch, Delete, Head, Options }
    DirectionInput <=> IoDirection { Input, Output }
    LinkKindInput <=> LinkKind { Url, LocalPath }
    PassingInput <=> Passing { Unspecified, Copy, Reference }
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewAttribute {
    #[serde(default, rename = "ref")]
    pub alias: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Free notes in natural language.
    #[serde(default)]
    pub comment: String,
    #[serde(default, rename = "type")]
    pub ty: Option<TypeInput>,
    #[serde(default)]
    pub passing: Option<PassingInput>,
}

/// Same fields as an attribute.
pub type NewParameter = NewAttribute;

/// Same fields as an attribute.
pub type NewIoValue = NewAttribute;

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(
    deny_unknown_fields,
    expecting = "an object such as {\"type\": \"String\"} for a return value"
)]
pub struct NewReturn {
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default, rename = "type")]
    pub ty: Option<TypeInput>,
    #[serde(default)]
    pub passing: Option<PassingInput>,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewMethod {
    #[serde(default, rename = "ref")]
    pub alias: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub comment: String,
    /// In call order.
    #[serde(default)]
    pub parameters: Vec<NewParameter>,
    /// Omit if the method returns nothing worth specifying.
    #[serde(default)]
    pub returns: Option<NewReturn>,
}

// Les structures qui suivent sont des variantes d'[`Operation`]. `expecting` garde aux messages
// d'erreur le nom de la variante, et `#[serde(default)]`, même devant une `Option`, laisse omettre
// les derniers champs d'une opération envoyée comme une liste de valeurs plutôt qu'un objet.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(
    deny_unknown_fields,
    expecting = "struct variant Operation::CreateSystem with 19 elements"
)]
pub struct NewSystem {
    #[serde(default, rename = "ref")]
    pub alias: Option<String>,
    /// Containing system. Defaults to the root, i.e. the project itself.
    #[serde(default)]
    pub parent: Option<String>,
    pub name: String,
    /// Default: "reference" if `target` is given, else "standard".
    #[serde(default)]
    pub kind: Option<SystemKindInput>,
    /// Its responsibility, in a few words.
    #[serde(default)]
    pub description: String,
    /// Free notes in natural language: details, constraints, rationale.
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub links: Vec<LinkInput>,
    /// The implementation must not use any dependency not declared from this system.
    #[serde(default)]
    pub strict_dependencies: bool,
    /// Reference only: the system it stands for.
    #[serde(default)]
    pub target: Option<String>,
    /// What `inputs` cannot say, in natural language.
    #[serde(default)]
    pub input: String,
    /// What `outputs` cannot say, in natural language.
    #[serde(default)]
    pub output: String,
    /// Typed values that it receives; for an exit point, what it sends.
    #[serde(default)]
    pub inputs: Vec<NewIoValue>,
    /// Typed values that it gives back; for an HTTP call, the response.
    #[serde(default)]
    pub outputs: Vec<NewIoValue>,
    /// Task only: when it starts ("every night at 3 am", "at startup").
    #[serde(default)]
    pub schedule: String,
    /// Task only: how it repeats ("every 5 minutes"); empty if it does not.
    #[serde(default)]
    pub recurrence: String,
    /// HTTP endpoint or HTTP call only.
    #[serde(default)]
    pub http_method: Option<HttpMethodInput>,
    /// HTTP endpoint: "/orders/{id}"; HTTP call: the address called.
    #[serde(default)]
    pub route: String,
    /// File: its path ("invoices/{month}.pdf"); message: its channel ("orders.paid");
    /// notification: means and recipient ("email to the buyer").
    #[serde(default)]
    pub destination: String,
    /// The node that happens just before this one, in the same parent: places it on its right.
    #[serde(default)]
    pub after: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(
    deny_unknown_fields,
    expecting = "struct variant Operation::UpdateSystem with 17 elements"
)]
pub struct SystemChanges {
    pub target: String,
    /// Move the system, with its content, into this one.
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub kind: Option<SystemKindInput>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    /// The complete new list.
    #[serde(default)]
    pub links: Option<Vec<LinkInput>>,
    #[serde(default)]
    pub strict_dependencies: Option<bool>,
    /// New target of a reference.
    #[serde(default)]
    pub reference_target: Option<String>,
    #[serde(default)]
    pub input: Option<String>,
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub schedule: Option<String>,
    #[serde(default)]
    pub recurrence: Option<String>,
    #[serde(default)]
    pub http_method: Option<HttpMethodInput>,
    #[serde(default)]
    pub route: Option<String>,
    #[serde(default)]
    pub destination: Option<String>,
    /// Move it on the graph, just to the right of this node.
    #[serde(default)]
    pub after: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(
    deny_unknown_fields,
    expecting = "struct variant Operation::CreateClass with 12 elements"
)]
pub struct NewClass {
    #[serde(default, rename = "ref")]
    pub alias: Option<String>,
    /// System that contains the class.
    pub system: String,
    pub name: String,
    /// Default: "class".
    #[serde(default)]
    pub kind: Option<ClassKindInput>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub links: Vec<LinkInput>,
    /// The list is complete: the implementation must not add any.
    #[serde(default)]
    pub attributes_exhaustive: bool,
    /// Same as `attributes_exhaustive`, for the methods.
    #[serde(default)]
    pub methods_exhaustive: bool,
    /// For an enumeration: its variants, the optional type being the data each carries.
    #[serde(default, alias = "variants")]
    pub attributes: Vec<NewAttribute>,
    #[serde(default)]
    pub methods: Vec<NewMethod>,
    /// Interfaces and traits that it implements, or that it extends if it is one itself:
    /// {"class": "Payable"}, or free text for one that a library defines ("Iterator").
    #[serde(default)]
    pub implements: Vec<TypeInput>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(
    deny_unknown_fields,
    expecting = "struct variant Operation::UpdateClass with 10 elements"
)]
pub struct ClassChanges {
    pub target: String,
    /// Move the class into this system.
    #[serde(default)]
    pub system: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub kind: Option<ClassKindInput>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    /// The complete new list.
    #[serde(default)]
    pub links: Option<Vec<LinkInput>>,
    #[serde(default)]
    pub attributes_exhaustive: Option<bool>,
    #[serde(default)]
    pub methods_exhaustive: Option<bool>,
    /// The complete new list.
    #[serde(default)]
    pub implements: Option<Vec<TypeInput>>,
}

// Telle quelle, la modification d'un attribut. Celles des méthodes, des paramètres et des valeurs
// d'entrée ou de sortie s'y ramènent, mais gardent leur variante : leur schéma diffère d'un champ
// ou d'une description, et une description posée ici apparaîtrait dans le schéma.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(
    deny_unknown_fields,
    expecting = "struct variant Operation::UpdateAttribute with 7 elements"
)]
pub struct MemberChanges {
    pub target: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default, rename = "type")]
    pub ty: Option<TypeInput>,
    #[serde(default)]
    pub passing: Option<PassingInput>,
    /// New 0-based position among its siblings.
    #[serde(default)]
    pub index: Option<usize>,
}

// Les alias (`ref`) et les références sont expliqués une fois pour toutes dans la description de
// l'outil : répétés à chaque opération, ils alourdiraient le schéma que l'IA garde en mémoire.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// Add a node inside a system. Every node of the graph is a system with a kind.
    CreateSystem(NewSystem),
    /// Change a system; same fields as create_system. The root keeps its kind and its place; its
    /// other fields present the project. Changing the kind clears what the new kind does not have.
    UpdateSystem(SystemChanges),
    /// Add a class, a struct or an enumeration to a standard system or an application, optionally
    /// with all its attributes (variants for an enumeration) and methods.
    CreateClass(NewClass),
    /// Change a class; same fields as create_class. Its members have their own operations.
    UpdateClass(ClassChanges),
    /// Add an attribute (a variant, in an enumeration) at the end of a class.
    CreateAttribute {
        #[serde(default, rename = "ref")]
        alias: Option<String>,
        class: String,
        name: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        comment: String,
        #[serde(default, rename = "type")]
        ty: Option<TypeInput>,
        #[serde(default)]
        passing: Option<PassingInput>,
    },
    UpdateAttribute(MemberChanges),
    /// Add a method, with its parameters and return value, at the end of a class.
    CreateMethod {
        #[serde(default, rename = "ref")]
        alias: Option<String>,
        class: String,
        name: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        comment: String,
        /// In call order.
        #[serde(default)]
        parameters: Vec<NewParameter>,
        /// Omit if the method returns nothing worth specifying.
        #[serde(default)]
        returns: Option<NewReturn>,
    },
    UpdateMethod {
        target: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        comment: Option<String>,
        #[serde(default)]
        index: Option<usize>,
    },
    /// Add a parameter at the end of a method.
    CreateParameter {
        #[serde(default, rename = "ref")]
        alias: Option<String>,
        method: String,
        name: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        comment: String,
        #[serde(default, rename = "type")]
        ty: Option<TypeInput>,
        #[serde(default)]
        passing: Option<PassingInput>,
    },
    UpdateParameter {
        target: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        comment: Option<String>,
        #[serde(default, rename = "type")]
        ty: Option<TypeInput>,
        #[serde(default)]
        passing: Option<PassingInput>,
        #[serde(default)]
        index: Option<usize>,
    },
    /// Create the return value of a method, or change the given fields of the existing one.
    SetReturn {
        method: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        comment: Option<String>,
        #[serde(default, rename = "type")]
        ty: Option<TypeInput>,
        #[serde(default)]
        passing: Option<PassingInput>,
    },
    /// Add a typed input or output value at the end of those of an action, an entry point or an
    /// exit point.
    CreateIoValue {
        #[serde(default, rename = "ref")]
        alias: Option<String>,
        owner: String,
        direction: DirectionInput,
        name: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        comment: String,
        #[serde(default, rename = "type")]
        ty: Option<TypeInput>,
        #[serde(default)]
        passing: Option<PassingInput>,
    },
    /// Target: "Owner/Path/value name".
    UpdateIoValue {
        target: String,
        #[serde(default)]
        direction: Option<DirectionInput>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        comment: Option<String>,
        #[serde(default, rename = "type")]
        ty: Option<TypeInput>,
        #[serde(default)]
        passing: Option<PassingInput>,
        /// Position among the values of the same direction.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Remove the return value of a method.
    DeleteReturn {
        method: String,
    },
    /// Declare that `from`, an action or an entry point, uses `to`, an action or an exit point. At
    /// most one per ordered pair; never between a system and its own ancestor or descendant. A
    /// reference given as an end stands for its target.
    CreateDependency {
        #[serde(default, rename = "ref")]
        alias: Option<String>,
        from: String,
        to: String,
        /// The reason, in a few words. What happens there is an action, not a description.
        #[serde(default)]
        description: String,
        /// Actions, attributes and methods inside `from` or `to` that it is about, when `from` or
        /// `to` contains more than that.
        #[serde(default)]
        linked: Vec<String>,
    },
    /// Describe a dependency. To redirect it, delete it and create another.
    UpdateDependency {
        /// A reference, or "From/Path -> To/Path".
        target: String,
        #[serde(default)]
        description: Option<String>,
        /// The complete new list.
        #[serde(default)]
        linked: Option<Vec<String>>,
    },
    /// Define a metadata field for all the descendants of `owner`, not for `owner` itself; with
    /// `own`, for `owner` alone instead.
    CreateMetadataField {
        #[serde(default, rename = "ref")]
        alias: Option<String>,
        owner: String,
        name: String,
        #[serde(default)]
        description: String,
        /// Allowed choices. Omit for a free text field.
        #[serde(default)]
        options: Vec<String>,
        /// A diagnostic is reported for each system that leaves it empty.
        #[serde(default)]
        required: bool,
        /// True: the field is filled in by `owner` itself and is not passed down to its
        /// descendants.
        #[serde(default)]
        own: bool,
    },
    UpdateMetadataField {
        /// A reference such as "Owner/Path/Field name".
        target: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        description: Option<String>,
        /// Complete new list of choices; `[]` turns the field into free text. Values using a
        /// removed choice are lost: to rename choices use `rename_options`.
        #[serde(default)]
        options: Option<Vec<String>>,
        /// Choices to rename, `{"old label": "new label"}`, applied before `options`.
        #[serde(default)]
        rename_options: BTreeMap<String, String>,
        #[serde(default)]
        required: Option<bool>,
        /// Switch between a field of the owner itself (true) and one passed down to its
        /// descendants (false). Values of the systems it no longer applies to are lost.
        #[serde(default)]
        own: Option<bool>,
        /// Position among the fields of the same kind (own or passed down).
        #[serde(default)]
        index: Option<usize>,
    },
    /// Set or clear the value of a metadata field on a system.
    SetMetadata {
        system: String,
        /// Name or reference of a field defined by an ancestor of the system.
        field: String,
        /// The text, or the label of one of the choices; null clears the value.
        #[serde(deserialize_with = "explicit_null")]
        #[schemars(required, schema_with = "text_or_null")]
        value: Option<String>,
    },
    /// Delete any element with everything it contains. Types that used a deleted class become free
    /// text.
    Delete {
        /// A reference, or "From -> To" for a dependency.
        target: String,
    },
}

/// Rend le champ obligatoire tout en acceptant `null` : oublier `value` ne doit rien effacer.
pub fn explicit_null<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Option::deserialize(d)
}

pub fn text_or_null(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": ["string", "null"] })
}

/// Certains clients envoient une liste imbriquée sous forme de texte JSON.
fn list_or_json_text<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Value>, D::Error> {
    match Value::deserialize(d)? {
        Value::Array(list) => Ok(list),
        Value::String(text) => serde_json::from_str(&text)
            .map_err(|e| D::Error::custom(format!("`operations` must be a list of objects: {e}"))),
        _ => Err(D::Error::custom("`operations` must be a list of objects")),
    }
}

/// Une erreur à renvoyer à l'IA, située dans sa liste d'opérations.
#[derive(Debug, PartialEq)]
pub struct OperationError {
    pub index: usize,
    pub operation: String,
    pub message: String,
}

impl std::fmt::Display for OperationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "operations[{}] ({}): {} Nothing was written; fix this operation and send the whole \
             list again.",
            self.index, self.operation, self.message
        )
    }
}

pub fn parse_operations(raw: &[Value]) -> Result<Vec<Operation>, OperationError> {
    raw.iter()
        .enumerate()
        .map(|(index, value)| {
            Operation::deserialize(value).map_err(|e| OperationError {
                index,
                operation: operation_name(value),
                message: format!("{e}."),
            })
        })
        .collect()
}

pub fn operation_name(value: &Value) -> String {
    value["op"].as_str().unwrap_or("no \"op\"").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn error(value: Value) -> String {
        parse_operations(&[json!({"op": "delete", "target": "x"}), value])
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn malformed_operations_are_located_and_explained() {
        let e = error(json!({"op": "create_klass"}));
        assert!(
            e.contains("operations[1]") && e.contains("create_class"),
            "{e}"
        );
        let e = error(json!({"op": "create_class", "system": "A"}));
        assert!(e.contains("missing field `name`"), "{e}");
        let e = error(json!({"op": "create_system", "name": "A", "colour": 1}));
        assert!(e.contains("colour") && e.contains("description"), "{e}");
        let e = error(json!({"op": "create_attribute", "class": "A", "name": "a", "type": 3}));
        assert!(e.contains("{\"class\":"), "{e}");
        assert!(error(json!("nope")).contains("operations[1]"));
        assert!(error(json!({"name": "x"})).contains("op"));
    }

    #[test]
    fn forgetting_the_metadata_value_is_an_error_but_null_clears() {
        let e = error(json!({"op": "set_metadata", "system": "A", "field": "F"}));
        assert!(e.contains("value"), "{e}");
        let ok = json!({"op": "set_metadata", "system": "A", "field": "F", "value": null});
        assert!(matches!(
            parse_operations(&[ok]).unwrap()[0],
            Operation::SetMetadata { value: None, .. }
        ));
    }

    #[test]
    fn types_are_text_or_class() {
        let parse = |v| serde_json::from_value::<TypeInput>(v).unwrap();
        assert_eq!(parse(json!("u8")), TypeInput::Text("u8".into()));
        assert_eq!(
            parse(json!({"class": "A/B"})),
            TypeInput::Class(ClassType {
                class: "A/B".into()
            })
        );
    }
}

//! Opérations de `commit_changes`. Les commentaires de documentation de ce fichier sont en anglais :
//! ils deviennent les descriptions du schéma JSON que lit l'IA.

use rmcp::schemars::{self, JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, de::Error};
use std::collections::BTreeMap;

/// Arguments annoncés à l'IA. Le serveur les lit par étapes (voir [`parse_operations`]) pour
/// pouvoir dire quelle opération est mal formée.
#[derive(JsonSchema)]
#[allow(dead_code)]
#[schemars(deny_unknown_fields)]
pub struct CommitArgs {
    /// Why, in one sentence, like a Git commit message. The user reads it in the history.
    pub message: String,
    /// Executed in order.
    pub operations: Vec<Operation>,
    /// Validate and report what would happen, without writing anything.
    #[serde(default)]
    pub dry_run: bool,
    /// Accept that the operations also remove elements you did not name.
    #[serde(default)]
    pub confirm_cascade: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawCommitArgs {
    pub message: String,
    #[serde(deserialize_with = "list_or_text")]
    pub operations: Vec<serde_json::Value>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub confirm_cascade: bool,
}

/// Free text ("String", "Vec<u8>", "" for unspecified) or a class of the project.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(
    untagged,
    expecting = "`type` must be free text (\"String\") or a project class ({\"class\": \"<reference>\"})"
)]
pub enum TypeInput {
    Text(String),
    Class(ClassType),
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ClassType {
    pub class: String,
}

/// How the value is held or passed.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PassingInput {
    Unspecified,
    Copy,
    Reference,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewAttribute {
    #[serde(default, rename = "ref")]
    pub alias: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "type")]
    pub ty: Option<TypeInput>,
    #[serde(default)]
    pub passing: Option<PassingInput>,
}

/// Same fields as an attribute.
pub type NewParameter = NewAttribute;

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(
    deny_unknown_fields,
    expecting = "an object such as {\"type\": \"String\"} for a return value"
)]
pub struct NewReturn {
    #[serde(default)]
    pub description: Option<String>,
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
    /// In call order.
    #[serde(default)]
    pub parameters: Vec<NewParameter>,
    /// Omit if the method returns nothing worth specifying.
    #[serde(default)]
    pub returns: Option<NewReturn>,
}

// Les alias (`ref`) et les références sont expliqués une fois pour toutes dans la description de
// l'outil : répétés à chaque opération, ils alourdiraient le schéma que l'IA garde en mémoire.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// Add a system (a group with one responsibility) inside another system.
    CreateSystem {
        #[serde(default, rename = "ref")]
        alias: Option<String>,
        /// Containing system. Defaults to the root, i.e. the project itself.
        #[serde(default)]
        parent: Option<String>,
        name: String,
        /// Its responsibility, in a few words.
        #[serde(default)]
        description: String,
        /// The implementation must not use any dependency not declared from this system.
        #[serde(default)]
        strict_dependencies: bool,
    },
    /// Change a system. The root can be renamed (it is the project name) but not moved.
    UpdateSystem {
        target: String,
        /// Move the system, with its content, into this one.
        #[serde(default)]
        parent: Option<String>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        strict_dependencies: Option<bool>,
    },
    /// Add a class, optionally with all its attributes and methods.
    CreateClass {
        #[serde(default, rename = "ref")]
        alias: Option<String>,
        /// System that contains the class.
        system: String,
        name: String,
        #[serde(default)]
        description: String,
        /// The list is complete: the implementation must not add any.
        #[serde(default)]
        attributes_exhaustive: bool,
        /// Same as `attributes_exhaustive`, for the methods.
        #[serde(default)]
        methods_exhaustive: bool,
        #[serde(default)]
        attributes: Vec<NewAttribute>,
        #[serde(default)]
        methods: Vec<NewMethod>,
    },
    /// Change a class. Its members have their own operations.
    UpdateClass {
        target: String,
        /// Move the class into this system.
        #[serde(default)]
        system: Option<String>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        attributes_exhaustive: Option<bool>,
        #[serde(default)]
        methods_exhaustive: Option<bool>,
    },
    /// Add an attribute at the end of a class.
    CreateAttribute {
        #[serde(default, rename = "ref")]
        alias: Option<String>,
        class: String,
        name: String,
        #[serde(default)]
        description: String,
        #[serde(default, rename = "type")]
        ty: Option<TypeInput>,
        #[serde(default)]
        passing: Option<PassingInput>,
    },
    UpdateAttribute {
        target: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default, rename = "type")]
        ty: Option<TypeInput>,
        #[serde(default)]
        passing: Option<PassingInput>,
        /// New 0-based position among its siblings.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Add a method, with its parameters and return value, at the end of a class.
    CreateMethod {
        #[serde(default, rename = "ref")]
        alias: Option<String>,
        class: String,
        name: String,
        #[serde(default)]
        description: String,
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
        #[serde(default, rename = "type")]
        ty: Option<TypeInput>,
        #[serde(default)]
        passing: Option<PassingInput>,
    },
    /// Remove the return value of a method.
    DeleteReturn { method: String },
    /// Declare that system `from` uses system `to`. At most one per ordered pair; never between a
    /// system and its own ancestor or descendant.
    CreateDependency {
        #[serde(default, rename = "ref")]
        alias: Option<String>,
        from: String,
        to: String,
        /// What it is used for.
        #[serde(default)]
        description: String,
    },
    /// Describe a dependency. To redirect it, delete it and create another.
    UpdateDependency {
        /// A reference, or "From/Path -> To/Path".
        target: String,
        description: String,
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
fn list_or_text<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<serde_json::Value>, D::Error> {
    match serde_json::Value::deserialize(d)? {
        serde_json::Value::Array(list) => Ok(list),
        serde_json::Value::String(text) => serde_json::from_str(&text)
            .map_err(|e| D::Error::custom(format!("`operations` must be a list of objects: {e}"))),
        _ => Err(D::Error::custom("`operations` must be a list of objects")),
    }
}

/// Une erreur à renvoyer à l'IA, située dans sa liste d'opérations.
#[derive(Debug, PartialEq)]
pub struct OpError {
    pub index: usize,
    pub op: String,
    pub message: String,
}

impl std::fmt::Display for OpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "operations[{}] ({}): {} Nothing was written; fix this operation and send the whole \
             list again.",
            self.index, self.op, self.message
        )
    }
}

pub fn parse_operations(raw: &[serde_json::Value]) -> Result<Vec<Operation>, OpError> {
    raw.iter()
        .enumerate()
        .map(|(index, value)| {
            Operation::deserialize(value).map_err(|e| OpError {
                index,
                op: op_name(value),
                message: format!("{e}."),
            })
        })
        .collect()
}

pub fn op_name(value: &serde_json::Value) -> String {
    value["op"].as_str().unwrap_or("no \"op\"").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn error(value: serde_json::Value) -> String {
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

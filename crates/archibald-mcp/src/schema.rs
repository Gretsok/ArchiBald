//! Allège les schémas des outils, que l'IA garde en mémoire pendant toute la conversation.

use serde_json::{Map, Value};
use std::sync::Arc;

type Object = Map<String, Value>;

/// Retire ce qui n'apprend rien à l'IA. Le serveur, lui, vérifie toujours tout et répond par des
/// erreurs plus claires que celles d'un schéma.
pub fn lightened(schema: Arc<Object>) -> Object {
    let mut schema = Arc::unwrap_or_clone(schema);
    let closed = schema.remove("additionalProperties");
    lighten(&mut schema);
    schema.extend(closed.map(|c| ("additionalProperties".to_owned(), c)));
    schema
}

fn lighten(schema: &mut Object) {
    for key in ["$schema", "default", "format", "minimum"] {
        schema.remove(key);
    }
    if schema.get("additionalProperties") == Some(&Value::Bool(false)) {
        schema.remove("additionalProperties");
    }
    if schema.contains_key("const") {
        schema.remove("type");
    }
    if let Some(Value::String(text)) = schema.get_mut("description") {
        // Les retours à la ligne sont ceux du code source.
        *text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    let required: Vec<_> = array_items(schema, "required")
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    // Dans ces deux-là, les clés sont des noms choisis, pas des mots du schéma.
    for group in ["properties", "$defs"] {
        let Some(Value::Object(named)) = schema.get_mut(group) else {
            continue;
        };
        for (name, value) in named {
            if let Value::Object(inner) = value {
                if group == "properties" && !required.contains(name) {
                    remove_null_alternative(inner);
                }
                lighten(inner);
            }
        }
    }
    for key in ["items", "additionalProperties"] {
        if let Some(Value::Object(inner)) = schema.get_mut(key) {
            lighten(inner);
        }
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(Value::Array(all)) = schema.get_mut(key) {
            all.iter_mut()
                .filter_map(Value::as_object_mut)
                .for_each(lighten);
        }
    }
}

fn array_items<'a>(schema: &'a Object, key: &str) -> impl Iterator<Item = &'a Value> {
    schema
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

/// Un champ facultatif s'omet : annoncer qu'il accepte aussi `null` n'apporte rien.
fn remove_null_alternative(schema: &mut Object) {
    if let [Value::String(kind), Value::String(null)] =
        &array_items(schema, "type").cloned().collect::<Vec<_>>()[..]
        && null == "null"
    {
        schema.insert("type".into(), kind.as_str().into());
    }
    let choices: Vec<_> = array_items(schema, "anyOf").cloned().collect();
    if let [Value::Object(only), Value::Object(null)] = &choices[..]
        && null.get("type").is_some_and(|t| t == "null")
    {
        schema.remove("anyOf");
        schema.extend(only.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_noise_goes() {
        let heavy = json!({
            "$schema": "x", "type": "object", "additionalProperties": false, "required": ["must"],
            "properties": {
                "format": {"type": ["string", "null"], "default": null, "description": "a\nb"},
                "must": {"type": ["string", "null"]},
                "mode": {"anyOf": [{"$ref": "#/$defs/M"}, {"type": "null"}], "description": "d"},
                "count": {"type": ["integer", "null"], "format": "uint", "minimum": 0}
            },
            "$defs": {"M": {"oneOf": [{"const": "x", "type": "string"}],
                            "additionalProperties": false}}
        });
        let Value::Object(heavy) = heavy else {
            panic!()
        };
        let expected = json!({
            "type": "object", "additionalProperties": false, "required": ["must"],
            "properties": {
                "format": {"type": "string", "description": "a b"},
                "must": {"type": ["string", "null"]},
                "mode": {"$ref": "#/$defs/M", "description": "d"},
                "count": {"type": "integer"}
            },
            "$defs": {"M": {"oneOf": [{"const": "x"}]}}
        });
        assert_eq!(Value::Object(lightened(Arc::new(heavy))), expected);
    }
}

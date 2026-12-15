// A small structural check of a JSON document against a JSON Schema.
//
// The repository has no JSON Schema validator dependency, so the tests read a
// schema's own keywords instead of adding a crate: `type`, `required`,
// `properties`, `items`, `enum` and `oneOf`, plus local `$ref` pointers into
// `$defs`. Keywords outside that list (`description`, `title`, `$id`, ...)
// describe the document rather than constrain it and are ignored. The limits
// are stated where the tests use it and in the plan document.

use serde_json::Value;

/// Validate `value` against `schema` (a whole schema document).
pub fn validate(value: &Value, schema: &Value) -> Result<(), String> {
    check(value, schema, schema, "$")
}

fn check(value: &Value, schema: &Value, root: &Value, path: &str) -> Result<(), String> {
    let Some(object) = schema.as_object() else {
        return Ok(());
    };
    if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
        let target = resolve(root, reference)?;
        return check(value, target, root, path);
    }
    if let Some(allowed) = object.get("enum").and_then(Value::as_array)
        && !allowed.iter().any(|candidate| candidate == value)
    {
        return Err(format!("{path}: {value} is not one of {allowed:?}"));
    }
    if let Some(branches) = object.get("oneOf").and_then(Value::as_array) {
        let matched: Vec<usize> = branches
            .iter()
            .enumerate()
            .filter(|(_, branch)| check(value, branch, root, path).is_ok())
            .map(|(index, _)| index)
            .collect();
        if matched.len() != 1 {
            return Err(format!(
                "{path}: matched {} branches of oneOf at {matched:?}",
                matched.len()
            ));
        }
    }
    if let Some(expected) = object.get("type") {
        let matches = match expected {
            Value::String(name) => type_matches(value, name),
            Value::Array(names) => names
                .iter()
                .filter_map(Value::as_str)
                .any(|name| type_matches(value, name)),
            _ => true,
        };
        if !matches {
            return Err(format!("{path}: expected type {expected}, got {value}"));
        }
    }
    if let Some(required) = object.get("required").and_then(Value::as_array)
        && let Some(value_object) = value.as_object()
    {
        for key in required.iter().filter_map(Value::as_str) {
            if !value_object.contains_key(key) {
                return Err(format!("{path}: missing required key {key}"));
            }
        }
    }
    if let (Some(properties), Some(value_object)) = (
        object.get("properties").and_then(Value::as_object),
        value.as_object(),
    ) {
        for (key, subschema) in properties {
            if let Some(inner) = value_object.get(key) {
                check(inner, subschema, root, &format!("{path}.{key}"))?;
            }
        }
    }
    if let (Some(items), Some(array)) = (object.get("items"), value.as_array()) {
        for (index, item) in array.iter().enumerate() {
            check(item, items, root, &format!("{path}[{index}]"))?;
        }
    }
    Ok(())
}

fn resolve<'a>(root: &'a Value, reference: &str) -> Result<&'a Value, String> {
    let pointer = reference
        .strip_prefix('#')
        .ok_or_else(|| format!("only local $ref pointers are supported: {reference}"))?;
    root.pointer(pointer)
        .ok_or_else(|| format!("unresolved $ref: {reference}"))
}

fn type_matches(value: &Value, name: &str) -> bool {
    match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "number" => value.is_number(),
        "integer" => value.is_i64() || value.is_u64(),
        "null" => value.is_null(),
        _ => true,
    }
}

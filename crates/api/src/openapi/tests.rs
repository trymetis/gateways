use serde_json::Value;

use super::*;

fn references(value: &Value) -> Vec<String> {
    match value {
        Value::Object(fields) => fields
            .iter()
            .flat_map(|(name, field)| match field {
                Value::String(target) if name == "$ref" => vec![target.clone()],
                other => references(other),
            })
            .collect(),
        Value::Array(items) => items.iter().flat_map(references).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn every_schema_the_spec_refers_to_is_in_it() {
    let spec = serde_json::to_value(ApiDoc::openapi()).unwrap();
    let missing: Vec<String> = references(&spec)
        .into_iter()
        .filter(|target| spec.pointer(target.trim_start_matches('#')).is_none())
        .collect();
    assert_eq!(missing, Vec::<String>::new());
}

#[test]
fn a_plain_string_or_number_is_never_a_schema_of_its_own() {
    let spec = serde_json::to_value(ApiDoc::openapi()).unwrap();
    let plain: Vec<&String> = spec["components"]["schemas"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, schema)| {
            matches!(
                schema["type"].as_str(),
                Some("string" | "integer" | "number")
            ) && schema.get("enum").is_none()
        })
        .map(|(name, _)| name)
        .collect();
    assert_eq!(plain, Vec::<&String>::new());
}

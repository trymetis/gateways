use std::collections::{BTreeMap, BTreeSet};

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

fn operations(spec: &Value) -> Vec<&Value> {
    spec["paths"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|item| item.as_object().unwrap().values())
        .collect()
}

#[test]
fn no_two_routes_share_an_operation_id() {
    let spec = serde_json::to_value(ApiDoc::openapi()).unwrap();
    let mut routes: BTreeMap<&str, usize> = BTreeMap::new();
    for operation in operations(&spec) {
        *routes
            .entry(operation["operationId"].as_str().unwrap())
            .or_default() += 1;
    }
    let shared: Vec<&str> = routes
        .into_iter()
        .filter(|&(_, count)| count > 1)
        .map(|(id, _)| id)
        .collect();
    assert_eq!(shared, Vec::<&str>::new());
}

fn reached(spec: &Value, from: &[&Value]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut waiting: Vec<String> = from.iter().flat_map(|value| references(value)).collect();
    while let Some(target) = waiting.pop() {
        if found.insert(target.clone()) {
            waiting.extend(references(
                spec.pointer(target.trim_start_matches('#')).unwrap(),
            ));
        }
    }
    found
}

fn optional_nulls(schema: &Value) -> Vec<String> {
    let nested = ["allOf", "oneOf"]
        .into_iter()
        .filter_map(|key| schema[key].as_array())
        .flatten()
        .flat_map(optional_nulls);
    let required: Vec<&str> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    schema["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, field)| {
            let null = Value::from("null");
            let nullable = field["type"]
                .as_array()
                .is_some_and(|types| types.contains(&null))
                || field["oneOf"]
                    .as_array()
                    .is_some_and(|options| options.iter().any(|option| option["type"] == null));
            nullable && !required.contains(&name.as_str())
        })
        .map(|(name, _)| name.clone())
        .chain(nested)
        .collect()
}

#[test]
fn a_field_the_gateway_always_answers_is_required_even_when_it_is_null() {
    let spec = serde_json::to_value(ApiDoc::openapi()).unwrap();
    let operations = operations(&spec);
    let taken: Vec<&Value> = operations
        .iter()
        .flat_map(|operation| [&operation["requestBody"], &operation["parameters"]])
        .collect();
    let taken = reached(&spec, &taken);
    let left_out: Vec<(String, String)> = spec["components"]["schemas"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(name, _)| !taken.contains(&format!("#/components/schemas/{name}")))
        .flat_map(|(name, schema)| {
            optional_nulls(schema)
                .into_iter()
                .map(|field| (name.clone(), field))
        })
        .collect();
    assert_eq!(
        left_out,
        ["issued_token_type", "refresh_token"]
            .map(|field| ("TokenResponse".to_owned(), field.to_owned()))
    );
}

#[test]
fn every_answer_with_a_body_names_its_media_type() {
    let spec = serde_json::to_value(ApiDoc::openapi()).unwrap();
    let unnamed: Vec<&str> = operations(&spec)
        .into_iter()
        .filter(|operation| {
            let answer = &operation["responses"]["200"];
            answer.is_object() && answer["content"].is_null()
        })
        .map(|operation| operation["operationId"].as_str().unwrap())
        .collect();
    assert_eq!(unnamed, ["revoke"]);
}

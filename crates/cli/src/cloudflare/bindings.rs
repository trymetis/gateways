use std::collections::HashMap;

use serde_json::{Value, json};

use super::api::Binding;

const PLAIN_TEXT: &str = "plain_text";

pub fn plain(name: &str, text: &str) -> Value {
    json!({ "type": PLAIN_TEXT, "name": name, "text": text })
}

pub fn secret(name: &str, text: &str) -> Value {
    json!({ "type": "secret_text", "name": name, "text": text })
}

pub fn over(existing: &[Binding], wanted: Vec<Value>, dropped: Option<&str>) -> Vec<Value> {
    let inherited: Vec<Value> = existing
        .iter()
        .map(|binding| binding.name.as_str())
        .filter(|name| Some(*name) != dropped)
        .filter(|name| wanted.iter().all(|wanted| wanted["name"] != **name))
        .map(|name| json!({ "type": "inherit", "name": name }))
        .collect();
    wanted.into_iter().chain(inherited).collect()
}

pub fn readable(existing: &[Binding]) -> HashMap<String, String> {
    existing
        .iter()
        .filter(|binding| binding.kind == PLAIN_TEXT)
        .filter_map(|binding| Some((binding.name.clone(), binding.text.clone()?)))
        .collect()
}

#[cfg(test)]
mod tests;

use serde_json::Value;

use super::check::Failure;

pub fn string(value: &Value, pointer: &str) -> Result<String, Failure> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| Failure::new(format!("the answer has no text at {pointer}: {value}")))
}

pub fn list(value: &Value, pointer: &str) -> Result<Vec<Value>, Failure> {
    value
        .pointer(pointer)
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| Failure::new(format!("the answer has no list at {pointer}: {value}")))
}

pub fn items(value: &Value) -> Result<Vec<Value>, Failure> {
    list(value, "/items")
}

#[must_use]
pub fn find<'a>(list: &'a [Value], field: &str, expected: &str) -> Option<&'a Value> {
    list.iter()
        .find(|item| item.get(field).and_then(Value::as_str) == Some(expected))
}

#[cfg(test)]
mod tests;

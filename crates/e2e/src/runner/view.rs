use serde_json::Value;

use super::check::Failure;

pub fn string(value: &Value, pointer: &str) -> Result<String, Failure> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| Failure::new(format!("the answer has no text at {pointer}: {value}")))
}

pub fn items(value: &Value) -> Result<Vec<Value>, Failure> {
    value
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| Failure::new(format!("the answer has no items: {value}")))
}

#[must_use]
pub fn find<'a>(list: &'a [Value], field: &str, expected: &str) -> Option<&'a Value> {
    list.iter()
        .find(|item| item.get(field).and_then(Value::as_str) == Some(expected))
}

pub fn path_within(base: &str, link: &str) -> Result<String, Failure> {
    let path = |address: &str| {
        url::Url::parse(address)
            .map(|address| address.path().trim_end_matches('/').to_owned())
            .map_err(|error| Failure::new(format!("{address} is no address: {error}")))
    };
    let (base, whole) = (path(base)?, path(link)?);
    whole
        .strip_prefix(&base)
        .map(str::to_owned)
        .ok_or_else(|| Failure::new(format!("{link} is not under {base}")))
}

#[cfg(test)]
mod tests;

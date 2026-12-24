use std::fmt::Write;

use metis_gateway_contract::page::{Cursor, Page};

use crate::database::{DatabaseError, Row};

fn hex(text: &str) -> String {
    text.bytes().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

fn unhex(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let decoded = bytes
        .chunks(2)
        .map(|pair| {
            std::str::from_utf8(pair)
                .ok()
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
        })
        .collect::<Option<Vec<u8>>>()?;
    String::from_utf8(decoded).ok()
}

pub fn encode(parts: &[String]) -> Option<Cursor> {
    let joined = parts
        .iter()
        .map(|part| hex(part))
        .collect::<Vec<_>>()
        .join(".");
    if joined.is_empty() {
        return None;
    }
    joined.parse().ok()
}

pub fn decode(cursor: Option<&Cursor>, parts: usize) -> Option<Vec<String>> {
    let cursor = cursor?;
    let decoded = cursor
        .as_str()
        .split('.')
        .map(unhex)
        .collect::<Option<Vec<String>>>()?;
    (decoded.len() == parts).then_some(decoded)
}

pub enum Start {
    First,
    After(Vec<String>),
    Unreadable,
}

pub fn start(cursor: Option<&Cursor>, parts: usize) -> Start {
    match cursor {
        None => Start::First,
        Some(_) => decode(cursor, parts).map_or(Start::Unreadable, Start::After),
    }
}

pub fn integer(part: &str) -> Option<i64> {
    part.parse().ok()
}

pub fn page<T>(
    rows: &[Row],
    limit: usize,
    read: impl Fn(&Row) -> Result<T, DatabaseError>,
    key: impl Fn(&Row) -> Result<Vec<String>, DatabaseError>,
) -> Result<Page<T>, DatabaseError> {
    let more = rows.len() > limit;
    let kept: Vec<&Row> = rows.iter().take(limit).collect();
    let next = match (more, kept.last()) {
        (true, Some(last)) => encode(&key(last)?),
        _ => None,
    };
    let items = kept
        .into_iter()
        .map(read)
        .collect::<Result<Vec<T>, DatabaseError>>()?;
    Ok(Page { items, next })
}

pub const fn empty<T>() -> Page<T> {
    Page {
        items: Vec::new(),
        next: None,
    }
}

pub fn name_key(row: &Row) -> Result<Vec<String>, DatabaseError> {
    Ok(vec![row.text(3)?, row.integer(0)?.to_string()])
}

use metis_gateway_macros::statement_fields;

use crate::database::Statement;
use crate::migrate::Component;
use crate::search::Search;

#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub id: &'static str,
    pub component: Component,
    pub statements: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct After {
    pub key: i64,
    pub seq: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub from: i64,
    pub to: i64,
}

pub type Render = fn(&Search) -> Statement;

#[statement_fields("sqlite", "postgres")]
#[derive(Debug, Clone, Copy)]
pub struct Statements {
    pub search: Render,
}

#[cfg(test)]
mod tests;

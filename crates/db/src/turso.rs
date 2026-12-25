mod search;

use metis_gateway_macros::statements;

use crate::statements::Statements;

pub const STATEMENTS: Statements = statements!("sqlite", "turso", search: search::render);

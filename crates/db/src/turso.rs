pub mod migrations;
mod search;

use crate::sqlite;
use crate::statements::Statements;

pub const STATEMENTS: Statements = Statements {
    migrations: migrations::MIGRATIONS,
    search: search::render,
    ..sqlite::STATEMENTS
};

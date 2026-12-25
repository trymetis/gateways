use std::collections::HashSet;

use super::{Component, pending};
use crate::sqlite;

fn ids(components: &[Component], applied: &[&str]) -> Vec<&'static str> {
    let applied: HashSet<String> = applied.iter().map(|&id| id.to_owned()).collect();
    pending(sqlite::STATEMENTS.migrations, components, &applied)
        .into_iter()
        .map(|migration| migration.id)
        .collect()
}

#[test]
fn a_gateway_creates_only_the_tables_of_the_components_it_serves() {
    assert_eq!(
        ids(&[Component::Accounts, Component::Drive], &[]),
        ["0000_accounts", "0005_drive", "0009_drive_search"]
    );
}

#[test]
fn an_applied_migration_is_not_applied_again() {
    assert_eq!(
        ids(
            &[Component::Accounts, Component::Drive],
            &["0000_accounts", "0005_drive"]
        ),
        ["0009_drive_search"]
    );
}

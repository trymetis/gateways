use clap::CommandFactory;
use clap::error::ErrorKind;

use super::*;

fn refused(line: &[&str]) -> ErrorKind {
    let line = [&["metis-gateway"], line].concat();
    Cli::try_parse_from(line).unwrap_err().kind()
}

#[test]
fn the_commands_and_their_options_do_not_clash() {
    Cli::command().debug_assert();
}

#[test]
fn an_update_that_changes_nothing_is_refused() {
    assert_eq!(
        refused(&["client", "update", "client-7"]),
        ErrorKind::MissingRequiredArgument
    );
}

#[test]
fn a_value_is_not_both_set_and_removed() {
    let domain = ["--domain", "kilnworks.test", "--remove-domain"];
    assert_eq!(
        refused(&[&["client", "update", "client-7"], &domain[..]].concat()),
        ErrorKind::ArgumentConflict
    );
    assert_eq!(
        refused(&["account", "rename", "ana", "Ana Rivas", "--remove"]),
        ErrorKind::ArgumentConflict
    );
}

#[test]
fn a_picture_needs_a_file_or_its_removal() {
    assert_eq!(
        refused(&["account", "avatar", "ana"]),
        ErrorKind::MissingRequiredArgument
    );
    assert_eq!(
        refused(&["account", "avatar", "ana", "--remove", "--fill", "36c"]),
        ErrorKind::ArgumentConflict
    );
}

#[test]
fn the_admin_key_is_never_sent_in_the_clear() {
    assert_eq!(
        refused(&["status", "--url", "http://gateway.kilnworks.test"]),
        ErrorKind::ValueValidation
    );
}

#[test]
fn a_region_is_taken_only_where_a_gateway_is_found_by_its_domain() {
    assert_eq!(
        refused(&["status", "--region", "eu-west-1"]),
        ErrorKind::MissingRequiredArgument
    );
}

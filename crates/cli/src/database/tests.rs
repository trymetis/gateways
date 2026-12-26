use super::*;

#[test]
fn the_address_names_the_database_the_release_is_built_for() {
    let drivers = [
        "postgres://gateway@db.kilnworks.test/gateway",
        "postgresql://gateway@db.kilnworks.test/gateway",
        "libsql://kiln.turso.io",
    ]
    .map(|url| driver(url).unwrap());
    assert_eq!(drivers, ["postgres", "postgres", "libsql"]);
}

#[test]
fn a_database_a_function_cannot_reach_is_refused() {
    for url in ["/mnt/data/gateway.db", "mysql://db.kilnworks.test/gateway"] {
        assert!(driver(url).is_err(), "{url}");
    }
}

use super::*;

fn vars(list: &[(&str, &str)]) -> HashMap<String, String> {
    list.iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

fn names(environment: &Environment) -> Vec<&str> {
    environment.keys().map(String::as_str).collect()
}

#[test]
fn a_running_gateways_settings_are_taken_whole_and_nothing_else_is() {
    let vars = vars(&[
        ("GATEWAY_DOMAIN", "kilnworks.test"),
        ("GATEWAY_TOKEN_KEY", "glaze"),
        ("DRIVE_MAX_BYTES", "5120"),
        ("DATABASE_READERS", "2"),
        ("MAIL_EMPTY_TRASH_DAYS", "45"),
        ("STORAGE_TRANSFER", "relay"),
        ("RESEND_POLL_SECONDS", ""),
        ("METIS_GATEWAY_ADMIN_KEY", "mgk_lantern"),
        ("PATH", "/usr/bin"),
    ]);
    let current = current(&vars, &"kilnworks.test".parse().unwrap()).unwrap();
    assert_eq!(
        names(&current),
        [
            "DATABASE_READERS",
            "DRIVE_MAX_BYTES",
            "GATEWAY_DOMAIN",
            "GATEWAY_TOKEN_KEY",
            "MAIL_EMPTY_TRASH_DAYS",
            "STORAGE_TRANSFER",
        ]
    );
}

#[test]
fn another_domains_settings_are_never_taken_over() {
    let vars = vars(&[
        ("GATEWAY_DOMAIN", "lanternworks.net"),
        ("GATEWAY_TOKEN_KEY", "glaze"),
        ("DATABASE_URL", "libsql://kiln.turso.io"),
    ]);
    assert_eq!(current(&vars, &"kilnworks.test".parse().unwrap()), None);
    assert_eq!(names(&given(&vars)), ["DATABASE_URL"]);
}

#[test]
fn a_gateway_that_keeps_everything_itself_needs_the_volume() {
    let run = run(Environment::new(), Some("0.2.0")).unwrap();
    assert_eq!(
        (run.image.as_deref(), run.volume),
        (
            Some("ghcr.io/trymetis/metis-gateway-resend:v0.2.0-sqlite-local"),
            Some("/data")
        )
    );
}

#[test]
fn a_gateway_that_keeps_nothing_itself_needs_no_volume() {
    let elsewhere = Environment::from([
        (
            "DATABASE_URL".to_owned(),
            "postgres://db.kilnworks.test/gateway".to_owned(),
        ),
        ("S3_BUCKET".to_owned(), "kiln".to_owned()),
    ]);
    let run = run(elsewhere, Some("0.2.0")).unwrap();
    assert_eq!(
        (run.image.as_deref(), run.volume),
        (
            Some("ghcr.io/trymetis/metis-gateway-resend:v0.2.0-postgres-s3"),
            None
        )
    );
}

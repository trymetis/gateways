use metis_gateway_stores::SharedSettings;

use super::*;

fn defaulted(vars: &[(&str, &str)]) -> HashMap<String, String> {
    let vars = vars
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    with_defaults(vars, "127.0.0.1:9417".parse().unwrap()).unwrap()
}

#[test]
fn a_gateway_with_no_variables_reads_its_settings() {
    let vars = defaulted(&[]);
    let shared = SharedSettings::from_vars(&vars).unwrap();
    assert_eq!(
        (
            shared.domain.as_str(),
            vars["GATEWAY_URL"].as_str(),
            vars["GATEWAY_ADMIN_KEY_SHA256"].as_str(),
        ),
        (
            "gateway.test",
            "http://localhost:9417",
            "62a3604c80c1afe8497d6f93c45a61ed9e225ceee3fe382ae6f34e21cd9b6add",
        )
    );
}

#[test]
fn a_variable_that_is_set_wins_and_a_blank_one_does_not() {
    let vars = defaulted(&[
        ("GATEWAY_DOMAIN", "kilnworks.test"),
        ("GATEWAY_URL", "  "),
        ("DRIVE_MAX_BYTES", "1000"),
    ]);
    assert_eq!(
        (
            vars["GATEWAY_DOMAIN"].as_str(),
            vars["GATEWAY_URL"].as_str(),
            vars["DRIVE_MAX_BYTES"].as_str(),
        ),
        ("kilnworks.test", "http://localhost:9417", "1000")
    );
}

#[test]
fn each_start_has_its_own_keys() {
    let (first, second) = (defaulted(&[]), defaulted(&[]));
    assert_ne!(first["GATEWAY_TOKEN_KEY"], second["GATEWAY_TOKEN_KEY"]);
    assert_ne!(
        first["GATEWAY_SIGNING_KEYS"],
        second["GATEWAY_SIGNING_KEYS"]
    );
}

#[test]
fn the_gateway_listens_on_this_machine_only_until_told_otherwise() {
    let own = TestSettings::from_vars(&HashMap::new()).unwrap();
    assert_eq!(own.listen, "127.0.0.1:8080".parse().unwrap());
}

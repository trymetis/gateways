use super::*;

const SEED: &str = "nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A";
const ADMIN_HASH: &str = "9a8cbc3d0e7f4b1c2a6d5e8f7a9b0c1d2e3f4a5b6c7d8e9f0a1b2c3d4e5f6a7b";

fn vars(extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = [
        (DOMAIN, "QuillFeather.org"),
        (URL, "https://gw.quillfeather.org"),
        (ADMIN_KEY_SHA256, ADMIN_HASH),
        (TOKEN_KEY, "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc"),
        (SIGNING_KEYS, SEED),
    ]
    .iter()
    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
    .collect();
    vars.retain(|(name, _)| !extra.iter().any(|(other, _)| other == name));
    vars.extend(
        extra
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    );
    vars
}

#[test]
fn settings_are_read_from_the_named_variables() {
    let loaded = load(vars(&[]), 6_291_456).unwrap();
    assert_eq!(
        (
            loaded.settings.domain.as_str(),
            loaded.settings.public_url.as_str(),
            loaded.settings.admin_key.bytes()[..2].to_vec(),
            loaded.settings.max_body_bytes,
            loaded.drive_transfer,
            format!("{:?}", loaded.settings.signing_keys),
        ),
        (
            "quillfeather.org",
            "https://gw.quillfeather.org/",
            vec![0x9a, 0x8c],
            6_291_456,
            Transfer::Relay,
            r#"["kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k"]"#.to_owned(),
        )
    );
}

#[test]
fn the_body_limit_and_transfer_can_be_set() {
    let loaded = load(
        vars(&[(MAX_BODY_BYTES, "1048576"), (DRIVE_TRANSFER, "links")]),
        6_291_456,
    )
    .unwrap();
    assert_eq!(
        (loaded.settings.max_body_bytes, loaded.drive_transfer),
        (1_048_576, Transfer::Links)
    );
}

#[test]
fn several_signing_keys_are_read_in_order() {
    let second = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";
    let loaded = load(vars(&[(SIGNING_KEYS, &format!("{SEED}, {second}"))]), 1).unwrap();
    assert_eq!(loaded.settings.signing_keys.all().len(), 2);
}

#[test]
fn each_bad_value_is_refused_by_its_own_error() {
    let refused = |extra: &[(&str, &str)]| load(vars(extra), 1).unwrap_err().to_string();
    assert_eq!(
        [
            refused(&[(ADMIN_KEY_SHA256, "not-hex")]),
            refused(&[(TOKEN_KEY, "short")]),
            refused(&[(SIGNING_KEYS, "short")]),
            refused(&[(MAX_BODY_BYTES, "lots")]),
            refused(&[(DRIVE_TRANSFER, "carrier-pigeon")]),
            refused(&[(URL, "ftp://gw.quillfeather.org")]),
        ],
        [
            ConfigError::AdminKey.to_string(),
            ConfigError::TokenKey.to_string(),
            ConfigError::SigningKey.to_string(),
            ConfigError::MaxBodyBytes.to_string(),
            ConfigError::DriveTransfer.to_string(),
            ConfigError::Url(metis_gateway_contract::web::WebUrlError::Scheme).to_string(),
        ]
    );
}

#[test]
fn the_sign_in_and_link_settings_default_when_unset() {
    let loaded = load(vars(&[]), 1).unwrap();
    assert_eq!(
        loaded.accounts,
        Policy {
            throttle: Throttle {
                free_attempts: 10,
                first_wait: SignedDuration::from_secs(60),
                longest_wait: SignedDuration::from_secs(3600),
            },
            link_lifetime: SignedDuration::from_secs(86_400),
        }
    );
}

#[test]
fn the_sign_in_and_link_settings_can_be_set() {
    let loaded = load(
        vars(&[
            (SIGN_IN_FREE_ATTEMPTS, "5"),
            (SIGN_IN_FIRST_WAIT_SECONDS, "45"),
            (SIGN_IN_LONGEST_WAIT_SECONDS, " 900 "),
            (LINK_LIFETIME_SECONDS, "7200"),
        ]),
        1,
    )
    .unwrap();
    assert_eq!(
        loaded.accounts,
        Policy {
            throttle: Throttle {
                free_attempts: 5,
                first_wait: SignedDuration::from_secs(45),
                longest_wait: SignedDuration::from_secs(900),
            },
            link_lifetime: SignedDuration::from_secs(7200),
        }
    );
}

#[test]
fn each_bad_sign_in_or_link_value_is_refused_by_its_own_error() {
    let refused = |extra: &[(&str, &str)]| load(vars(extra), 1).unwrap_err().to_string();
    assert_eq!(
        [
            refused(&[(SIGN_IN_FREE_ATTEMPTS, "many")]),
            refused(&[(SIGN_IN_FIRST_WAIT_SECONDS, "0")]),
            refused(&[
                (SIGN_IN_FIRST_WAIT_SECONDS, "45"),
                (SIGN_IN_LONGEST_WAIT_SECONDS, "30"),
            ]),
            refused(&[(LINK_LIFETIME_SECONDS, "-5")]),
        ],
        [
            ConfigError::FreeAttempts.to_string(),
            ConfigError::FirstWait.to_string(),
            ConfigError::LongestWait.to_string(),
            ConfigError::LinkLifetime.to_string(),
        ]
    );
}

#[test]
fn a_missing_variable_is_refused() {
    let mut missing = vars(&[]);
    missing.retain(|(name, _)| name != DOMAIN);
    assert!(matches!(load(missing, 1), Err(ConfigError::Read(_))));
}

#[test]
fn the_admin_key_hash_is_the_lowercase_hex_sha256_of_the_key() {
    assert_eq!(
        admin_key_sha256("mga_kiln-shift-token"),
        "e58813b0a6f88355b3c98b83e30691e0dbd6177755d9068be12802772194ead1"
    );
}

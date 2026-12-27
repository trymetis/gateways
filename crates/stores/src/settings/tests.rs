use std::collections::HashMap;

use jiff::SignedDuration;
use metis_gateway_config::{SettingError, ValueError};

use super::*;

const SEED: &str = "nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A";
const SECOND_SEED: &str = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";
const ADMIN_HASH: &str = "9a8cbc3d0e7f4b1c2a6d5e8f7a9b0c1d2e3f4a5b6c7d8e9f0a1b2c3d4e5f6a7b";

fn vars(extra: &[(&str, &str)]) -> HashMap<String, String> {
    let mut vars: HashMap<String, String> = [
        ("GATEWAY_DOMAIN", "QuillFeather.org"),
        ("GATEWAY_URL", "https://gw.quillfeather.org"),
        ("GATEWAY_ADMIN_KEY_SHA256", ADMIN_HASH),
        (
            "GATEWAY_TOKEN_KEY",
            "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc",
        ),
        ("GATEWAY_SIGNING_KEYS", SEED),
    ]
    .iter()
    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
    .collect();
    vars.extend(
        extra
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    );
    vars
}

fn read(extra: &[(&str, &str)]) -> Result<SharedSettings, SettingError> {
    SharedSettings::from_vars(&vars(extra))
}

fn invalid(name: &'static str, reason: &impl ToString) -> SettingError {
    SettingError::Invalid {
        name,
        reason: reason.to_string(),
    }
}

#[test]
fn settings_are_read_from_the_named_variables() {
    let shared = read(&[]).unwrap();
    assert_eq!(
        (
            shared.domain.as_str(),
            shared.url.as_str(),
            shared.admin_key_hash.0[..2].to_vec(),
            shared.token_key.0[..2].to_vec(),
            shared.signing_keys.0.len(),
            shared.max_body_bytes,
        ),
        (
            "quillfeather.org",
            "https://gw.quillfeather.org/",
            vec![0x9a, 0x8c],
            vec![0x07, 0x07],
            1,
            None,
        )
    );
}

#[test]
fn the_body_limit_can_be_set() {
    let shared = read(&[("GATEWAY_MAX_BODY_BYTES", "1048576")]).unwrap();
    assert_eq!(shared.max_body_bytes, Some(1_048_576));
}

#[test]
fn several_signing_seeds_are_read_in_order() {
    let shared = read(&[("GATEWAY_SIGNING_KEYS", &format!("{SEED}, {SECOND_SEED}"))]).unwrap();
    assert_eq!(
        shared
            .signing_keys
            .0
            .iter()
            .map(|seed| seed[0])
            .collect::<Vec<_>>(),
        [0x9d, 0x01]
    );
}

#[test]
fn each_bad_value_is_refused_naming_its_setting() {
    let refused = |extra: &[(&str, &str)]| read(extra).unwrap_err();
    assert_eq!(
        [
            refused(&[("GATEWAY_ADMIN_KEY_SHA256", "not-hex")]),
            refused(&[("GATEWAY_TOKEN_KEY", "short")]),
            refused(&[("GATEWAY_SIGNING_KEYS", "short")]),
            refused(&[("GATEWAY_SIGN_IN_FIRST_WAIT_SECONDS", "0")]),
            refused(&[("GATEWAY_URL", "ftp://gw.quillfeather.org")]),
        ],
        [
            invalid("GATEWAY_ADMIN_KEY_SHA256", &ValueError::Hex),
            invalid("GATEWAY_TOKEN_KEY", &ValueError::Base64),
            invalid("GATEWAY_SIGNING_KEYS", &ValueError::Seeds),
            invalid("GATEWAY_SIGN_IN_FIRST_WAIT_SECONDS", &ValueError::Seconds),
            invalid(
                "GATEWAY_URL",
                &metis_gateway_contract::web::WebUrlError::Scheme
            ),
        ]
    );
}

#[test]
fn a_missing_variable_is_refused_naming_it() {
    let mut missing = vars(&[]);
    missing.remove("GATEWAY_DOMAIN");
    assert_eq!(
        SharedSettings::from_vars(&missing).unwrap_err(),
        SettingError::Missing {
            name: "GATEWAY_DOMAIN"
        }
    );
}

#[test]
fn a_blank_variable_counts_as_unset() {
    let shared = read(&[("GATEWAY_MAX_BODY_BYTES", "  ")]).unwrap();
    assert_eq!(shared.max_body_bytes, None);
}

#[test]
fn the_sign_in_and_link_settings_default_when_unset() {
    assert_eq!(
        read(&[]).unwrap().policy().unwrap(),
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
    let shared = read(&[
        ("GATEWAY_SIGN_IN_FREE_ATTEMPTS", "5"),
        ("GATEWAY_SIGN_IN_FIRST_WAIT_SECONDS", "45"),
        ("GATEWAY_SIGN_IN_LONGEST_WAIT_SECONDS", " 900 "),
        ("GATEWAY_LINK_LIFETIME_SECONDS", "7200"),
    ])
    .unwrap();
    assert_eq!(
        shared.policy().unwrap(),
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
fn a_longest_wait_below_the_first_is_refused() {
    let shared = read(&[
        ("GATEWAY_SIGN_IN_FIRST_WAIT_SECONDS", "45"),
        ("GATEWAY_SIGN_IN_LONGEST_WAIT_SECONDS", "30"),
    ])
    .unwrap();
    assert_eq!(shared.policy(), Err(SharedSettingsError::LongestWait));
}

#[test]
fn the_shared_names_are_the_gateway_variables_in_field_order() {
    assert_eq!(
        SharedSettings::names(),
        [
            "GATEWAY_DOMAIN",
            "GATEWAY_URL",
            "GATEWAY_ADMIN_KEY_SHA256",
            "GATEWAY_TOKEN_KEY",
            "GATEWAY_SIGNING_KEYS",
            "GATEWAY_MAX_BODY_BYTES",
            "GATEWAY_SIGN_IN_FREE_ATTEMPTS",
            "GATEWAY_SIGN_IN_FIRST_WAIT_SECONDS",
            "GATEWAY_SIGN_IN_LONGEST_WAIT_SECONDS",
            "GATEWAY_LINK_LIFETIME_SECONDS",
        ]
    );
}

fn drive(pairs: &[(&str, &str)]) -> Result<DriveSettings, SettingError> {
    DriveSettings::load(
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    )
}

#[test]
fn an_unset_drive_leaves_the_transfer_to_the_store() {
    assert_eq!(
        drive(&[]).unwrap(),
        DriveSettings {
            transfer: None,
            max_bytes: None,
            part_size: 16_777_216,
            link_lifetime: Seconds(SignedDuration::from_secs(3600)),
            empty_trash_days: None,
        }
    );
}

#[test]
fn the_drive_settings_can_be_set() {
    assert_eq!(
        drive(&[
            ("DRIVE_TRANSFER", "relay"),
            ("DRIVE_MAX_BYTES", "5368709120"),
            ("DRIVE_PART_BYTES", "8388608"),
            ("DRIVE_LINK_SECONDS", "600"),
            ("DRIVE_EMPTY_TRASH_DAYS", "90"),
        ])
        .unwrap(),
        DriveSettings {
            transfer: Some(Transfer::Relay),
            max_bytes: Some(5_368_709_120),
            part_size: 8_388_608,
            link_lifetime: Seconds(SignedDuration::from_secs(600)),
            empty_trash_days: NonZeroU16::new(90),
        }
    );
}

#[test]
fn the_log_level_is_info_until_gateway_log_level_names_another() {
    let level = |pairs: &[(&str, &str)]| {
        LogSettings::from_vars(
            &pairs
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect::<HashMap<_, _>>(),
        )
        .map(|settings| settings.log_level)
    };
    assert_eq!(
        (
            level(&[]),
            level(&[("GATEWAY_LOG_LEVEL", "debug")]),
            level(&[("GATEWAY_LOG_LEVEL", "loud")]).is_err()
        ),
        (Ok(LevelFilter::INFO), Ok(LevelFilter::DEBUG), true)
    );
}

#[test]
fn trash_is_kept_unless_a_number_of_days_is_set() {
    let days = |mail: &str, drive: &str| {
        let vars = vars(&[
            ("MAIL_EMPTY_TRASH_DAYS", mail),
            ("DRIVE_EMPTY_TRASH_DAYS", drive),
        ]);
        let mail = MailSettings::from_vars(&vars)?.empty_trash_days;
        let drive = DriveSettings::from_vars(&vars)?.empty_trash_days;
        Ok::<_, SettingError>((mail, drive))
    };
    assert_eq!(days("", "").unwrap(), (None, None));
    assert_eq!(
        days("30", "90").unwrap(),
        (NonZeroU16::new(30), NonZeroU16::new(90))
    );
    for wrong in ["0", "soon"] {
        assert!(days(wrong, "").is_err() && days("", wrong).is_err());
    }
}

use super::*;

fn stored(extra: &[(&str, &str)]) -> HashMap<String, String> {
    [
        ("GATEWAY_DOMAIN", "kilnworks.test"),
        ("GATEWAY_URL", "https://gateway.kilnworks.test"),
    ]
    .iter()
    .chain(extra)
    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
    .collect()
}

fn refusal(text: &str) -> String {
    text.parse::<Change>().unwrap_err().to_string()
}

#[test]
fn a_setting_without_a_value_is_cleared() {
    let cleared = Change {
        name: "DRIVE_MAX_BYTES".to_owned(),
        value: None,
    };
    assert_eq!("DRIVE_MAX_BYTES=".parse::<Change>().unwrap(), cleared);
}

#[test]
fn a_name_no_gateway_reads_is_refused() {
    assert_eq!(
        [
            refusal("DRIVE_MAX_BITES=5120"),
            refusal("GATEWAY_TOKEN_KEY=glaze"),
            refusal("DRIVE_MAX_BYTES"),
        ],
        [
            "no setting of a gateway is named DRIVE_MAX_BITES",
            "GATEWAY_TOKEN_KEY is kept by `add` and `rotate`",
            "a setting is given as NAME=VALUE",
        ]
    );
}

#[test]
fn a_setting_of_resends_gateway_is_refused_for_the_others() {
    let refused = |text: &str| {
        let change: Change = text.parse().unwrap();
        change
            .for_any_gateway()
            .err()
            .map(|error| error.to_string())
    };
    assert_eq!(
        refused("RESEND_POLL_SECONDS=45"),
        Some(
            "only a gateway that sends through Resend has the setting RESEND_POLL_SECONDS"
                .to_owned()
        )
    );
    assert_eq!(refused("DRIVE_MAX_BYTES=5120"), None);
}

#[test]
fn a_value_the_gateway_would_not_start_with_is_refused() {
    let check = |text: &str| text.parse::<Change>().unwrap().check(stored(&[]));
    assert!(check("DRIVE_MAX_BYTES=5120").is_ok());
    assert!(matches!(
        check("DRIVE_MAX_BYTES=plenty"),
        Err(ChangeError::Value(_))
    ));
    assert!(matches!(
        check("GATEWAY_LOG_LEVEL=loud"),
        Err(ChangeError::Value(_))
    ));
}

#[test]
fn a_value_is_checked_beside_the_ones_already_set() {
    let first = "GATEWAY_SIGN_IN_FIRST_WAIT_SECONDS=90"
        .parse::<Change>()
        .unwrap();
    let longest = |seconds| stored(&[("GATEWAY_SIGN_IN_LONGEST_WAIT_SECONDS", seconds)]);
    assert!(first.check(longest("120")).is_ok());
    assert!(matches!(
        first.check(longest("60")),
        Err(ChangeError::Together(_))
    ));
}

#[test]
fn a_new_signing_key_is_put_before_the_last_one_only() {
    assert_eq!(signing_keys("glaze", None), "glaze");
    assert_eq!(signing_keys("glaze", Some("slip,kiln")), "glaze,slip");
}

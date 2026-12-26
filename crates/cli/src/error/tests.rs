use reqwest::StatusCode;

use super::*;

#[test]
fn an_error_reads_as_a_sentence_and_keeps_a_settings_name() {
    let missing = SettingError::Missing {
        name: "METIS_GATEWAY_ADMIN_KEY",
    };
    assert_eq!(
        [CliError::from(missing).text(), CliError::Unconfirmed.text(),],
        [
            "METIS_GATEWAY_ADMIN_KEY is not set.",
            "Nothing was deleted; add --yes to delete without being asked.",
        ]
    );
}

#[test]
fn a_refusal_carries_its_code_and_the_gateways_words() {
    let refused = CliError::from(ApiError::Refused {
        status: StatusCode::CONFLICT,
        message: "The name is taken.".to_owned(),
    });
    assert_eq!(
        refused.json(),
        json!({ "code": "conflict", "message": "The name is taken." })
    );
}

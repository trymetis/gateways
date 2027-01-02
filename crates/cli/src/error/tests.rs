use reqwest::StatusCode;

use super::*;
use crate::setting::Change;

#[test]
fn an_error_reads_as_a_sentence_and_keeps_a_settings_name() {
    let missing = SettingError::Missing {
        name: "METIS_GATEWAY_ADMIN_KEY",
    };
    assert_eq!(
        [CliError::from(missing).text(), CliError::NoAddress.text(),],
        [
            "METIS_GATEWAY_ADMIN_KEY is not set.",
            "No gateway is named; give its address with --url or METIS_GATEWAY_URL.",
        ]
    );
}

#[test]
fn a_gateway_not_found_names_where_on_aws_it_was_looked_for() {
    let missing =
        |searched| CliError::NotDeployed("kilnworks.test".parse().unwrap(), searched).text();
    assert_eq!(
        [
            missing(Searched::NoKeys),
            missing(Searched::NoRegion),
            missing(Searched::Region("eu-west-1".to_owned())),
        ],
        [
            "No gateway of the domain kilnworks.test is on the accounts whose keys are set.",
            "No gateway of the domain kilnworks.test is on the accounts whose keys are set; AWS was not searched, because no region is set or given with --region.",
            "No gateway of the domain kilnworks.test is on the accounts whose keys are set; on AWS only the region eu-west-1 was searched, and --region names another.",
        ]
    );
}

#[test]
fn a_question_keeps_its_mark() {
    let unasked = CliError::Unconfirmed("Remove the gateway?".to_owned());
    assert_eq!(
        unasked.text(),
        "Nothing was changed, because this needs a yes; add --yes to give it: Remove the gateway?"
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

#[test]
fn a_name_keeps_its_letters_wherever_it_stands() {
    let gone = std::io::Error::from(std::io::ErrorKind::NotFound);
    let unrecognised = ApiError::Unrecognised("https://post.kilnworks.test/".to_owned());
    let unknown = "kiln_limit=5".parse::<Change>().unwrap_err();
    assert_eq!(
        [
            CliError::from(unrecognised).text(),
            CliError::File("kiln.png".into(), gone).text(),
            CliError::Avatar("kiln.txt".into(), AvatarFileError::Unrecognised).text(),
            CliError::ForeignAddress("ana@lanternworks.net".parse().unwrap()).text(),
            CliError::from(unknown).text(),
        ],
        [
            "The address https://post.kilnworks.test/ did not answer as a gateway does.",
            "The file kiln.png cannot be read: entity not found.",
            "The file kiln.txt cannot be used as a picture: it is not a PNG, JPEG, WebP, GIF, BMP, TIFF or ICO image.",
            "The address ana@lanternworks.net is not on the gateway's domain.",
            "No setting of a gateway is named kiln_limit.",
        ]
    );
}

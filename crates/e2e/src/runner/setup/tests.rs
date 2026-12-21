use super::{code_from, consent_value};

#[test]
fn the_consent_value_is_read_from_its_hidden_field() {
    assert_eq!(
        consent_value(
            "<form><input type=\"hidden\" name=\"consent\" value=\"kiln-consent-81.mac\"></form>"
        ),
        Some("kiln-consent-81.mac".to_owned())
    );
}

#[test]
fn a_redirect_with_a_foreign_state_is_refused() {
    assert!(
        code_from(
            "https://hooks.kilnworks.test/oauth/callback?code=mgo_glaze&state=other",
            "expected"
        )
        .is_err()
    );
}

#[test]
fn the_code_is_read_from_the_redirect() {
    assert_eq!(
        code_from(
            "https://hooks.kilnworks.test/oauth/callback?code=mgo_glaze&state=lantern7",
            "lantern7"
        )
        .unwrap(),
        "mgo_glaze"
    );
}

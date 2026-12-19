use super::*;
use crate::fakes::{SEED, settings};

#[test]
fn a_key_id_is_the_rfc_7638_thumbprint_of_its_public_key() {
    let keys = SigningKeys::new(vec![SEED]).unwrap();
    let pair = keys.current().unwrap();
    assert_eq!(
        (pair.id.as_str(), encode_x(&pair.public).as_str()),
        (
            "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k",
            "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"
        )
    );
}

#[test]
fn signing_keys_need_at_least_one_seed() {
    assert_eq!(
        SigningKeys::new(Vec::new()).map(|_| ()),
        Err(SettingsError::NoSigningKey)
    );
}

#[test]
fn a_url_is_joined_without_a_double_slash() {
    let mut settings = settings();
    settings.public_url = "https://gw.quillfeather.org/".parse().unwrap();
    assert_eq!(
        settings.url("/oauth/token"),
        "https://gw.quillfeather.org/oauth/token"
    );
}

#[test]
fn a_token_key_hides_its_bytes_when_printed() {
    assert_eq!(
        format!("{:?}", TokenKey::new([9; 32])),
        "TokenKey(redacted)"
    );
}

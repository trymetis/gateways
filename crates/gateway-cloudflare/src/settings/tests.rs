use std::collections::HashMap;

use super::*;

const KEYS: [(&str, &str); 4] = [
    ("R2_ACCOUNT_ID", "kiln-account"),
    ("R2_BUCKET", "glaze-files"),
    ("R2_ACCESS_KEY", "kiln-access"),
    ("R2_SECRET", "kiln-secret"),
];
const ELSEWHERE: (&str, &str) = (
    "R2_ENDPOINT",
    "https://kiln-account.eu.r2.cloudflarestorage.com",
);

fn endpoint(vars: &[(&str, &str)]) -> Result<Option<String>, SignerError> {
    let vars: HashMap<String, String> = vars
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    let signer = R2Settings::from_vars(&vars).unwrap().signer()?;
    Ok(signer.map(|signer| signer.endpoint.to_string()))
}

#[test]
fn links_go_to_the_accounts_address_unless_another_is_set() {
    let [account, bucket, access_key, secret] = KEYS;
    let elsewhere = [account, bucket, access_key, secret, ELSEWHERE];
    assert_eq!(
        [endpoint(&KEYS), endpoint(&elsewhere)],
        [
            Ok(Some(
                "https://kiln-account.r2.cloudflarestorage.com/".to_owned()
            )),
            Ok(Some(
                "https://kiln-account.eu.r2.cloudflarestorage.com/".to_owned()
            )),
        ]
    );
}

#[test]
fn links_need_every_key_and_none_means_relay() {
    assert_eq!(
        [endpoint(&[]), endpoint(&KEYS[..3]), endpoint(&[ELSEWHERE])],
        [
            Ok(None),
            Err(SignerError::Partial),
            Err(SignerError::Partial)
        ]
    );
}

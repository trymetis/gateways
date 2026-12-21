use std::collections::HashMap;

use axum::http::{HeaderMap, HeaderValue};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signer, SigningKey};
use jiff::Timestamp;

use super::verify;

const BODY: &[u8] = b"{\"subscription\":\"sub-kiln-7\"}";

fn signed(body: &[u8]) -> (HashMap<String, ed25519_dalek::VerifyingKey>, HeaderMap) {
    let key = SigningKey::from_bytes(&[7; 32]);
    let timestamp = Timestamp::now().as_second().to_string();
    let mut message = format!("{timestamp}.").into_bytes();
    message.extend_from_slice(body);
    let signature = STANDARD.encode(key.sign(&message).to_bytes());
    let mut headers = HeaderMap::new();
    for (name, value) in [
        ("metis-push-key", "glaze-1".to_owned()),
        ("metis-push-timestamp", timestamp),
        ("metis-push-signature", format!("ed25519={signature}")),
    ] {
        headers.insert(name, HeaderValue::from_str(&value).unwrap());
    }
    (
        HashMap::from([("glaze-1".to_owned(), key.verifying_key())]),
        headers,
    )
}

#[test]
fn a_notification_signed_by_a_published_key_verifies() {
    let (keys, headers) = signed(BODY);
    assert_eq!(verify(&keys, &headers, BODY), Ok(()));
}

#[test]
fn a_changed_body_does_not_verify() {
    let (keys, headers) = signed(BODY);
    assert_eq!(
        verify(&keys, &headers, b"{\"subscription\":\"sub-kiln-8\"}"),
        Err("the signature does not verify".to_owned())
    );
}

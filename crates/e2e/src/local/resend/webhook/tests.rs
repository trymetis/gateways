use super::{SecretError, WebhookSecret, sign};

#[test]
fn a_signature_is_the_svix_hmac_of_id_timestamp_and_body() {
    let secret: WebhookSecret = "whsec_a2lsbi1zZWNyZXQtdGlkZXBvb2wtMDA0Mg=="
        .parse()
        .unwrap();
    assert_eq!(
        sign(
            &secret,
            "msg_lantern7",
            1_797_714_734,
            "{\"type\":\"email.received\"}"
        )
        .unwrap(),
        "v1,QEPdeyd77HhFxngHwJj0Ywz0sRETQwNwQomsYN1F9q0="
    );
}

#[test]
fn a_secret_without_its_prefix_is_refused() {
    assert_eq!(
        "a2lsbi1zZWNyZXQ=".parse::<WebhookSecret>().unwrap_err(),
        SecretError::Format
    );
}

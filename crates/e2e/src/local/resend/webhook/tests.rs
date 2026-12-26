use super::{WebhookSecret, sign};

#[test]
fn a_signature_is_the_svix_hmac_of_id_timestamp_and_body() {
    let secret = WebhookSecret(b"kiln-secret-tidepool-0042".to_vec());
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

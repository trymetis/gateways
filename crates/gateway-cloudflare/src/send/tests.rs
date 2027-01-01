use super::*;

fn thrown(code: &str, message: &str) -> worker::Error {
    worker::Error::UnknownJsError {
        original: JsValue::NULL,
        name: Some("Error".to_owned()),
        message: message.to_owned(),
        code: Some(code.to_owned()),
        cause: None,
    }
}

#[test]
fn a_recipient_the_plan_does_not_allow_is_a_refusal() {
    let reason = "destination address is not a verified address";
    let failed = failure(thrown("E_RECIPIENT_PLAN_RESTRICTED", reason));
    assert!(matches!(failed, SendError::Rejected(text) if text == reason));
}

#[test]
fn a_suppressed_recipient_is_a_refusal() {
    let failed = failure(worker::Error::EmailRecipientSuppressed(
        "bo@lanternworks.test is suppressed".to_owned(),
    ));
    assert!(
        matches!(failed, SendError::Rejected(text) if text == "bo@lanternworks.test is suppressed")
    );
}

#[test]
fn a_fault_at_cloudflare_is_not_a_refusal() {
    let failed = failure(thrown("E_EMAIL_SENDING_NOT_READY", "setup in progress"));
    assert!(matches!(failed, SendError::Backend(_)));
}

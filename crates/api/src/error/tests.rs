use super::*;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::contacts::ContactsError;

#[test]
fn a_message_becomes_a_sentence() {
    assert_eq!(
        sentence("no message has that id"),
        "No message has that id."
    );
}

#[test]
fn each_store_failure_answers_its_own_status() {
    assert_eq!(
        [
            ApiError::from(MailError::Rejected("blocked sender".to_owned())).status(),
            ApiError::from(ContactsError::EtagMismatch).status(),
            ApiError::from(AccountsError::Throttled {
                until: "2026-03-04T12:15:00Z".parse().unwrap()
            })
            .status(),
            ApiError::from(DriveError::QuotaExceeded).status(),
            ApiError::from(CalendarError::Backend(BackendError::new("disk gone"))).status(),
        ],
        [
            StatusCode::BAD_GATEWAY,
            StatusCode::PRECONDITION_FAILED,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::PAYLOAD_TOO_LARGE,
            StatusCode::SERVICE_UNAVAILABLE,
        ]
    );
}

#[test]
fn a_backend_failure_does_not_reveal_its_cause() {
    let error = ApiError::from(MailError::Backend(BackendError::new(
        "password=hunter2 at db",
    )));
    assert_eq!(error.message(), UNAVAILABLE);
}

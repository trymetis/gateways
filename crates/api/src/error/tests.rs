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
            StatusCode::UNPROCESSABLE_ENTITY,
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

#[derive(Debug, thiserror::Error)]
#[error("no connection could be taken from the pool")]
struct Pool(#[source] std::io::Error);

#[derive(Clone, Default)]
struct Lines(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_failed_store_is_logged_with_every_cause() {
    let lines = Lines::default();
    let writer = lines.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .without_time()
        .with_writer(move || writer.clone())
        .finish();
    let cause = std::io::Error::other("the server refused the connection");
    tracing::subscriber::with_default(subscriber, || {
        ApiError::from(DriveError::Backend(BackendError::new(Pool(cause))))
    });
    let logged = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
    assert!(
        logged.contains(
            "no connection could be taken from the pool: the server refused the connection"
        ),
        "{logged}"
    );
}

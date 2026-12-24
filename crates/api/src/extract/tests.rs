use axum::http::StatusCode;
use serde_json::json;

use crate::fakes::{ACCOUNT_TOKEN, call, gateway, json_request, signed_in_account};

fn refused(method: &str, uri: &str, body: Option<&serde_json::Value>) -> (StatusCode, String) {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let answer = call(
        &gateway,
        json_request(method, uri, Some(ACCOUNT_TOKEN), body),
    );
    (answer.status, answer.text())
}

#[test]
fn an_id_too_long_for_the_address_answers_400() {
    let uri = format!("/v2/drive/entries/{}", "k".repeat(257));
    let (status, reason) = refused("GET", &uri, None);
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(reason.contains("an id is at most 256 bytes"), "{reason}");
}

#[test]
fn a_limit_over_the_maximum_in_the_query_answers_400() {
    let (status, reason) = refused("GET", "/v2/mail/messages?folder=inbox&limit=500", None);
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(reason.contains("a limit is at most 100"), "{reason}");
}

#[test]
fn a_refused_value_in_a_body_is_named_with_the_reason() {
    let event = json!({
        "title": "Glaze review",
        "start": { "dateTime": "2026-03-05T16:00:00Z" },
        "end": { "dateTime": "2026-03-05T17:00:00Z" },
        "attendees": [
            { "email": "odile@lanternworks.net" },
            { "email": "odile" },
        ],
    });
    let (status, reason) = refused("POST", "/v2/calendar/events", Some(&event));
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(reason.contains("attendees[1].email: "), "{reason}");
}

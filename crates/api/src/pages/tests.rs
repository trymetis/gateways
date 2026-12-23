use axum::http::StatusCode;
use axum::http::header::CONTENT_SECURITY_POLICY;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures_executor::block_on;
use jiff::Timestamp;
use sha2::{Digest, Sha256};

use super::{Wait, message};

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn wait(seconds: i64) -> Wait {
    let now = at("2026-12-19T14:00:00.250Z");
    Wait::between(now, now + jiff::SignedDuration::from_secs(seconds))
}

#[test]
fn a_wait_under_a_minute_reads_as_one_minute() {
    assert_eq!(wait(30).after, "in 1 minute");
}

#[test]
fn a_wait_rounds_up_to_the_next_minute() {
    assert_eq!(wait(61).after, "in 2 minutes");
}

#[test]
fn a_wait_of_whole_hours_names_only_hours() {
    assert_eq!(wait(7200).after, "in 2 hours");
}

#[test]
fn a_wait_past_an_hour_names_hours_and_minutes() {
    assert_eq!(wait(5460).after, "in 1 hour 31 minutes");
}

#[test]
fn a_wait_already_over_still_reads_as_one_minute() {
    assert_eq!(wait(-20).after, "in 1 minute");
}

#[test]
fn a_wait_carries_its_moment_in_utc_to_the_second() {
    assert_eq!(wait(240).at, "2026-12-19T14:04:00Z");
}

#[test]
fn the_page_policy_allows_the_script_the_page_carries() {
    let response = message(
        StatusCode::BAD_REQUEST,
        super::Icon::Alert,
        "Sign-in refused",
        "Start again.",
    );
    let policy = response.headers()[CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap()
        .to_owned();
    let body = block_on(axum::body::to_bytes(response.into_body(), usize::MAX)).unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    let start = html.find("<script>").unwrap() + "<script>".len();
    let end = html.find("</script>").unwrap();
    let served = format!(
        "script-src 'sha256-{}'",
        STANDARD.encode(Sha256::digest(&html[start..end]))
    );
    assert!(policy.contains(&served), "{policy}");
}

#[test]
fn minifying_the_script_drops_none_of_its_behaviours() {
    let dropped: Vec<&str> = [
        "time[data-until]",
        "setInterval",
        "[data-reveal]",
        "Hide password",
        "submit",
        "pageshow",
        "[data-codes]",
        "[data-download]",
        "recovery-codes.txt",
        "[data-copy]",
        "writeText",
        "Copied",
    ]
    .into_iter()
    .filter(|behaviour| !super::JS.contains(behaviour))
    .collect();
    assert_eq!(dropped, Vec::<&str>::new());
}

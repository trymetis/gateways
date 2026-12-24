use serde_json::json;

use super::*;

#[test]
fn only_an_aws_schedule_is_one() {
    let event = |source: &str, kind: &str| json!({ "version": "0", "source": source, "detail-type": kind, "detail": {} });
    let request = json!({
        "version": "2.0",
        "rawPath": "/v2/health",
        "body": event("aws.scheduler", "Scheduled Event").to_string(),
    });
    assert_eq!(
        [
            event("aws.scheduler", "Scheduled Event"),
            event("aws.events", "Scheduled Event"),
            event("aws.s3", "Object Created"),
            request,
        ]
        .map(|payload| is_schedule(&payload)),
        [true, true, false, false]
    );
}

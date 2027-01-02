use super::*;

fn reported(body: &str) -> Option<(DeliveryStatus, Option<String>, Option<String>)> {
    let event = serde_json::from_str::<Event>(body).unwrap();
    event
        .report()
        .map(|(status, report)| (status, detail(&report.data), report.data.message_id))
}

#[test]
fn a_failed_send_is_reported_though_it_names_no_message_id() {
    let body = r#"{
        "type": "email.failed",
        "created_at": "2026-03-04T12:00:09.126Z",
        "data": {
            "created_at": "2026-03-04T12:00:01.894Z",
            "email_id": "send-7",
            "from": "Ana Rivas <ana.rivas@quillfeather.org>",
            "to": ["odile@lanternworks.net"],
            "subject": "Kiln schedule",
            "failed": { "reason": "reached_daily_quota" },
            "tags": { "account": "account-ana" }
        }
    }"#;
    assert_eq!(
        reported(body),
        Some((
            DeliveryStatus::Failed,
            Some("reached_daily_quota".to_owned()),
            None
        ))
    );
}

#[test]
fn a_suppressed_send_is_reported_as_failed_with_resends_reason() {
    let body = r#"{
        "type": "email.suppressed",
        "created_at": "2026-03-04T12:00:09.126Z",
        "data": {
            "created_at": "2026-03-04T12:00:01.894Z",
            "email_id": "send-7",
            "from": "Ana Rivas <ana.rivas@quillfeather.org>",
            "to": ["odile@lanternworks.net"],
            "subject": "Kiln schedule",
            "suppressed": {
                "message": "The address is on the suppression list.",
                "type": "OnAccountSuppressionList"
            },
            "tags": { "account": "account-ana" }
        }
    }"#;
    assert_eq!(
        reported(body),
        Some((
            DeliveryStatus::Failed,
            Some("The address is on the suppression list.".to_owned()),
            None
        ))
    );
}

#[test]
fn a_bounce_is_reported_with_its_reason_and_resends_message_id() {
    let body = r#"{
        "type": "email.bounced",
        "created_at": "2026-03-04T12:00:09.126Z",
        "data": {
            "created_at": "2026-03-04T12:00:01.894Z",
            "email_id": "send-7",
            "message_id": "<0100019c-glaze@email.amazonses.com>",
            "from": "Ana Rivas <ana.rivas@quillfeather.org>",
            "to": ["odile@lanternworks.net"],
            "subject": "Kiln schedule",
            "bounce": {
                "message": "No such mailbox.",
                "subType": "General",
                "type": "Permanent"
            },
            "tags": { "account": "account-ana" }
        }
    }"#;
    assert_eq!(
        reported(body),
        Some((
            DeliveryStatus::Bounced,
            Some("No such mailbox.".to_owned()),
            Some("<0100019c-glaze@email.amazonses.com>".to_owned())
        ))
    );
}

#[test]
fn an_event_about_something_else_than_mail_reports_nothing() {
    let body = r#"{
        "type": "domain.updated",
        "created_at": "2026-03-04T12:00:09.126Z",
        "data": { "id": "domain-3", "name": "quillfeather.org", "status": "verified" }
    }"#;
    assert_eq!(reported(body), None);
}

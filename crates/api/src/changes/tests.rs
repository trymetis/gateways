use metis_gateway_contract::change::{Change, ChangeKind, ItemChange};

use crate::fakes::{ACCOUNT_TOKEN, at, call, gateway, id, json_request, signed_in_account};

fn contact_change(when: &str) -> Change {
    Change::Contacts(ItemChange {
        id: id("contact-1"),
        kind: ChangeKind::Updated,
        at: at(when),
    })
}

#[test]
fn a_since_older_than_the_oldest_change_kept_answers_410() {
    let (gateway, fakes) = gateway();
    let (account, _) = signed_in_account(&fakes);
    fakes
        .changes
        .put(&account, contact_change("2026-02-10T00:00:00Z"));
    let answer = call(
        &gateway,
        json_request(
            "GET",
            "/v2/contacts/changes?since=2026-02-01T00:00:00Z",
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    assert_eq!(answer.status.as_u16(), 410);
}

#[test]
fn a_since_within_the_changes_kept_lists_the_later_ones() {
    let (gateway, fakes) = gateway();
    let (account, _) = signed_in_account(&fakes);
    fakes
        .changes
        .put(&account, contact_change("2026-02-10T00:00:00Z"));
    fakes
        .changes
        .put(&account, contact_change("2026-02-20T00:00:00Z"));
    let answer = call(
        &gateway,
        json_request(
            "GET",
            "/v2/contacts/changes?since=2026-02-15T00:00:00Z",
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    assert_eq!(
        answer.json(),
        serde_json::json!({"items": [{"id": "contact-1", "kind": "updated", "at": "2026-02-20T00:00:00Z"}], "next": null})
    );
}

#[test]
fn an_account_with_no_changes_never_answers_410() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let answer = call(
        &gateway,
        json_request(
            "GET",
            "/v2/mail/changes?since=2000-01-01T00:00:00Z",
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    assert_eq!(answer.status.as_u16(), 200);
}

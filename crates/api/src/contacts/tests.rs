use serde_json::json;

use crate::fakes::{ACCOUNT_TOKEN, call, gateway, json_request, signed_in_account};

fn card() -> serde_json::Value {
    json!({
        "name": {"display": "Tomás Brandvold", "given": "Tomás", "family": "Brandvold"},
        "department": "Glazes",
        "emails": [{"label": "work", "address": "tomas@lanternworks.net", "primary": true}],
    })
}

fn put(etag: Option<&str>) -> (u16, Option<String>) {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let created = call(
        &gateway,
        json_request(
            "POST",
            "/v2/contacts/cards",
            Some(ACCOUNT_TOKEN),
            Some(&card()),
        ),
    );
    let id = created.json()["id"].as_str().unwrap().to_owned();
    let mut request = json_request(
        "PUT",
        &format!("/v2/contacts/cards/{id}"),
        Some(ACCOUNT_TOKEN),
        Some(&card()),
    );
    if let Some(etag) = etag {
        request
            .headers_mut()
            .insert("if-match", etag.parse().unwrap());
    }
    let answer = call(&gateway, request);
    (answer.status.as_u16(), answer.header("etag"))
}

#[test]
fn a_contact_carries_its_etag_in_the_body_and_the_header() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let created = call(
        &gateway,
        json_request(
            "POST",
            "/v2/contacts/cards",
            Some(ACCOUNT_TOKEN),
            Some(&card()),
        ),
    );
    assert_eq!(
        (
            created.status.as_u16(),
            created.json()["etag"].clone(),
            created.header("etag"),
            created.json()["department"].clone()
        ),
        (
            201,
            json!("\"rev-1\""),
            Some("\"rev-1\"".to_owned()),
            json!("Glazes")
        )
    );
}

#[test]
fn the_etag_in_the_body_is_accepted_as_if_match() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let created = call(
        &gateway,
        json_request(
            "POST",
            "/v2/contacts/cards",
            Some(ACCOUNT_TOKEN),
            Some(&card()),
        ),
    )
    .json();
    let mut request = json_request(
        "PUT",
        &format!("/v2/contacts/cards/{}", created["id"].as_str().unwrap()),
        Some(ACCOUNT_TOKEN),
        Some(&card()),
    );
    request.headers_mut().insert(
        "if-match",
        created["etag"].as_str().unwrap().parse().unwrap(),
    );
    assert_eq!(call(&gateway, request).status.as_u16(), 200);
}

#[test]
fn a_replace_with_the_current_etag_succeeds() {
    assert_eq!(put(Some("\"rev-1\"")), (200, Some("\"rev-2\"".to_owned())));
}

#[test]
fn a_replace_with_a_stale_etag_answers_412() {
    assert_eq!(put(Some("\"rev-0\"")).0, 412);
}

#[test]
fn a_replace_with_any_version_succeeds() {
    assert_eq!(put(Some("*")).0, 200);
}

#[test]
fn a_replace_without_if_match_is_refused() {
    assert_eq!(put(None).0, 400);
}

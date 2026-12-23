use metis_gateway_contract::change::Change;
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

fn answer(
    gateway: &std::sync::Arc<crate::gateway::Gateway>,
    method: &str,
    uri: &str,
    body: Option<&serde_json::Value>,
) -> crate::fakes::Answer {
    call(
        gateway,
        json_request(method, uri, Some(ACCOUNT_TOKEN), body),
    )
}

#[test]
fn a_group_is_created_renamed_and_listed() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let created = answer(
        &gateway,
        "POST",
        "/v2/contacts/groups",
        Some(&json!({"name": "Kiln crew"})),
    );
    let id = created.json()["id"].clone();
    let path = format!("/v2/contacts/groups/{}", id.as_str().unwrap());
    let renamed = answer(&gateway, "PATCH", &path, Some(&json!({"name": "Potters"})));
    let listed = answer(&gateway, "GET", "/v2/contacts/groups", None).json();
    assert_eq!(
        (created.status.as_u16(), renamed.json(), listed),
        (
            201,
            json!({"id": id, "name": "Potters"}),
            json!({"items": [{"id": id, "name": "Potters"}], "next": null})
        )
    );
}

#[test]
fn a_refused_group_says_why() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let post = |name: &str| {
        let body = json!({ "name": name });
        answer(&gateway, "POST", "/v2/contacts/groups", Some(&body))
            .status
            .as_u16()
    };
    let missing = "/v2/contacts/groups/group-404";
    let statuses = [
        post("Kiln crew"),
        post("Kiln crew"),
        post(" "),
        answer(&gateway, "PATCH", missing, Some(&json!({"name": "Guild"})))
            .status
            .as_u16(),
        answer(&gateway, "DELETE", missing, None).status.as_u16(),
    ];
    assert_eq!(statuses, [201, 409, 400, 404, 404]);
}

#[test]
fn deleting_a_group_records_a_change_to_each_of_its_contacts() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let name = json!({"name": "Kiln crew"});
    let group = answer(&gateway, "POST", "/v2/contacts/groups", Some(&name)).json();
    let mut member = card();
    member["groups"] = json!([group["id"]]);
    let member = answer(&gateway, "POST", "/v2/contacts/cards", Some(&member)).json();
    answer(&gateway, "POST", "/v2/contacts/cards", Some(&card()));
    let before = fakes.changes.all().len();
    let path = format!("/v2/contacts/groups/{}", group["id"].as_str().unwrap());
    let deleted = answer(&gateway, "DELETE", &path, None).status.as_u16();
    let kept = format!("/v2/contacts/cards/{}", member["id"].as_str().unwrap());
    let kept = answer(&gateway, "GET", &kept, None).json();
    let changes: Vec<String> = fakes
        .changes
        .all()
        .into_iter()
        .skip(before)
        .map(|change| match change {
            Change::Contacts(change) => format!("{} {:?}", change.id, change.kind),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        (deleted, kept["groups"].clone(), changes),
        (
            204,
            json!([]),
            vec![format!("{} Updated", member["id"].as_str().unwrap())]
        )
    );
}

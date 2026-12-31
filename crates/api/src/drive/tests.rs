use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::fakes::{ACCOUNT_TOKEN, Answer, at, call, gateway, json_request, signed_in_account};
use crate::gateway::Gateway;

#[test]
fn moving_an_entry_records_its_old_and_new_parent() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let glazes = call(
        &gateway,
        json_request(
            "POST",
            "/v2/drive/folders",
            Some(ACCOUNT_TOKEN),
            Some(&json!({"parent": null, "name": "Glazes"})),
        ),
    )
    .json();
    let tests = call(
        &gateway,
        json_request(
            "POST",
            "/v2/drive/folders",
            Some(ACCOUNT_TOKEN),
            Some(&json!({"parent": null, "name": "Tests"})),
        ),
    )
    .json();
    let target = glazes["id"].as_str().unwrap();
    let moved = call(
        &gateway,
        json_request(
            "PATCH",
            &format!("/v2/drive/entries/{}", tests["id"].as_str().unwrap()),
            Some(ACCOUNT_TOKEN),
            Some(&json!({"parent": target})),
        ),
    )
    .json();
    let changes = call(
        &gateway,
        json_request(
            "GET",
            "/v2/drive/changes?since=2026-03-04T12:00:00Z",
            Some(ACCOUNT_TOKEN),
            None,
        ),
    )
    .json();
    assert_eq!(
        (moved["parent"].clone(), changes["items"][2].clone()),
        (
            json!(target),
            json!({"id": tests["id"], "kind": "updated", "at": "2026-03-04T12:00:00Z", "parent": target, "previousParent": null})
        )
    );
}

#[test]
fn a_relay_download_answers_relay() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let folder = call(
        &gateway,
        json_request(
            "POST",
            "/v2/drive/folders",
            Some(ACCOUNT_TOKEN),
            Some(&json!({"parent": null, "name": "Glazes"})),
        ),
    )
    .json();
    let answer = call(
        &gateway,
        json_request(
            "GET",
            &format!(
                "/v2/drive/entries/{}/download",
                folder["id"].as_str().unwrap()
            ),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    assert_eq!(answer.json(), json!({"kind": "relay"}));
}

#[test]
fn a_part_declared_over_the_limit_answers_413() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let request = axum::http::Request::builder()
        .method("PUT")
        .uri("/v2/drive/uploads/upload-1/parts/1")
        .header("authorization", format!("Bearer {ACCOUNT_TOKEN}"))
        .header("content-length", "900000")
        .body(axum::body::Body::from(vec![0_u8; 900_000]))
        .unwrap();
    assert_eq!(call(&gateway, request).status.as_u16(), 413);
}

#[test]
fn a_part_that_grows_over_the_limit_answers_413() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let chunks = (0..9).map(|_| Ok::<_, std::io::Error>(vec![0_u8; 100_000]));
    let request = axum::http::Request::builder()
        .method("PUT")
        .uri("/v2/drive/uploads/upload-1/parts/1")
        .header("authorization", format!("Bearer {ACCOUNT_TOKEN}"))
        .body(axum::body::Body::from_stream(futures_util::stream::iter(
            chunks,
        )))
        .unwrap();
    assert_eq!(call(&gateway, request).status.as_u16(), 413);
}

fn answer(gateway: &Arc<Gateway>, method: &str, path: &str, body: Option<&Value>) -> Answer {
    let path = format!("/v2/drive{path}");
    call(
        gateway,
        json_request(method, &path, Some(ACCOUNT_TOKEN), body),
    )
}

fn folder(gateway: &Arc<Gateway>, parent: &Value, name: &str) -> String {
    let body = json!({ "parent": parent, "name": name });
    let made = answer(gateway, "POST", "/folders", Some(&body)).json();
    made["id"].as_str().unwrap().to_owned()
}

fn recorded(gateway: &Arc<Gateway>) -> Vec<Value> {
    let path = "/changes?since=2026-03-04T12:00:00Z";
    let changes = answer(gateway, "GET", path, None).json();
    changes["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| json!([item["id"], item["kind"], item["parent"]]))
        .collect()
}

#[test]
fn an_entry_leaves_its_folder_once_and_returns_with_the_folders_made_for_it() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let shelf = folder(&gateway, &Value::Null, "Shelf");
    let logs = folder(&gateway, &json!(shelf), "Logs");
    let path = |action: &str| format!("/entries/{logs}{action}");
    let trashed = [(); 2].map(|()| answer(&gateway, "POST", &path("/trash"), None).json());
    let restored = [(); 2].map(|()| answer(&gateway, "POST", &path("/restore"), None).json());
    let made = &restored[0]["parent"];
    assert_eq!(trashed[0], trashed[1]);
    assert_eq!(restored[0], restored[1]);
    assert_eq!(
        (&trashed[0]["trashedAt"], &restored[0]["trashedAt"]),
        (&json!("2026-03-04T12:00:00Z"), &Value::Null)
    );
    assert_eq!(
        recorded(&gateway)[2..],
        [
            json!([logs, "deleted", shelf]),
            json!([made, "created", null]),
            json!([logs, "created", made]),
        ]
    );
}

#[test]
fn a_deletion_is_recorded_only_for_what_was_not_in_the_trash() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let [kept, gone] = ["Kept", "Gone"].map(|name| folder(&gateway, &Value::Null, name));
    answer(&gateway, "POST", &format!("/entries/{gone}/trash"), None);
    for entry in [&gone, &kept] {
        let deleted = answer(&gateway, "DELETE", &format!("/entries/{entry}"), None);
        assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    }
    assert_eq!(
        recorded(&gateway)[2..],
        [
            json!([gone, "deleted", null]),
            json!([kept, "deleted", null])
        ]
    );
}

#[test]
fn a_restore_reads_where_the_entry_should_go() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let logs = folder(&gateway, &Value::Null, "Logs");
    let path = format!("/entries/{logs}/restore");
    answer(&gateway, "POST", &format!("/entries/{logs}/trash"), None);
    let refused = answer(&gateway, "POST", &path, Some(&json!({ "name": "a/b" })));
    let place = json!({ "name": "Old logs", "parent": null });
    let restored = answer(&gateway, "POST", &path, Some(&place)).json();
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        (&restored["name"], &restored["parent"]),
        (&json!("Old logs"), &Value::Null)
    );
}

#[test]
fn a_restore_without_a_place_is_asked_with_null_or_no_body() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    for body in [None, Some(&Value::Null)] {
        let logs = folder(&gateway, &Value::Null, "Logs");
        answer(&gateway, "POST", &format!("/entries/{logs}/trash"), None);
        let restored = answer(&gateway, "POST", &format!("/entries/{logs}/restore"), body);
        assert_eq!(
            (restored.status, &restored.json()["trashedAt"]),
            (StatusCode::OK, &Value::Null),
            "{body:?}"
        );
    }
}

#[test]
fn the_trash_is_listed_and_emptied() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let [_, gone] = ["Kept", "Gone"].map(|name| folder(&gateway, &Value::Null, name));
    answer(&gateway, "POST", &format!("/entries/{gone}/trash"), None);
    let count = |path: &str| {
        let listed = answer(&gateway, "GET", path, None).json();
        listed["items"].as_array().unwrap().len()
    };
    let before = (count("/trash"), count("/entries"));
    let emptied = answer(&gateway, "DELETE", "/trash", None);
    assert_eq!(emptied.status, StatusCode::NO_CONTENT);
    assert_eq!((before, count("/trash"), count("/entries")), ((1, 1), 0, 1));
}

#[test]
fn a_cancelled_upload_is_gone_and_another_accounts_stays() {
    let (gateway, fakes) = gateway();
    let (ana, _) = signed_in_account(&fakes);
    let bo = fakes.accounts.add("bo.tanaka", None, None);
    let started = at("2026-03-04T11:00:00Z");
    fakes.drive.begin(&ana, "upload-1", started);
    fakes.drive.begin(&bo, "upload-2", started);
    let statuses = ["upload-1", "upload-1", "upload-2"].map(|upload| {
        let cancelled = answer(&gateway, "DELETE", &format!("/uploads/{upload}"), None);
        cancelled.status.as_u16()
    });
    assert_eq!(statuses, [204, 404, 404]);
    assert_eq!(fakes.drive.unfinished(), ["upload-2"]);
}

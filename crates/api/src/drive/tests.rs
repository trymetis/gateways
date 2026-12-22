use serde_json::json;

use crate::fakes::{ACCOUNT_TOKEN, call, gateway, json_request, signed_in_account};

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

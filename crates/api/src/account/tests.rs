use serde_json::json;

use crate::fakes::{ACCOUNT_TOKEN, call, gateway, json_request, signed_in_account};

#[test]
fn the_profile_names_the_address_and_a_generated_avatar() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let profile = call(
        &gateway,
        json_request("GET", "/v2/account", Some(ACCOUNT_TOKEN), None),
    )
    .json();
    assert_eq!(
        (
            profile["id"].clone(),
            profile["name"].clone(),
            profile["displayName"].clone(),
            profile["email"].clone(),
            profile["image"]
                .as_str()
                .unwrap()
                .starts_with("data:image/svg+xml;base64,"),
        ),
        (
            json!("account-ana.rivas"),
            json!("ana.rivas"),
            json!("Ana Rivas"),
            json!("ana.rivas@quillfeather.org"),
            true
        )
    );
}

#[test]
fn a_null_display_name_clears_it_and_an_absent_one_keeps_it() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let kept = call(
        &gateway,
        json_request(
            "PATCH",
            "/v2/account",
            Some(ACCOUNT_TOKEN),
            Some(&json!({})),
        ),
    )
    .json();
    let cleared = call(
        &gateway,
        json_request(
            "PATCH",
            "/v2/account",
            Some(ACCOUNT_TOKEN),
            Some(&json!({"displayName": null})),
        ),
    )
    .json();
    assert_eq!(
        (kept["displayName"].clone(), cleared["displayName"].clone()),
        (json!("Ana Rivas"), json!(null))
    );
}

#[test]
fn an_uploaded_avatar_replaces_the_generated_one() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let mut bytes = b"RIFF\x16\x00\x00\x00WEBPVP8 \x0a\x00\x00\x00".to_vec();
    bytes.extend_from_slice(&[0x10, 0x02, 0x00, 0x9d, 0x01, 0x2a, 0x80, 0x00, 0x80, 0x00]);
    let request = axum::http::Request::builder()
        .method("PUT")
        .uri("/v2/account/avatar")
        .header("authorization", format!("Bearer {ACCOUNT_TOKEN}"))
        .header("content-type", "image/webp")
        .body(axum::body::Body::from(bytes))
        .unwrap();
    let stored = call(&gateway, request).status;
    let profile = call(
        &gateway,
        json_request("GET", "/v2/account", Some(ACCOUNT_TOKEN), None),
    )
    .json();
    assert_eq!(
        (
            stored.as_u16(),
            profile["image"]
                .as_str()
                .unwrap()
                .starts_with("data:image/webp;base64,")
        ),
        (204, true)
    );
}

#[test]
fn an_avatar_that_is_not_webp_is_refused() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let request = axum::http::Request::builder()
        .method("PUT")
        .uri("/v2/account/avatar")
        .header("authorization", format!("Bearer {ACCOUNT_TOKEN}"))
        .body(axum::body::Body::from(&b"\x89PNG\r\n\x1a\n"[..]))
        .unwrap();
    assert_eq!(call(&gateway, request).status.as_u16(), 400);
}

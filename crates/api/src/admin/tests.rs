use std::sync::Arc;

use metis_gateway_contract::mail::Folder;
use serde_json::{Value, json};

use crate::fakes::{
    ACCOUNT_TOKEN, ADMIN_KEY, Answer, CLIENT_TOKEN, at, call, gateway, json_request,
    signed_in_account,
};
use crate::gateway::Gateway;

fn admin(gateway: &Arc<Gateway>, method: &str, path: &str, body: Option<&Value>) -> Answer {
    call(
        gateway,
        json_request(method, &format!("/v2/admin{path}"), Some(ADMIN_KEY), body),
    )
}

#[test]
fn a_new_client_gets_an_id_and_a_secret_shown_once() {
    let (gateway, _) = gateway();
    let created = call(
        &gateway,
        json_request(
            "POST",
            "/v2/admin/clients",
            Some(ADMIN_KEY),
            Some(&json!({"name": "Lantern Metis"})),
        ),
    );
    let listed = call(
        &gateway,
        json_request("GET", "/v2/admin/clients", Some(ADMIN_KEY), None),
    )
    .json();
    assert_eq!(
        (
            created.status.as_u16(),
            created.json()["clientSecret"]
                .as_str()
                .unwrap()
                .starts_with("mgs_"),
            listed["items"][0]["name"].clone(),
            listed["items"][0].get("clientSecret").is_none(),
        ),
        (201, true, json!("Lantern Metis"), true)
    );
}

#[test]
fn a_redirect_off_the_clients_domain_is_refused() {
    let (gateway, _) = gateway();
    let created = call(
        &gateway,
        json_request(
            "POST",
            "/v2/admin/clients",
            Some(ADMIN_KEY),
            Some(&json!({"name": "Lantern Metis"})),
        ),
    )
    .json();
    let id = created["clientId"].as_str().unwrap();
    let patch = json!({"domain": "metis.lanternworks.net", "redirectUri": "https://elsewhere.example/callback"});
    let answer = call(
        &gateway,
        json_request(
            "PATCH",
            &format!("/v2/admin/clients/{id}"),
            Some(ADMIN_KEY),
            Some(&patch),
        ),
    );
    assert_eq!(answer.status.as_u16(), 400);
}

#[test]
fn a_loopback_redirect_on_a_loopback_domain_is_accepted() {
    let (gateway, _) = gateway();
    let created = call(
        &gateway,
        json_request(
            "POST",
            "/v2/admin/clients",
            Some(ADMIN_KEY),
            Some(&json!({"name": "Local Metis"})),
        ),
    )
    .json();
    let id = created["clientId"].as_str().unwrap();
    let patch = json!({"domain": "localhost", "redirectUri": "http://localhost:3000/callback", "push": true});
    let answer = call(
        &gateway,
        json_request(
            "PATCH",
            &format!("/v2/admin/clients/{id}"),
            Some(ADMIN_KEY),
            Some(&patch),
        ),
    );
    assert_eq!(
        (
            answer.status.as_u16(),
            answer.json()["redirectUri"].clone(),
            answer.json()["push"].clone()
        ),
        (200, json!("http://localhost:3000/callback"), json!(true))
    );
}

#[test]
fn an_account_created_with_a_password_returns_its_recovery_codes() {
    let (gateway, _) = gateway();
    let body = json!({"name": "Ines.Lacroix", "displayName": "Inês Lacroix", "password": "a-kiln-password-for-ines"});
    let created = call(
        &gateway,
        json_request("POST", "/v2/admin/accounts", Some(ADMIN_KEY), Some(&body)),
    )
    .json();
    assert_eq!(
        (
            created["name"].clone(),
            created["recoveryCodes"].as_array().map(Vec::len)
        ),
        (json!("ines.lacroix"), Some(10))
    );
}

#[test]
fn a_short_password_is_refused() {
    let (gateway, _) = gateway();
    let body = json!({"name": "ines", "password": "short"});
    assert_eq!(
        call(
            &gateway,
            json_request("POST", "/v2/admin/accounts", Some(ADMIN_KEY), Some(&body))
        )
        .status
        .as_u16(),
        400
    );
}

#[test]
fn a_link_points_at_the_password_page_with_its_token() {
    let (gateway, _) = gateway();
    call(
        &gateway,
        json_request(
            "POST",
            "/v2/admin/accounts",
            Some(ADMIN_KEY),
            Some(&json!({"name": "ines"})),
        ),
    );
    let link = call(
        &gateway,
        json_request(
            "POST",
            "/v2/admin/accounts/ines/link",
            Some(ADMIN_KEY),
            None,
        ),
    )
    .json();
    assert!(
        link["url"]
            .as_str()
            .unwrap()
            .starts_with("https://gw.quillfeather.org/account/password?token=link_")
    );
}

#[test]
fn only_a_deleted_account_can_be_purged() {
    let (gateway, _) = gateway();
    call(
        &gateway,
        json_request(
            "POST",
            "/v2/admin/accounts",
            Some(ADMIN_KEY),
            Some(&json!({"name": "ines"})),
        ),
    );
    let early = call(
        &gateway,
        json_request(
            "POST",
            "/v2/admin/accounts/ines/purge",
            Some(ADMIN_KEY),
            None,
        ),
    )
    .status;
    call(
        &gateway,
        json_request("DELETE", "/v2/admin/accounts/ines", Some(ADMIN_KEY), None),
    );
    let later = call(
        &gateway,
        json_request(
            "POST",
            "/v2/admin/accounts/ines/purge",
            Some(ADMIN_KEY),
            None,
        ),
    )
    .status;
    assert_eq!((early.as_u16(), later.as_u16()), (409, 204));
}

#[test]
fn deleting_an_account_revokes_its_grants_and_subscriptions() {
    let (gateway, fakes) = gateway();
    let (account, _) = signed_in_account(&fakes);
    call(
        &gateway,
        json_request(
            "POST",
            "/v2/subscriptions",
            Some(CLIENT_TOKEN),
            Some(
                &json!({"account": account.to_string(), "resource": "contacts", "scope": null, "url": "https://metis.lanternworks.net/hook"}),
            ),
        ),
    );
    call(
        &gateway,
        json_request(
            "DELETE",
            "/v2/admin/accounts/ana.rivas",
            Some(ADMIN_KEY),
            None,
        ),
    );
    assert_eq!(
        (fakes.oauth.grants().len(), fakes.subscriptions.all().len()),
        (0, 0)
    );
}

#[test]
fn the_admin_changes_and_clears_a_display_name() {
    let (gateway, fakes) = gateway();
    fakes.accounts.add("ines", Some("Ines Duarte"), None);
    let rename = |body: Value| {
        let answer = admin(&gateway, "PATCH", "/accounts/ines", Some(&body));
        (
            answer.status.as_u16(),
            answer.json()["displayName"].clone(),
            answer.json()["name"].clone(),
        )
    };
    assert_eq!(
        [
            rename(json!({"displayName": "Ines Sol"})),
            rename(json!({})),
            rename(json!({"displayName": null})),
        ],
        [
            (200, json!("Ines Sol"), json!("ines")),
            (200, json!("Ines Sol"), json!("ines")),
            (200, Value::Null, json!("ines")),
        ]
    );
}

fn avatar(gateway: &Arc<Gateway>, method: &str, name: &str, image: &[u8]) -> u16 {
    let request = axum::http::Request::builder()
        .method(method)
        .uri(format!("/v2/admin/accounts/{name}/avatar"))
        .header("authorization", format!("Bearer {ADMIN_KEY}"))
        .header("content-type", "image/webp")
        .body(axum::body::Body::from(image.to_vec()))
        .unwrap();
    call(gateway, request).status.as_u16()
}

#[test]
fn the_admin_sets_and_removes_an_avatar() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let webp = b"RIFF\x16\x00\x00\x00WEBPVP8 \x0a\x00\x00\x00\
        \x10\x02\x00\x9d\x01\x2a\x80\x00\x80\x00";
    let is_uploaded = || {
        call(
            &gateway,
            json_request("GET", "/v2/account", Some(ACCOUNT_TOKEN), None),
        )
        .json()["image"]
            .as_str()
            .unwrap()
            .starts_with("data:image/webp;base64,")
    };
    let set = (avatar(&gateway, "PUT", "ana.rivas", webp), is_uploaded());
    let removed = (avatar(&gateway, "DELETE", "ana.rivas", b""), is_uploaded());
    assert_eq!((set, removed), ((204, true), (204, false)));
}

#[test]
fn an_avatar_the_user_could_not_set_is_refused_from_the_admin_too() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let large = vec![0; 32 * 1024 + 1];
    assert_eq!(
        (
            avatar(&gateway, "PUT", "ana.rivas", b"\x89PNG\r\n\x1a\n"),
            avatar(&gateway, "PUT", "ana.rivas", &large),
        ),
        (400, 413)
    );
}

#[test]
fn signing_an_account_out_ends_its_apps_and_keeps_the_account() {
    let (gateway, fakes) = gateway();
    let (account, _) = signed_in_account(&fakes);
    call(
        &gateway,
        json_request(
            "POST",
            "/v2/subscriptions",
            Some(CLIENT_TOKEN),
            Some(
                &json!({"account": account.to_string(), "resource": "contacts", "scope": null, "url": "https://metis.lanternworks.net/hook"}),
            ),
        ),
    );
    let before = fakes.subscriptions.all().len();
    let answer = admin(&gateway, "POST", "/accounts/ana.rivas/sign-out", None);
    let opened = call(
        &gateway,
        json_request("GET", "/v2/account", Some(ACCOUNT_TOKEN), None),
    );
    let listed = admin(&gateway, "GET", "/accounts", None).json();
    assert_eq!(
        (
            before,
            answer.status.as_u16(),
            opened.status.as_u16(),
            fakes.subscriptions.all().len(),
            listed["items"][0]["deleted"].clone(),
        ),
        (1, 204, 401, 0, json!(false))
    );
}

#[test]
fn an_unlocked_account_signs_in_at_once() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    fakes.accounts.throttle_until(at("2026-03-04T12:30:00Z"));
    let sign_in = || {
        call(
            &gateway,
            crate::fakes::form_request(
                "/oauth/authorize",
                &[
                    ("action", "sign_in"),
                    ("response_type", "code"),
                    ("client_id", "client-lantern"),
                    ("state", "kiln-81"),
                    ("scope", "mail"),
                    ("name", "ana.rivas"),
                    ("password", "glaze-and-fire-2026"),
                ],
                None,
            ),
        )
        .status
        .as_u16()
    };
    let before = sign_in();
    let answer = admin(&gateway, "POST", "/accounts/ana.rivas/unlock", None);
    assert_eq!((before, answer.status.as_u16(), sign_in()), (429, 204, 303));
}

#[test]
fn only_a_deleted_account_is_restored_and_its_apps_stay_signed_out() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let restore = || admin(&gateway, "POST", "/accounts/ana.rivas/restore", None);
    let early = restore();
    admin(&gateway, "DELETE", "/accounts/ana.rivas", None);
    let restored = restore();
    let opened = call(
        &gateway,
        json_request("GET", "/v2/account", Some(ACCOUNT_TOKEN), None),
    );
    assert_eq!(
        (
            early.status.as_u16(),
            restored.status.as_u16(),
            restored.json()["deleted"].clone(),
            opened.status.as_u16(),
        ),
        (409, 200, json!(false), 401)
    );
}

#[test]
fn the_usage_counts_mail_and_drive_apart() {
    let (gateway, fakes) = gateway();
    let (account, _) = signed_in_account(&fakes);
    let other = fakes.accounts.add("ines", None, None);
    fakes
        .mail
        .put(&account, b"From: a@b.example\r\n\r\nglaze", Folder::Inbox);
    fakes
        .mail
        .put(&account, b"From: a@b.example\r\n\r\n", Folder::Trash);
    fakes
        .mail
        .put(&other, b"From: a@b.example\r\n\r\nkiln", Folder::Inbox);
    let answer = admin(&gateway, "GET", "/accounts/ana.rivas/usage", None);
    assert_eq!(answer.json(), json!({"mail": 47, "drive": 4096}));
}

#[test]
fn the_usage_of_a_resource_the_gateway_does_not_serve_is_null() {
    let (served, fakes) = gateway();
    signed_in_account(&fakes);
    let mut gateway = Arc::into_inner(served).unwrap();
    gateway.mail = None;
    let answer = admin(&Arc::new(gateway), "GET", "/accounts/ana.rivas/usage", None);
    assert_eq!(answer.json(), json!({"mail": null, "drive": 4096}));
}

#[test]
fn the_status_names_the_gateway_and_what_it_serves() {
    let (gateway, _) = gateway();
    assert_eq!(
        admin(&gateway, "GET", "/status", None).json(),
        json!({
            "gateway": "resend",
            "version": "0.2.7",
            "domain": "quillfeather.org",
            "resources": ["mail", "drive", "calendar", "contacts"],
        })
    );
}

#[test]
fn an_account_nobody_has_is_not_found() {
    let (gateway, _) = gateway();
    let answers: Vec<u16> = [
        ("PATCH", ""),
        ("POST", "/sign-out"),
        ("POST", "/unlock"),
        ("POST", "/restore"),
        ("GET", "/usage"),
        ("PUT", "/avatar"),
        ("DELETE", "/avatar"),
    ]
    .into_iter()
    .map(|(method, action)| {
        let body = json!({});
        admin(
            &gateway,
            method,
            &format!("/accounts/nobody{action}"),
            (method == "PATCH").then_some(&body),
        )
        .status
        .as_u16()
    })
    .collect();
    assert_eq!(answers, [404; 7]);
}

#[test]
fn an_account_token_is_shown_once_and_listed_by_name() {
    let (gateway, _) = gateway();
    admin(
        &gateway,
        "POST",
        "/accounts",
        Some(&json!({"name": "ines"})),
    );
    let created = admin(
        &gateway,
        "POST",
        "/accounts/ines/tokens",
        Some(&json!({"name": "Studio Metis"})),
    );
    let shown = created.json();
    let listed = admin(&gateway, "GET", "/accounts/ines/tokens", None).json();
    assert_eq!(created.status.as_u16(), 201);
    assert!(shown["token"].as_str().unwrap().starts_with("mgt_"));
    assert_eq!(
        listed,
        json!({
            "items": [{
                "id": shown["id"],
                "name": "Studio Metis",
                "createdAt": "2026-03-04T12:00:00Z",
            }],
            "next": null,
        })
    );
}

#[test]
fn a_deleted_account_gets_no_token_and_loses_the_ones_it_had() {
    let (gateway, _) = gateway();
    admin(
        &gateway,
        "POST",
        "/accounts",
        Some(&json!({"name": "ines"})),
    );
    let create = || {
        let name = json!({"name": "Studio Metis"});
        admin(&gateway, "POST", "/accounts/ines/tokens", Some(&name))
            .status
            .as_u16()
    };
    let before = create();
    admin(&gateway, "DELETE", "/accounts/ines", None);
    let after = create();
    let listed = admin(&gateway, "GET", "/accounts/ines/tokens", None).json();
    assert_eq!(
        (before, after, listed["items"].clone()),
        (201, 404, json!([]))
    );
}

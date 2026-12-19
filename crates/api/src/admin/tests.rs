use serde_json::json;

use crate::fakes::{ADMIN_KEY, call, gateway, json_request};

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
    let (account, _) = crate::fakes::signed_in_account(&fakes);
    call(
        &gateway,
        json_request(
            "POST",
            "/v2/subscriptions",
            Some(crate::fakes::CLIENT_TOKEN),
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

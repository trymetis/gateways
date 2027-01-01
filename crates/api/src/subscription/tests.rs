use serde_json::json;

use crate::fakes::{CLIENT_TOKEN, call, gateway, json_request, signed_in_account};

fn subscribe(url: &str, push: bool, scope: &serde_json::Value) -> u16 {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    if !push {
        let mut client =
            futures_executor::block_on(metis_gateway_contract::oauth::OAuthStore::client(
                fakes.oauth.as_ref(),
                &crate::fakes::id("client-lantern"),
            ))
            .unwrap()
            .unwrap();
        client.push = false;
        futures_executor::block_on(metis_gateway_contract::oauth::OAuthStore::update_client(
            fakes.oauth.as_ref(),
            client,
        ))
        .unwrap();
    }
    let body =
        json!({"account": "account-ana.rivas", "resource": "mail", "scope": scope, "url": url});
    call(
        &gateway,
        json_request("POST", "/v2/subscriptions", Some(CLIENT_TOKEN), Some(&body)),
    )
    .status
    .as_u16()
}

#[test]
fn a_subscription_on_the_clients_domain_is_created() {
    assert_eq!(
        subscribe(
            "https://metis.lanternworks.net/api/inbound/gateway",
            true,
            &json!("inbox")
        ),
        201
    );
}

#[test]
fn a_subscription_to_another_domain_is_refused() {
    assert_eq!(
        subscribe(
            "https://hooks.elsewhere.example/gateway",
            true,
            &json!("inbox")
        ),
        400
    );
}

#[test]
fn a_client_with_push_off_cannot_subscribe() {
    assert_eq!(
        subscribe(
            "https://metis.lanternworks.net/api/inbound/gateway",
            false,
            &json!("inbox")
        ),
        403
    );
}

#[test]
fn a_mail_subscription_names_a_folder() {
    assert_eq!(
        subscribe(
            "https://metis.lanternworks.net/api/inbound/gateway",
            true,
            &json!(null)
        ),
        400
    );
}

#[test]
fn a_subscription_for_an_account_without_a_grant_is_refused() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    fakes.accounts.add("ines", None, None);
    let body = json!({"account": "account-ines", "resource": "mail", "scope": "inbox", "url": "https://metis.lanternworks.net/hook"});
    assert_eq!(
        call(
            &gateway,
            json_request("POST", "/v2/subscriptions", Some(CLIENT_TOKEN), Some(&body))
        )
        .status
        .as_u16(),
        403
    );
}

#[test]
fn a_renewal_extends_the_subscription_by_a_week() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let body = json!({"account": "account-ana.rivas", "resource": "calendar", "scope": null, "url": "https://metis.lanternworks.net/hook"});
    let created = call(
        &gateway,
        json_request("POST", "/v2/subscriptions", Some(CLIENT_TOKEN), Some(&body)),
    )
    .json();
    fakes.platform.advance(jiff::SignedDuration::from_hours(24));
    let id = created["id"].as_str().unwrap();
    let renewed = call(
        &gateway,
        json_request(
            "PATCH",
            &format!("/v2/subscriptions/{id}"),
            Some(CLIENT_TOKEN),
            None,
        ),
    )
    .json();
    assert_eq!(
        (created["expiresAt"].clone(), renewed["expiresAt"].clone()),
        (json!("2026-03-11T12:00:00Z"), json!("2026-03-12T12:00:00Z"))
    );
}

#[test]
fn a_client_on_a_private_network_is_notified_over_plain_http() {
    let (gateway, fakes) = gateway();
    let (account, client) = signed_in_account(&fakes);
    let patched = call(
        &gateway,
        json_request(
            "PATCH",
            &format!("/v2/admin/clients/{client}"),
            Some(crate::fakes::ADMIN_KEY),
            Some(&json!({"domain": "metis", "redirectUri": null})),
        ),
    );
    let subscribed = |url: &str| {
        let body = json!({
            "account": account.to_string(),
            "resource": "mail",
            "scope": "inbox",
            "url": url,
        });
        call(
            &gateway,
            json_request("POST", "/v2/subscriptions", Some(CLIENT_TOKEN), Some(&body)),
        )
        .status
        .as_u16()
    };
    assert_eq!(
        (
            patched.status.as_u16(),
            subscribed("http://metis:3000/api/inbound"),
            subscribed("http://metis.lanternworks.net/api/inbound"),
        ),
        (200, 201, 400)
    );
}

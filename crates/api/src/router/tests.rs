use std::num::NonZeroU16;
use std::sync::Arc;

use futures_executor::block_on;
use metis_gateway_contract::calendar::{Calendar, CalendarLink};
use serde_json::json;
use utoipa::OpenApi;

use crate::fakes::{
    ACCOUNT_TOKEN, ADMIN_KEY, CLIENT_TOKEN, call, client, gateway, json_request, signed_in_account,
};
use crate::openapi::ApiDoc;
use crate::settings::EmptyTrashDays;

const ROUTES: [(&str, &str); 119] = [
    ("get", "/v2/health"),
    ("get", "/v2/capabilities"),
    ("get", "/.well-known/oauth-authorization-server"),
    ("get", "/.well-known/jwks.json"),
    ("get", "/oauth/authorize"),
    ("post", "/oauth/authorize"),
    ("post", "/oauth/token"),
    ("post", "/oauth/revoke"),
    ("get", "/account/password"),
    ("post", "/account/password"),
    ("get", "/fonts/{file}"),
    ("get", "/v2/account"),
    ("patch", "/v2/account"),
    ("put", "/v2/account/avatar"),
    ("delete", "/v2/account/avatar"),
    ("get", "/v2/admin/clients"),
    ("post", "/v2/admin/clients"),
    ("patch", "/v2/admin/clients/{id}"),
    ("delete", "/v2/admin/clients/{id}"),
    ("get", "/v2/admin/accounts"),
    ("post", "/v2/admin/accounts"),
    ("delete", "/v2/admin/accounts/{name}"),
    ("patch", "/v2/admin/accounts/{name}"),
    ("put", "/v2/admin/accounts/{name}/avatar"),
    ("delete", "/v2/admin/accounts/{name}/avatar"),
    ("post", "/v2/admin/accounts/{name}/sign-out"),
    ("get", "/v2/admin/accounts/{name}/tokens"),
    ("post", "/v2/admin/accounts/{name}/tokens"),
    ("delete", "/v2/admin/accounts/{name}/tokens/{id}"),
    ("post", "/v2/admin/accounts/{name}/unlock"),
    ("post", "/v2/admin/accounts/{name}/restore"),
    ("get", "/v2/admin/accounts/{name}/usage"),
    ("get", "/v2/admin/status"),
    ("post", "/v2/admin/accounts/{name}/link"),
    ("post", "/v2/admin/accounts/{name}/purge"),
    ("get", "/v2/subscriptions"),
    ("post", "/v2/subscriptions"),
    ("patch", "/v2/subscriptions/{id}"),
    ("delete", "/v2/subscriptions/{id}"),
    ("get", "/v2/mail/messages"),
    ("get", "/v2/mail/messages/ids"),
    ("post", "/v2/mail/messages/lookup"),
    ("get", "/v2/mail/unread"),
    ("post", "/v2/mail/messages/batch"),
    ("post", "/v2/mail/messages/delete"),
    ("get", "/v2/mail/messages/{id}"),
    ("patch", "/v2/mail/messages/{id}"),
    ("delete", "/v2/mail/messages/{id}"),
    ("post", "/v2/mail/messages/{id}/restore"),
    ("get", "/v2/mail/messages/{id}/raw"),
    ("get", "/v2/mail/messages/{id}/headers"),
    ("get", "/v2/mail/messages/{id}/attachments/{aid}"),
    ("get", "/v2/mail/threads"),
    ("get", "/v2/mail/threads/{id}"),
    ("post", "/v2/mail/search"),
    ("post", "/v2/mail/drafts"),
    ("put", "/v2/mail/drafts/{id}"),
    ("delete", "/v2/mail/drafts/{id}"),
    ("post", "/v2/mail/drafts/{id}/send"),
    ("post", "/v2/mail/send"),
    ("post", "/v2/mail/uploads"),
    ("delete", "/v2/mail/uploads/{id}"),
    ("put", "/v2/mail/uploads/{id}/parts/{n}"),
    ("post", "/v2/mail/uploads/{id}/complete"),
    ("get", "/v2/mail/changes"),
    ("get", "/v2/drive/entries"),
    ("get", "/v2/drive/entries/{id}"),
    ("patch", "/v2/drive/entries/{id}"),
    ("delete", "/v2/drive/entries/{id}"),
    ("post", "/v2/drive/entries/{id}/copy"),
    ("get", "/v2/drive/entries/{id}/download"),
    ("get", "/v2/drive/entries/{id}/content"),
    ("post", "/v2/drive/entries/{id}/trash"),
    ("post", "/v2/drive/entries/{id}/restore"),
    ("get", "/v2/drive/trash"),
    ("delete", "/v2/drive/trash"),
    ("post", "/v2/drive/folders"),
    ("post", "/v2/drive/uploads"),
    ("delete", "/v2/drive/uploads/{id}"),
    ("put", "/v2/drive/uploads/{id}/parts/{n}"),
    ("post", "/v2/drive/uploads/{id}/complete"),
    ("post", "/v2/drive/search"),
    ("get", "/v2/drive/quota"),
    ("get", "/v2/drive/changes"),
    ("get", "/v2/calendar/events"),
    ("post", "/v2/calendar/events"),
    ("post", "/v2/calendar/events/import"),
    ("get", "/v2/calendar/events/{id}"),
    ("patch", "/v2/calendar/events/{id}"),
    ("delete", "/v2/calendar/events/{id}"),
    ("post", "/v2/calendar/events/{id}/respond"),
    ("post", "/v2/calendar/search"),
    ("get", "/v2/calendar/groups"),
    ("post", "/v2/calendar/groups"),
    ("patch", "/v2/calendar/groups/{slug}"),
    ("delete", "/v2/calendar/groups/{slug}"),
    ("get", "/v2/calendar/groups/{slug}/link"),
    ("post", "/v2/calendar/groups/{slug}/link"),
    ("put", "/v2/calendar/groups/{slug}/link"),
    ("delete", "/v2/calendar/groups/{slug}/link"),
    ("get", "/v2/calendar/link"),
    ("post", "/v2/calendar/link"),
    ("put", "/v2/calendar/link"),
    ("delete", "/v2/calendar/link"),
    ("get", "/calendar/{file}"),
    ("get", "/v2/calendar/changes"),
    ("get", "/v2/contacts/cards"),
    ("post", "/v2/contacts/cards"),
    ("get", "/v2/contacts/cards/{id}"),
    ("put", "/v2/contacts/cards/{id}"),
    ("delete", "/v2/contacts/cards/{id}"),
    ("get", "/v2/contacts/export"),
    ("post", "/v2/contacts/lookup"),
    ("get", "/v2/contacts/groups"),
    ("post", "/v2/contacts/groups"),
    ("patch", "/v2/contacts/groups/{id}"),
    ("delete", "/v2/contacts/groups/{id}"),
    ("post", "/v2/contacts/search"),
    ("get", "/v2/contacts/changes"),
];

fn spec() -> serde_json::Value {
    serde_json::to_value(ApiDoc::openapi()).unwrap()
}

#[test]
fn the_committed_spec_matches_the_api_doc() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/openapi.json");
    let committed = std::fs::read_to_string(path).unwrap();
    assert_eq!(
        committed,
        format!("{}\n", ApiDoc::openapi().to_pretty_json().unwrap())
    );
}

#[test]
fn the_spec_lists_exactly_the_routes() {
    let spec = spec();
    let mut documented: Vec<(String, String)> = spec["paths"]
        .as_object()
        .unwrap()
        .iter()
        .flat_map(|(path, item)| {
            item.as_object()
                .unwrap()
                .keys()
                .filter(|key| ["get", "post", "put", "patch", "delete"].contains(&key.as_str()))
                .map(|method| (method.clone(), path.clone()))
                .collect::<Vec<_>>()
        })
        .collect();
    let mut listed: Vec<(String, String)> = ROUTES
        .iter()
        .map(|(method, path)| ((*method).to_owned(), (*path).to_owned()))
        .collect();
    documented.sort();
    listed.sort();
    assert_eq!(documented, listed);
}

#[test]
fn the_router_serves_every_route() {
    let (gateway, fakes) = gateway();
    let (account, _) = signed_in_account(&fakes);
    let link = CalendarLink {
        group: None,
        secret: "mgl_kiln".parse().unwrap(),
    };
    block_on(fakes.calendar.create_link(&account, link)).unwrap();
    let unserved: Vec<&(&str, &str)> = ROUTES
        .iter()
        .filter(|(method, path)| {
            let uri = path
                .replace("/calendar/{file}", "/calendar/mgl_kiln.ics")
                .replace("{id}", "x")
                .replace("{aid}", "y")
                .replace("{name}", "kiln")
                .replace("{slug}", "kiln")
                .replace("{n}", "1")
                .replace("{file}", &crate::fonts::FONTS.inter.file);
            let answer = call(
                &gateway,
                json_request(&method.to_uppercase(), &uri, None, None),
            );
            answer.status == axum::http::StatusCode::NOT_FOUND
                || answer.status == axum::http::StatusCode::METHOD_NOT_ALLOWED
        })
        .collect();
    assert!(unserved.is_empty(), "{unserved:?}");
}

fn resource_routes() -> Vec<(&'static str, String)> {
    ROUTES
        .iter()
        .filter(|(_, path)| {
            ["/v2/mail/", "/v2/drive/", "/v2/calendar/", "/v2/contacts/"]
                .iter()
                .any(|prefix| path.starts_with(prefix))
        })
        .map(|(method, path)| {
            (
                *method,
                path.replace("{id}", "x")
                    .replace("{slug}", "x")
                    .replace("{aid}", "y")
                    .replace("{n}", "1"),
            )
        })
        .collect()
}

fn refused(
    gateway: &std::sync::Arc<crate::gateway::Gateway>,
    token: impl Fn(&str) -> Option<&'static str>,
) -> Vec<(String, u16)> {
    resource_routes()
        .into_iter()
        .map(|(method, uri)| {
            let answer = call(
                gateway,
                json_request(&method.to_uppercase(), &uri, token(&uri), None),
            );
            (format!("{method} {uri}"), answer.status.as_u16())
        })
        .collect()
}

#[test]
fn every_resource_route_refuses_a_request_without_a_token() {
    let (gateway, _) = gateway();
    let answers = refused(&gateway, |_| None);
    assert_eq!(
        (
            answers.len(),
            answers.iter().filter(|(_, status)| *status != 401).count()
        ),
        (79, 0),
        "{answers:?}"
    );
}

#[test]
fn every_resource_route_refuses_a_token_without_its_scope() {
    let (gateway, fakes) = gateway();
    let lantern = client(&fakes, true);
    let odile = fakes.accounts.add("odile.marchetti", None, None);
    let tomas = fakes.accounts.add("tomas.okafor", None, None);
    fakes
        .oauth
        .issue_access(&lantern, &odile, "mail", "mga_odile-mail-only");
    fakes
        .oauth
        .issue_access(&lantern, &tomas, "drive", "mga_tomas-drive-only");
    let answers = refused(&gateway, |uri| {
        Some(if uri.starts_with("/v2/mail/") {
            "mga_tomas-drive-only"
        } else {
            "mga_odile-mail-only"
        })
    });
    assert_eq!(
        answers.iter().filter(|(_, status)| *status != 403).count(),
        0,
        "{answers:?}"
    );
}

#[test]
fn a_client_token_is_refused_on_a_resource_route() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let answer = call(
        &gateway,
        json_request("GET", "/v2/calendar/events", Some(CLIENT_TOKEN), None),
    );
    assert_eq!(
        (answer.status.as_u16(), answer.json()["error"].clone()),
        (403, json!("This route takes an account's access token."))
    );
}

#[test]
fn a_resource_not_served_has_no_routes() {
    let (gateway, _) = gateway();
    let mut without_drive = crate::gateway::Gateway {
        settings: gateway.settings.clone(),
        platform: gateway.platform.clone(),
        slugger: gateway.slugger.clone(),
        accounts: gateway.accounts.clone(),
        oauth: gateway.oauth.clone(),
        subscriptions: gateway.subscriptions.clone(),
        changes: gateway.changes.clone(),
        mail: gateway.mail.clone(),
        drive: None,
        calendar: gateway.calendar.clone(),
        contacts: gateway.contacts.clone(),
    };
    without_drive.contacts = None;
    let gateway = std::sync::Arc::new(without_drive);
    let answer = call(
        &gateway,
        json_request("GET", "/v2/drive/quota", Some(ACCOUNT_TOKEN), None),
    );
    assert_eq!(answer.status, axum::http::StatusCode::NOT_FOUND);
}

#[test]
fn health_is_public_and_reveals_nothing() {
    let (gateway, _) = gateway();
    let answer = call(&gateway, json_request("GET", "/v2/health", None, None));
    assert_eq!(
        (answer.status.as_u16(), answer.json()),
        (200, json!({"ok": true}))
    );
}

#[test]
fn capabilities_answer_a_client_token_with_what_the_gateway_serves() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let mut gateway = Arc::into_inner(gateway).unwrap();
    let mut answers = Vec::new();
    for (mail, drive) in [(None, NonZeroU16::new(90)), (NonZeroU16::new(45), None)] {
        gateway.settings.empty_trash_days = EmptyTrashDays { mail, drive };
        let shared = Arc::new(gateway);
        let request = json_request("GET", "/v2/capabilities", Some(CLIENT_TOKEN), None);
        answers.push(call(&shared, request).json());
        gateway = Arc::into_inner(shared).unwrap();
        gateway.drive = None;
        gateway.contacts = None;
    }
    assert_eq!(
        answers,
        [
            json!({
                "domain": "quillfeather.org",
                "resources": {
                    "mail": { "maxMessageBytes": 5606, "emptyTrashDays": null },
                    "drive": { "emptyTrashDays": 90 },
                    "calendar": {},
                    "contacts": {},
                },
            }),
            json!({
                "domain": "quillfeather.org",
                "resources": {
                    "mail": { "maxMessageBytes": 5606, "emptyTrashDays": 45 },
                    "drive": null,
                    "calendar": {},
                    "contacts": null,
                },
            }),
        ]
    );
}

#[test]
fn each_route_refuses_the_wrong_kind_of_credential() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let statuses = [
        call(
            &gateway,
            json_request("GET", "/v2/capabilities", Some(ACCOUNT_TOKEN), None),
        )
        .status,
        call(
            &gateway,
            json_request("GET", "/v2/capabilities", Some(ADMIN_KEY), None),
        )
        .status,
        call(
            &gateway,
            json_request("GET", "/v2/account", Some(CLIENT_TOKEN), None),
        )
        .status,
        call(
            &gateway,
            json_request("GET", "/v2/admin/clients", Some(ACCOUNT_TOKEN), None),
        )
        .status,
        call(&gateway, json_request("GET", "/v2/account", None, None)).status,
        call(
            &gateway,
            json_request("GET", "/v2/account", Some("mga_unknown"), None),
        )
        .status,
        call(
            &gateway,
            json_request("GET", "/v2/admin/clients", Some("mgk_wrong-admin"), None),
        )
        .status,
    ];
    assert_eq!(
        statuses.map(|status| status.as_u16()),
        [403, 403, 403, 403, 401, 401, 401]
    );
}

#[test]
fn an_error_answers_a_sentence_in_json() {
    let (gateway, _) = gateway();
    let answer = call(&gateway, json_request("GET", "/v2/account", None, None));
    assert_eq!(
        answer.json(),
        json!({"error": "A bearer token is needed.", "code": "unauthorized"})
    );
}

#[test]
fn a_body_over_the_limit_answers_413() {
    let (gateway, fakes) = gateway();
    signed_in_account(&fakes);
    let huge = json!({"name": "x".repeat(70_000)});
    let answer = call(
        &gateway,
        json_request("POST", "/v2/admin/clients", Some(ADMIN_KEY), Some(&huge)),
    );
    assert_eq!(answer.status.as_u16(), 413);
}

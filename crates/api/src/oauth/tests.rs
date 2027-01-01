use futures_executor::block_on;
use metis_gateway_contract::mail::Folder;
use metis_gateway_contract::oauth::OAuthStore;
use metis_gateway_contract::subscription::{Subscription, SubscriptionTarget};
use serde_json::json;

use crate::fakes::{
    ADMIN_KEY, Answer, Fakes, at, call, client, form_request, gateway, id, json_request,
};

const REDIRECT: &str = "https://metis.lanternworks.net/api/connect/gateway";
const SECRET: &str = "mgs_lantern-secret";

fn authorize_uri(scope: &str, state: &str) -> String {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("response_type", "code"),
            ("client_id", "client-lantern"),
            ("redirect_uri", REDIRECT),
            ("state", state),
            ("scope", scope),
        ])
        .finish();
    format!("/oauth/authorize?{query}")
}

fn params<'a>(scope: &'a str, state: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        ("response_type", "code"),
        ("client_id", "client-lantern"),
        ("redirect_uri", REDIRECT),
        ("state", state),
        ("scope", scope),
    ]
}

fn setup() -> (std::sync::Arc<crate::gateway::Gateway>, Fakes) {
    let (gateway, fakes) = gateway();
    fakes
        .accounts
        .add("ana.rivas", Some("Ana Rivas"), Some("glaze-and-fire-2026"));
    client(&fakes, true);
    (gateway, fakes)
}

fn query_of(answer: &Answer) -> Vec<(String, String)> {
    let location = answer.header("location").unwrap();
    url::Url::parse(&location)
        .unwrap()
        .query_pairs()
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect()
}

fn value(pairs: &[(String, String)], key: &str) -> Option<String> {
    pairs
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.clone())
}

fn consent_field(answer: &Answer) -> String {
    let html = answer.text();
    let start = html.find(r#"name="consent" value=""#).unwrap() + r#"name="consent" value=""#.len();
    html[start..].split('"').next().unwrap().to_owned()
}

fn cookie_of(answer: &Answer) -> String {
    answer
        .header("set-cookie")
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

fn sign_in(gateway: &std::sync::Arc<crate::gateway::Gateway>, scope: &str) -> Answer {
    let mut form = params(scope, "kiln-81");
    form.extend([
        ("action", "sign_in"),
        ("name", "ana.rivas"),
        ("password", "glaze-and-fire-2026"),
    ]);
    call(gateway, form_request("/oauth/authorize", &form, None))
}

fn allow(gateway: &std::sync::Arc<crate::gateway::Gateway>, consent: &str) -> Answer {
    call(
        gateway,
        form_request(
            "/oauth/authorize",
            &[("action", "allow"), ("consent", consent)],
            None,
        ),
    )
}

fn exchange(gateway: &std::sync::Arc<crate::gateway::Gateway>, code: &str) -> Answer {
    call(
        gateway,
        form_request(
            "/oauth/token",
            &[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", REDIRECT),
                ("client_id", "client-lantern"),
                ("client_secret", SECRET),
            ],
            None,
        ),
    )
}

fn code_after_sign_in(
    gateway: &std::sync::Arc<crate::gateway::Gateway>,
    scope: &str,
) -> (String, String) {
    let consent = sign_in(gateway, scope);
    let cookie = cookie_of(&consent);
    let redirected = allow(gateway, &consent_field(&consent));
    (value(&query_of(&redirected), "code").unwrap(), cookie)
}

#[test]
fn signing_in_and_allowing_gives_tokens_that_open_the_account() {
    let (gateway, _) = setup();
    let page = call(
        &gateway,
        json_request("GET", &authorize_uri("mail", "kiln-81"), None, None),
    );
    let consent = sign_in(&gateway, "mail");
    let redirected = allow(&gateway, &consent_field(&consent));
    let pairs = query_of(&redirected);
    let tokens = exchange(&gateway, &value(&pairs, "code").unwrap()).json();
    let access = tokens["access_token"].as_str().unwrap();
    let profile = call(
        &gateway,
        json_request("GET", "/v2/account", Some(access), None),
    );
    assert_eq!(
        (
            page.status.as_u16(),
            page.text().contains("Lantern Metis wants to connect"),
            consent.text().contains("Your mail"),
            redirected.status.as_u16(),
            value(&pairs, "state"),
            access.starts_with("mga_"),
            tokens["refresh_token"]
                .as_str()
                .unwrap()
                .starts_with("mgr_"),
            tokens["expires_in"].clone(),
            tokens["scope"].clone(),
            profile.json()["email"].clone(),
        ),
        (
            200,
            true,
            true,
            303,
            Some("kiln-81".to_owned()),
            true,
            true,
            json!(900),
            json!("mail"),
            json!("ana.rivas@quillfeather.org"),
        )
    );
}

#[test]
fn an_unknown_app_is_refused_before_any_page() {
    let (gateway, _) = setup();
    let uri = authorize_uri("mail", "kiln-81").replace("client-lantern", "client-stranger");
    let answer = call(&gateway, json_request("GET", &uri, None, None));
    assert_eq!(
        (
            answer.status.as_u16(),
            answer.text().contains("not registered")
        ),
        (400, true)
    );
}

#[test]
fn a_redirect_other_than_the_registered_one_is_refused() {
    let (gateway, _) = setup();
    let uri = authorize_uri("mail", "kiln-81").replace("api%2Fconnect", "api%2Fsteal");
    assert_eq!(
        call(&gateway, json_request("GET", &uri, None, None))
            .status
            .as_u16(),
        400
    );
}

#[test]
fn a_request_without_state_is_sent_back_with_an_error() {
    let (gateway, _) = setup();
    let answer = call(
        &gateway,
        json_request("GET", &authorize_uri("mail", ""), None, None),
    );
    assert_eq!(
        value(&query_of(&answer), "error"),
        Some("invalid_request".to_owned())
    );
}

#[test]
fn a_scope_the_gateway_does_not_serve_is_sent_back_with_an_error() {
    let (gateway, _) = setup();
    let answer = call(
        &gateway,
        json_request("GET", &authorize_uri("mail subscriptions", "s"), None, None),
    );
    assert_eq!(
        value(&query_of(&answer), "error"),
        Some("invalid_scope".to_owned())
    );
}

#[test]
fn a_wrong_password_shows_the_page_again() {
    let (gateway, _) = setup();
    let mut form = params("mail", "kiln-81");
    form.extend([
        ("action", "sign_in"),
        ("name", "ana.rivas"),
        ("password", "not-the-glaze-password"),
    ]);
    let answer = call(&gateway, form_request("/oauth/authorize", &form, None));
    assert_eq!(
        (
            answer.status.as_u16(),
            answer
                .text()
                .contains("The account name or password is wrong.")
        ),
        (401, true)
    );
}

#[test]
fn a_throttled_sign_in_says_how_long_to_wait() {
    let (gateway, fakes) = setup();
    fakes.accounts.throttle_until(at("2026-03-04T12:04:00Z"));
    let answer = sign_in(&gateway, "mail");
    assert_eq!(
        (
            answer.status.as_u16(),
            answer.text().contains(
                r#"Try again <time datetime="2026-03-04T12:04:00Z" data-until>in 4 minutes</time>."#
            )
        ),
        (429, true)
    );
}

#[test]
fn a_throttled_password_change_says_how_long_to_wait() {
    let (gateway, fakes) = setup();
    fakes.accounts.throttle_until(at("2026-03-04T13:30:00Z"));
    let code = metis_gateway_contract::account::RecoveryCode::from_random([4, 4, 3, 4, 5, 6, 7, 8])
        .to_string();
    let answer = call(
        &gateway,
        form_request(
            "/account/password",
            &[
                ("name", "ana.rivas"),
                ("token", &code),
                ("password", "a-new-kiln-password-26"),
            ],
            None,
        ),
    );
    assert_eq!(
        (
            answer.status.as_u16(),
            answer
                .text()
                .contains("data-until>in 1 hour 30 minutes</time>")
        ),
        (429, true)
    );
}

#[test]
fn the_consent_page_names_where_the_app_sends_you_back() {
    let (gateway, _) = setup();
    let consent = sign_in(&gateway, "mail");
    assert!(
        consent
            .text()
            .contains(r#"you go back to <span class="mono">metis.lanternworks.net</span>"#)
    );
}

#[test]
fn an_expired_consent_shows_the_clock_above_its_message() {
    let (gateway, _) = setup();
    let answer = allow(&gateway, "kiln-consent-forged");
    let html = answer.text();
    assert_eq!(
        (
            answer.status.as_u16(),
            html.contains("Sign-in expired"),
            html.contains("<path d=\"M12 6v6l4 2\"/></svg></span>\n<h1 "),
        ),
        (400, true, true)
    );
}

#[test]
fn denying_sends_the_user_back_with_access_denied() {
    let (gateway, _) = setup();
    let consent = sign_in(&gateway, "mail");
    let answer = call(
        &gateway,
        form_request(
            "/oauth/authorize",
            &[("action", "deny"), ("consent", &consent_field(&consent))],
            None,
        ),
    );
    let pairs = query_of(&answer);
    assert_eq!(
        (value(&pairs, "error"), value(&pairs, "state")),
        (Some("access_denied".to_owned()), Some("kiln-81".to_owned()))
    );
}

#[test]
fn a_signed_in_user_asking_for_granted_scopes_skips_sign_in_and_consent() {
    let (gateway, _) = setup();
    let (code, cookie) = code_after_sign_in(&gateway, "mail");
    exchange(&gateway, &code);
    let mut request = json_request("GET", &authorize_uri("mail", "kiln-82"), None, None);
    request
        .headers_mut()
        .insert("cookie", cookie.parse().unwrap());
    let answer = call(&gateway, request);
    let pairs = query_of(&answer);
    assert_eq!(
        (value(&pairs, "state"), value(&pairs, "code").is_some()),
        (Some("kiln-82".to_owned()), true)
    );
}

fn prompted(
    gateway: &std::sync::Arc<crate::gateway::Gateway>,
    scope: &str,
    prompt: &str,
    cookie: Option<&str>,
) -> Answer {
    let uri = format!(
        "{}&prompt={}",
        authorize_uri(scope, "kiln-85"),
        prompt.replace(' ', "+")
    );
    let mut request = json_request("GET", &uri, None, None);
    if let Some(cookie) = cookie {
        request
            .headers_mut()
            .insert("cookie", cookie.parse().unwrap());
    }
    call(gateway, request)
}

#[test]
fn an_app_can_ask_a_signed_in_user_to_choose_the_account() {
    let (gateway, _) = setup();
    let (code, cookie) = code_after_sign_in(&gateway, "mail");
    exchange(&gateway, &code);
    for prompt in ["select_account", "consent select_account"] {
        let page = prompted(&gateway, "mail", prompt, Some(&cookie));
        assert_eq!(
            (
                page.status.as_u16(),
                page.text()
                    .contains("Continue as ana.rivas@quillfeather.org"),
                page.text().contains("Use another account"),
            ),
            (200, true, true),
            "{prompt}"
        );

        let continued = allow(&gateway, &consent_field(&page));
        let pairs = query_of(&continued);
        let tokens = exchange(&gateway, &value(&pairs, "code").unwrap()).json();
        assert_eq!(
            (value(&pairs, "state"), tokens["scope"].clone()),
            (Some("kiln-85".to_owned()), json!("mail")),
            "{prompt}"
        );
    }
}

#[test]
fn a_prompt_the_gateway_does_not_know_changes_nothing() {
    let (gateway, _) = setup();
    let (code, cookie) = code_after_sign_in(&gateway, "mail");
    exchange(&gateway, &code);
    for prompt in ["", "login", "select_accounts"] {
        let answer = prompted(&gateway, "mail", prompt, Some(&cookie));
        assert!(value(&query_of(&answer), "code").is_some(), "{prompt}");
    }
}

fn hinted(
    gateway: &std::sync::Arc<crate::gateway::Gateway>,
    hint: &str,
    cookie: Option<&str>,
) -> Answer {
    let uri = format!("{}&login_hint={hint}", authorize_uri("mail", "kiln-86"));
    let mut request = json_request("GET", &uri, None, None);
    if let Some(cookie) = cookie {
        let headers = request.headers_mut();
        headers.insert("cookie", cookie.parse().unwrap());
    }
    call(gateway, request)
}

#[test]
fn a_hint_naming_the_signed_in_account_continues_as_it() {
    let (gateway, _) = setup();
    let (code, cookie) = code_after_sign_in(&gateway, "mail");
    exchange(&gateway, &code);
    for hint in [
        "ana.rivas@quillfeather.org",
        "Ana.Rivas@Quillfeather.org",
        "ana.rivas",
    ] {
        let answer = hinted(&gateway, hint, Some(&cookie));
        assert!(value(&query_of(&answer), "code").is_some(), "{hint}");
    }
}

#[test]
fn a_hint_naming_another_account_asks_for_its_password() {
    let (gateway, _) = setup();
    let (code, cookie) = code_after_sign_in(&gateway, "mail");
    exchange(&gateway, &code);
    for cookie in [None, Some(cookie.as_str())] {
        let page = hinted(&gateway, "bo.tanaka@quillfeather.org", cookie).text();
        assert_eq!(
            (
                page.contains(r#"name="password""#),
                page.contains(r#"value="bo.tanaka""#),
            ),
            (true, true),
            "{cookie:?}"
        );
    }
}

#[test]
fn a_hint_that_names_no_account_here_changes_nothing() {
    let (gateway, _) = setup();
    let (code, cookie) = code_after_sign_in(&gateway, "mail");
    exchange(&gateway, &code);
    for hint in ["", "ana.rivas@lanternworks.net", "not%20a%20name"] {
        let continued = hinted(&gateway, hint, Some(&cookie));
        let page = hinted(&gateway, hint, None).text();
        assert_eq!(
            (
                value(&query_of(&continued), "code").is_some(),
                page.contains(r#"name="name""#),
                page.contains(r#"value="""#),
            ),
            (true, true, true),
            "{hint}"
        );
    }
}

#[test]
fn choosing_the_account_adds_no_page_to_sign_in_or_consent() {
    let (gateway, _) = setup();
    let signed_out = prompted(&gateway, "mail", "select_account", None).text();
    let (code, cookie) = code_after_sign_in(&gateway, "mail");
    exchange(&gateway, &code);
    let consent = prompted(&gateway, "drive", "select_account", Some(&cookie)).text();
    assert_eq!(
        (
            signed_out.contains(r#"name="password""#),
            signed_out.contains("Continue as"),
            consent.contains("Your drive"),
            consent.contains("Use another account"),
            consent.contains("Continue as"),
        ),
        (true, false, true, true, false)
    );
}

#[test]
fn a_second_authorization_adds_its_scope_to_the_one_grant() {
    let (gateway, fakes) = setup();
    let (code, cookie) = code_after_sign_in(&gateway, "mail");
    exchange(&gateway, &code);
    let mut request = json_request("GET", &authorize_uri("drive", "kiln-83"), None, None);
    request
        .headers_mut()
        .insert("cookie", cookie.parse().unwrap());
    let consent = call(&gateway, request);
    let redirected = allow(&gateway, &consent_field(&consent));
    let tokens = exchange(&gateway, &value(&query_of(&redirected), "code").unwrap()).json();
    let grants = fakes.oauth.grants();
    assert_eq!(
        (
            consent.text().contains("Your drive"),
            consent.text().contains("Your mail"),
            tokens["scope"].clone(),
            grants.len(),
            grants.first().unwrap().authorization.scopes.to_string(),
        ),
        (true, false, json!("mail drive"), 1, "mail drive".to_owned())
    );
}

#[test]
fn setting_a_password_ends_the_sign_in() {
    let (gateway, fakes) = setup();
    let (_, cookie) = code_after_sign_in(&gateway, "mail");
    fakes
        .accounts
        .change_password(&id("account-ana.rivas"), "a-new-kiln-password-26");
    let mut request = json_request("GET", &authorize_uri("mail", "kiln-84"), None, None);
    request
        .headers_mut()
        .insert("cookie", cookie.parse().unwrap());
    let answer = call(&gateway, request);
    assert!(answer.text().contains(r#"name="password""#));
}

fn refresh(gateway: &std::sync::Arc<crate::gateway::Gateway>, token: &str) -> Answer {
    call(
        gateway,
        form_request(
            "/oauth/token",
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", token),
                ("client_id", "client-lantern"),
                ("client_secret", SECRET),
            ],
            None,
        ),
    )
}

#[test]
fn a_refresh_repeated_within_the_grace_period_answers_the_same_pair() {
    let (gateway, _) = setup();
    let (code, _) = code_after_sign_in(&gateway, "mail");
    let first = exchange(&gateway, &code).json();
    let old = first["refresh_token"].as_str().unwrap();
    let rotated = refresh(&gateway, old).json();
    let repeated = refresh(&gateway, old).json();
    assert_eq!(
        (
            rotated["access_token"].clone(),
            rotated["refresh_token"].clone(),
            rotated["access_token"] == first["access_token"],
        ),
        (
            repeated["access_token"].clone(),
            repeated["refresh_token"].clone(),
            false
        )
    );
}

#[test]
fn a_replaced_refresh_token_used_after_the_grace_period_revokes_the_grant() {
    let (gateway, fakes) = setup();
    let (code, _) = code_after_sign_in(&gateway, "mail");
    let first = exchange(&gateway, &code).json();
    let old = first["refresh_token"].as_str().unwrap();
    refresh(&gateway, old);
    fakes.platform.advance(jiff::SignedDuration::from_mins(2));
    let answer = refresh(&gateway, old);
    assert_eq!(
        (
            answer.status.as_u16(),
            answer.json()["error"].clone(),
            fakes.oauth.grants().len()
        ),
        (400, json!("invalid_grant"), 0)
    );
}

#[test]
fn a_used_code_cannot_be_exchanged_twice() {
    let (gateway, _) = setup();
    let (code, _) = code_after_sign_in(&gateway, "mail");
    exchange(&gateway, &code);
    assert_eq!(
        exchange(&gateway, &code).json()["error"],
        json!("invalid_grant")
    );
}

#[test]
fn an_expired_code_is_refused() {
    let (gateway, fakes) = setup();
    let (code, _) = code_after_sign_in(&gateway, "mail");
    fakes.platform.advance(jiff::SignedDuration::from_mins(6));
    assert_eq!(
        exchange(&gateway, &code).json()["error"],
        json!("invalid_grant")
    );
}

#[test]
fn a_client_token_comes_from_the_secret_in_a_basic_header() {
    let (gateway, _) = setup();
    let mut request = form_request(
        "/oauth/token",
        &[("grant_type", "client_credentials")],
        None,
    );
    let basic = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        format!("client-lantern:{SECRET}"),
    );
    request
        .headers_mut()
        .insert("authorization", format!("Basic {basic}").parse().unwrap());
    let tokens = call(&gateway, request).json();
    assert_eq!(
        (
            tokens["access_token"].as_str().unwrap().starts_with("mgc_"),
            tokens["scope"].clone(),
            tokens["expires_in"].clone(),
            tokens.get("refresh_token").is_none(),
        ),
        (true, json!("subscriptions"), json!(300), true)
    );
}

#[test]
fn a_wrong_secret_is_refused_as_an_unknown_client() {
    let (gateway, _) = setup();
    let answer = call(
        &gateway,
        form_request(
            "/oauth/token",
            &[
                ("grant_type", "client_credentials"),
                ("client_id", "client-lantern"),
                ("client_secret", "mgs_guessed"),
            ],
            None,
        ),
    );
    assert_eq!(
        (answer.status.as_u16(), answer.json()["error"].clone()),
        (401, json!("invalid_client"))
    );
}

fn revoke(gateway: &std::sync::Arc<crate::gateway::Gateway>, token: &str) -> Answer {
    call(
        gateway,
        form_request(
            "/oauth/revoke",
            &[
                ("token", token),
                ("client_id", "client-lantern"),
                ("client_secret", SECRET),
            ],
            None,
        ),
    )
}

fn inbox_subscription(client: &str) -> Subscription {
    Subscription {
        id: id(&format!("subscription-of-{client}")),
        client: id(client),
        account: id("account-ana.rivas"),
        target: SubscriptionTarget::Mail(Folder::Inbox),
        url: id("https://metis.lanternworks.net/api/inbound/gateway"),
        expires_at: at("2026-03-11T12:00:00Z"),
        failing_since: None,
    }
}

#[test]
fn revoking_any_token_of_a_grant_ends_the_clients_access_and_its_subscriptions() {
    for presented in ["access_token", "refresh_token"] {
        let (gateway, fakes) = setup();
        let (code, _) = code_after_sign_in(&gateway, "mail");
        let first = exchange(&gateway, &code).json();
        let second = refresh(&gateway, first["refresh_token"].as_str().unwrap()).json();
        fakes
            .subscriptions
            .put(inbox_subscription("client-lantern"));
        fakes.subscriptions.put(inbox_subscription("client-ferry"));

        let answer = revoke(&gateway, first[presented].as_str().unwrap());

        let opened = |tokens: &serde_json::Value| {
            let access = tokens["access_token"].as_str();
            call(&gateway, json_request("GET", "/v2/account", access, None))
                .status
                .as_u16()
        };
        assert_eq!(
            (
                answer.status.as_u16(),
                opened(&first),
                opened(&second),
                refresh(&gateway, second["refresh_token"].as_str().unwrap())
                    .status
                    .as_u16(),
                fakes.oauth.grants().len(),
                fakes.subscriptions.all(),
            ),
            (
                200,
                401,
                401,
                400,
                0,
                vec![inbox_subscription("client-ferry")]
            ),
            "{presented}"
        );
    }
}

#[test]
fn a_client_cannot_revoke_the_token_of_another() {
    let (gateway, fakes) = setup();
    fakes.oauth.issue_access(
        &id("client-ferry"),
        &id("account-ana.rivas"),
        "mail",
        "mga_ferry",
    );
    fakes.subscriptions.put(inbox_subscription("client-ferry"));
    fakes
        .oauth
        .issue_client_token(&id("client-ferry"), "mgc_ferry");

    for token in ["mga_ferry", "mgc_ferry"] {
        let answer = revoke(&gateway, token);
        assert_eq!(
            (answer.status.as_u16(), answer.json()["error"].clone()),
            (400, json!("invalid_grant")),
            "{token}"
        );
    }
    let kept = block_on(fakes.oauth.client_access(&crate::token::hash("mgc_ferry")));
    assert_eq!(
        (
            fakes.oauth.grants().len(),
            fakes.subscriptions.all().len(),
            kept.unwrap().is_some()
        ),
        (1, 1, true)
    );
}

#[test]
fn revoking_a_client_token_ends_that_token_alone() {
    let (gateway, fakes) = setup();
    let (code, _) = code_after_sign_in(&gateway, "mail");
    exchange(&gateway, &code);
    fakes
        .subscriptions
        .put(inbox_subscription("client-lantern"));
    let token = client_token(&gateway);

    let answer = revoke(&gateway, &token);

    assert_eq!(
        (
            answer.status.as_u16(),
            call(
                &gateway,
                json_request("GET", "/v2/capabilities", Some(&token), None)
            )
            .status
            .as_u16(),
            fakes.oauth.grants().len(),
            fakes.subscriptions.all().len(),
        ),
        (200, 401, 1, 1)
    );
}

#[test]
fn revoking_a_token_nobody_was_given_succeeds() {
    let (gateway, _) = setup();
    for token in ["mga_unknown", "mgr_unknown", "mgc_unknown", "unknown"] {
        assert_eq!(revoke(&gateway, token).status.as_u16(), 200, "{token}");
    }
}

fn client_token(gateway: &std::sync::Arc<crate::gateway::Gateway>) -> String {
    call(
        gateway,
        form_request(
            "/oauth/token",
            &[
                ("grant_type", "client_credentials"),
                ("client_id", "client-lantern"),
                ("client_secret", SECRET),
            ],
            None,
        ),
    )
    .json()["access_token"]
        .as_str()
        .unwrap()
        .to_owned()
}

const EXCHANGE: &str = "urn:ietf:params:oauth:grant-type:token-exchange";
const ACCESS_TYPE: &str = "urn:ietf:params:oauth:token-type:access_token";

fn account_token(gateway: &std::sync::Arc<crate::gateway::Gateway>) -> (String, String) {
    let created = call(
        gateway,
        json_request(
            "POST",
            "/v2/admin/accounts/ana.rivas/tokens",
            Some(ADMIN_KEY),
            Some(&json!({"name": "Studio Metis"})),
        ),
    )
    .json();
    let text = |field: &str| created[field].as_str().unwrap().to_owned();
    (text("id"), text("token"))
}

fn exchanged(
    gateway: &std::sync::Arc<crate::gateway::Gateway>,
    subject: &str,
    more: &[(&str, &str)],
) -> Answer {
    let mut form = vec![
        ("grant_type", EXCHANGE),
        ("subject_token", subject),
        ("client_id", "client-lantern"),
        ("client_secret", SECRET),
    ];
    form.extend_from_slice(more);
    call(gateway, form_request("/oauth/token", &form, None))
}

#[test]
fn an_account_token_opens_the_whole_account_without_a_browser() {
    let (gateway, _) = setup();
    let (_, token) = account_token(&gateway);
    let answer = exchanged(&gateway, &token, &[("subject_token_type", ACCESS_TYPE)]);
    let tokens = answer.json();
    let opened = call(
        &gateway,
        json_request(
            "GET",
            "/v2/account",
            Some(tokens["access_token"].as_str().unwrap()),
            None,
        ),
    );
    assert_eq!(
        (
            tokens["scope"].clone(),
            tokens["issued_token_type"].clone(),
            tokens["token_type"].clone(),
            tokens["expires_in"].clone(),
            answer.header("cache-control"),
            opened.json()["email"].clone(),
        ),
        (
            json!("mail drive calendar contacts"),
            json!(ACCESS_TYPE),
            json!("Bearer"),
            json!(900),
            Some("no-store".to_owned()),
            json!("ana.rivas@quillfeather.org"),
        )
    );
    let renewed = refresh(&gateway, tokens["refresh_token"].as_str().unwrap());
    assert_eq!(renewed.status.as_u16(), 200);
}

#[test]
fn a_client_may_take_less_than_the_account_token_gives() {
    let (gateway, _) = setup();
    let (_, token) = account_token(&gateway);
    let scoped = |scope: &str| {
        exchanged(
            &gateway,
            &token,
            &[("subject_token_type", ACCESS_TYPE), ("scope", scope)],
        )
        .json()
    };
    assert_eq!(scoped("subscriptions")["error"], "invalid_scope");
    assert_eq!(scoped("calendar")["scope"], "calendar");
}

#[test]
fn only_an_account_token_of_the_named_type_is_exchanged() {
    let (gateway, _) = setup();
    let (_, token) = account_token(&gateway);
    let access =
        exchanged(&gateway, &token, &[("subject_token_type", ACCESS_TYPE)]).json()["access_token"]
            .as_str()
            .unwrap()
            .to_owned();
    let refusals = [
        exchanged(&gateway, &token, &[]),
        exchanged(&gateway, &access, &[("subject_token_type", ACCESS_TYPE)]),
        exchanged(
            &gateway,
            "mgt_nobody-was-given-this",
            &[("subject_token_type", ACCESS_TYPE)],
        ),
    ];
    for refusal in refusals {
        assert_eq!(
            (refusal.status.as_u16(), refusal.json()["error"].clone()),
            (400, json!("invalid_request"))
        );
    }
}

#[test]
fn an_account_token_is_no_credential_for_the_account_itself() {
    let (gateway, _) = setup();
    let (_, token) = account_token(&gateway);
    let answer = call(
        &gateway,
        json_request("GET", "/v2/account", Some(&token), None),
    );
    assert_eq!(answer.status.as_u16(), 401);
}

#[test]
fn a_new_password_that_signs_out_apps_ends_the_account_tokens_too() {
    let (gateway, _) = setup();
    let (_, token) = account_token(&gateway);
    set_password(&gateway, RIGHT_CODE, SIGN_OUT);
    let answer = exchanged(&gateway, &token, &[("subject_token_type", ACCESS_TYPE)]);
    assert_eq!(answer.json()["error"], "invalid_request");
}

#[test]
fn revoking_an_account_token_disconnects_the_app_that_used_it() {
    let (gateway, fakes) = setup();
    let (id, token) = account_token(&gateway);
    let access =
        exchanged(&gateway, &token, &[("subject_token_type", ACCESS_TYPE)]).json()["access_token"]
            .as_str()
            .unwrap()
            .to_owned();
    let watched = json!({
        "account": "account-ana.rivas",
        "resource": "mail",
        "scope": "inbox",
        "url": "https://metis.lanternworks.net/api/inbound",
    });
    let client_token = client_token(&gateway);
    call(
        &gateway,
        json_request(
            "POST",
            "/v2/subscriptions",
            Some(&client_token),
            Some(&watched),
        ),
    );
    let before = fakes.subscriptions.all().len();
    let revoke = || {
        call(
            &gateway,
            json_request(
                "DELETE",
                &format!("/v2/admin/accounts/ana.rivas/tokens/{id}"),
                Some(ADMIN_KEY),
                None,
            ),
        )
        .status
        .as_u16()
    };
    let (first, second) = (revoke(), revoke());
    let opened = call(
        &gateway,
        json_request("GET", "/v2/account", Some(&access), None),
    );
    assert_eq!(
        (
            before,
            first,
            second,
            opened.status.as_u16(),
            fakes.subscriptions.all().len()
        ),
        (1, 204, 404, 401, 0)
    );
}

#[test]
fn the_metadata_lists_the_served_scopes_and_the_key_set() {
    let (gateway, _) = setup();
    let metadata = call(
        &gateway,
        json_request("GET", "/.well-known/oauth-authorization-server", None, None),
    )
    .json();
    assert_eq!(
        (
            metadata["scopes_supported"].clone(),
            metadata["grant_types_supported"].clone(),
            metadata["jwks_uri"].clone(),
            metadata["issuer"].clone()
        ),
        (
            json!(["mail", "drive", "calendar", "contacts", "subscriptions"]),
            json!([
                "authorization_code",
                "refresh_token",
                "client_credentials",
                "urn:ietf:params:oauth:grant-type:token-exchange",
            ]),
            json!("https://gw.quillfeather.org/.well-known/jwks.json"),
            json!("https://gw.quillfeather.org"),
        )
    );
}

#[test]
fn the_key_set_publishes_the_signing_key() {
    let (gateway, _) = setup();
    assert_eq!(
        call(
            &gateway,
            json_request("GET", "/.well-known/jwks.json", None, None)
        )
        .json(),
        json!({"keys": [{
            "kty": "OKP",
            "crv": "Ed25519",
            "x": "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo",
            "kid": "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k",
            "use": "sig",
            "alg": "EdDSA",
        }]})
    );
}

#[test]
fn a_recovery_code_sets_a_new_password_and_shows_new_codes() {
    let (gateway, fakes) = setup();
    let code = metis_gateway_contract::account::RecoveryCode::from_random([1, 1, 3, 4, 5, 6, 7, 8])
        .to_string();
    let answer = call(
        &gateway,
        form_request(
            "/account/password",
            &[
                ("name", "ana.rivas"),
                ("token", &code),
                ("password", "a-new-kiln-password-26"),
            ],
            None,
        ),
    );
    let signed_in = block_on(metis_gateway_contract::account::Accounts::sign_in(
        fakes.accounts.as_ref(),
        &id("ana.rivas"),
        &id("a-new-kiln-password-26"),
    ));
    assert_eq!(
        (
            answer.status.as_u16(),
            answer.text().matches("<code>").count(),
            answer
                .text()
                .contains("Recovery codes for ana.rivas@quillfeather.org"),
            signed_in.is_ok()
        ),
        (200, 10, true, true)
    );
}

#[test]
fn a_wrong_recovery_code_leaves_the_password() {
    let (gateway, _) = setup();
    let answer = call(
        &gateway,
        form_request(
            "/account/password",
            &[
                ("name", "ana.rivas"),
                ("token", "0000000000000"),
                ("password", "a-new-kiln-password-26"),
            ],
            None,
        ),
    );
    assert_eq!(answer.status.as_u16(), 400);
}

#[test]
fn the_password_page_prefills_the_token() {
    let (gateway, _) = setup();
    let answer = call(
        &gateway,
        json_request("GET", "/account/password?token=link_abc", None, None),
    );
    assert!(answer.text().contains(r#"readonly value="link_abc""#));
}

#[test]
fn the_password_page_without_a_link_asks_for_a_recovery_code() {
    let (gateway, _) = setup();
    let answer = call(
        &gateway,
        json_request("GET", "/account/password", None, None),
    );
    assert_eq!(
        (
            answer.text().contains("Recovery code</span>"),
            answer.text().contains("readonly"),
        ),
        (true, false)
    );
}

#[test]
fn a_client_without_a_redirect_cannot_start_sign_in() {
    let (gateway, fakes) = gateway();
    let mut lantern = block_on(fakes.oauth.client(&id("client-lantern"))).unwrap();
    if lantern.is_none() {
        client(&fakes, true);
        lantern = block_on(fakes.oauth.client(&id("client-lantern"))).unwrap();
    }
    let mut lantern = lantern.unwrap();
    lantern.redirect_uri = None;
    block_on(fakes.oauth.update_client(lantern)).unwrap();
    let answer = call(
        &gateway,
        json_request("GET", &authorize_uri("mail", "s"), None, None),
    );
    assert_eq!(
        (
            answer.status.as_u16(),
            answer.text().contains("redirect address is set")
        ),
        (400, true)
    );
}

#[test]
fn using_another_account_ends_the_sign_in_with_a_cookie_browsers_accept() {
    let (gateway, _) = setup();
    let cookie = cookie_of(&sign_in(&gateway, "mail"));
    let mut form = params("mail", "kiln-81");
    form.push(("action", "switch"));
    let ended = call(
        &gateway,
        form_request("/oauth/authorize", &form, Some(&cookie)),
    )
    .header("set-cookie")
    .unwrap();
    assert_eq!(
        ["=;", "Secure", "Path=/", "Max-Age=0"].map(|part| ended.contains(part)),
        [true; 4],
        "{ended}"
    );
}

fn connected() -> (std::sync::Arc<crate::gateway::Gateway>, Fakes, String) {
    let (gateway, fakes) = setup();
    let (code, _) = code_after_sign_in(&gateway, "mail");
    let token = exchange(&gateway, &code).json()["access_token"]
        .as_str()
        .unwrap()
        .to_owned();
    fakes
        .subscriptions
        .put(inbox_subscription("client-lantern"));
    (gateway, fakes, token)
}

fn set_password(
    gateway: &std::sync::Arc<crate::gateway::Gateway>,
    code: [u8; 8],
    extra: &[(&str, &str)],
) -> Answer {
    let code = metis_gateway_contract::account::RecoveryCode::from_random(code).to_string();
    let mut form = vec![
        ("name", "ana.rivas"),
        ("token", code.as_str()),
        ("password", "a-new-kiln-password-26"),
    ];
    form.extend(extra);
    call(gateway, form_request("/account/password", &form, None))
}

const RIGHT_CODE: [u8; 8] = [1, 1, 3, 4, 5, 6, 7, 8];
const WRONG_CODE: [u8; 8] = [9, 9, 9, 9, 9, 9, 9, 9];
const SIGN_OUT: &[(&str, &str)] = &[("sign_out_apps", "true")];

fn access(
    gateway: &std::sync::Arc<crate::gateway::Gateway>,
    fakes: &Fakes,
    token: &str,
) -> (u16, usize) {
    let answer = call(
        gateway,
        json_request("GET", "/v2/account", Some(token), None),
    );
    (answer.status.as_u16(), fakes.subscriptions.all().len())
}

#[test]
fn a_new_password_leaves_connected_apps_alone() {
    let (gateway, fakes, token) = connected();
    set_password(&gateway, RIGHT_CODE, &[]);
    assert_eq!(access(&gateway, &fakes, &token), (200, 1));
}

#[test]
fn a_new_password_signs_out_connected_apps_when_asked() {
    let (gateway, fakes, token) = connected();
    let answer = set_password(&gateway, RIGHT_CODE, SIGN_OUT);
    assert_eq!(
        (
            answer.text().matches("<code>").count(),
            answer.text().contains("could not be signed out"),
            access(&gateway, &fakes, &token)
        ),
        (10, false, (401, 0))
    );
}

#[test]
fn a_refused_password_signs_out_no_app_and_keeps_the_box_ticked() {
    let (gateway, fakes, token) = connected();
    let answer = set_password(&gateway, WRONG_CODE, SIGN_OUT);
    assert_eq!(
        (
            answer.status.as_u16(),
            answer.text().contains(r#"value="true" checked"#),
            access(&gateway, &fakes, &token)
        ),
        (400, true, (200, 1))
    );
}

#[test]
fn the_password_page_leaves_the_box_unticked() {
    let (gateway, _) = setup();
    let page = call(
        &gateway,
        json_request("GET", "/account/password", None, None),
    )
    .text();
    assert_eq!(
        (
            page.contains(r#"name="sign_out_apps" type="checkbox" value="true""#),
            page.contains(" checked")
        ),
        (true, false)
    );
}

#[test]
fn apps_that_could_not_be_signed_out_are_named_beside_the_new_codes() {
    let (gateway, fakes, _) = connected();
    fakes.oauth.go_down();
    let answer = set_password(&gateway, RIGHT_CODE, SIGN_OUT);
    assert_eq!(
        (
            answer.status.as_u16(),
            answer.text().matches("<code>").count(),
            answer.text().contains("could not be signed out")
        ),
        (200, 10, true)
    );
}

#[test]
fn a_consent_opened_before_a_new_password_connects_no_app() {
    let (gateway, fakes) = setup();
    let consent = consent_field(&sign_in(&gateway, "mail"));
    set_password(&gateway, RIGHT_CODE, &[]);
    let answer = allow(&gateway, &consent);
    assert_eq!(
        (answer.status.as_u16(), fakes.oauth.grants().len()),
        (400, 0)
    );
}

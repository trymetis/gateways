use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use reqwest::{Method, StatusCode, Url};
use serde_json::{Value, json};

use super::check::{Failure, Report, equal, holds};
use super::cli;
use super::context::Context;
use super::http::Body;
use super::setup::{self, Account, World};
use super::view;

const NEW_PASSWORD: &str = "harbour-saffron-loom-2291";
const LATE_PASSWORD: &str = "orchard-pewter-sail-3308";
const AVATAR: &[u8] =
    b"RIFF\x16\x00\x00\x00WEBPVP8 \x0a\x00\x00\x00\x10\x02\x00\x9d\x01\x2a\x80\x00\x80\x00";
const PICTURE: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x04\0\0\0\x02\x08\x02\0\0\0\xf0\xca\xea\x34\
\0\0\0\x12IDAT\x78\xda\x63\x3c\x11\x25\xc7\0\x03\x4c\x0c\x48\0\0\x1e\xf8\x01\x44\xa9\x4d\xfc\x2f\
\0\0\0\0IEND\xaeB\x60\x82";

async fn profile(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let patched: Value = ana
        .api
        .patch("/v2/account", &json!({ "displayName": "Ana Rivas-Okafor" }))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the new display name",
        &view::string(&patched, "/displayName")?,
        &"Ana Rivas-Okafor".to_owned(),
    )?;
    holds(
        "the avatar is a data URL",
        view::string(&patched, "/image")?.starts_with("data:"),
    )?;
    equal(
        "the stored display name",
        &own(ana, "/displayName").await?,
        &"Ana Rivas-Okafor".to_owned(),
    )?;
    ana.api
        .send(
            Method::PUT,
            "/v2/account/avatar",
            Body::Bytes(AVATAR.to_vec(), "image/webp".to_owned()),
            &[],
        )
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    equal(
        "the uploaded avatar",
        &own(ana, "/image").await?,
        &format!("data:image/webp;base64,{}", STANDARD.encode(AVATAR)),
    )?;
    ana.api
        .delete("/v2/account/avatar")
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    holds(
        "the generated avatar is back",
        !own(ana, "/image").await?.starts_with("data:image/webp"),
    )
}

async fn own(account: &Account, field: &str) -> Result<String, Failure> {
    let profile: Value = account
        .api
        .get("/v2/account")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    view::string(&profile, field)
}

async fn discovery(context: &Context) -> Result<(), Failure> {
    let api = &context.world.api;
    let metadata: Value = api
        .get("/.well-known/oauth-authorization-server")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    for (field, path) in [
        ("/authorization_endpoint", "/oauth/authorize"),
        ("/token_endpoint", "/oauth/token"),
        ("/revocation_endpoint", "/oauth/revoke"),
        ("/jwks_uri", "/.well-known/jwks.json"),
    ] {
        equal(field, &view::string(&metadata, field)?, &api.url(path))?;
    }
    let jwks: Value = api
        .get("/.well-known/jwks.json")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the first key's curve",
        &jwks["keys"][0]["crv"],
        &json!("Ed25519"),
    )
}

fn between<'a>(page: &'a str, start: &str, end: char) -> Option<&'a str> {
    let from = page.find(start)?;
    page.get(from..)?.split(end).next()
}

async fn password_token(context: &Context, name: &str) -> Result<String, Failure> {
    let link = context.world.cli.run(&["account", "link", name]).await?;
    view::string(&link, "/link/url")?
        .split_once("token=")
        .map(|(_, token)| token.to_owned())
        .ok_or_else(|| Failure::new("the password link carries no token"))
}

async fn password(context: &Context, name: &str) -> Result<(), Failure> {
    let world = &context.world;
    let unused = password_token(context, name).await?;
    let token = password_token(context, name).await?;
    let page = world
        .api
        .get(&format!("/account/password?token={token}"))
        .await?
        .expect(StatusCode::OK)?;
    let page = String::from_utf8_lossy(&page.body).into_owned();
    holds(
        "the password page holds the link's token",
        page.contains(&token),
    )?;
    let font = between(&page, "/fonts/", '"')
        .ok_or_else(|| Failure::new("the password page names no font"))?;
    let font = world.api.get(font).await?.expect(StatusCode::OK)?;
    equal(
        "the font's type",
        &font.header("content-type"),
        &Some("font/woff2".to_owned()),
    )?;
    holds("the font is a WOFF2 file", font.body.starts_with(b"wOF2"))?;
    let form = [
        ("name", name),
        ("token", token.as_str()),
        ("password", NEW_PASSWORD),
    ];
    world
        .api
        .form("/account/password", &form)
        .await?
        .expect(StatusCode::OK)?;
    setup::authorize(
        &world.api,
        &world.client,
        name,
        NEW_PASSWORD,
        &world.resources.join(" "),
    )
    .await?;
    world
        .api
        .form("/account/password", &form)
        .await?
        .expect(StatusCode::BAD_REQUEST)?;
    let late = [
        ("name", name),
        ("token", unused.as_str()),
        ("password", LATE_PASSWORD),
    ];
    world
        .api
        .form("/account/password", &late)
        .await?
        .expect(StatusCode::BAD_REQUEST)
        .map(|_| ())
}

async fn set_password(
    context: &Context,
    name: &str,
    extra: &[(&str, &str)],
) -> Result<(), Failure> {
    let token = password_token(context, name).await?;
    let mut form = vec![
        ("name", name),
        ("token", token.as_str()),
        ("password", NEW_PASSWORD),
    ];
    form.extend(extra);
    context
        .world
        .api
        .form("/account/password", &form)
        .await?
        .expect(StatusCode::OK)
        .map(|_| ())
}

async fn subscriptions_of(context: &Context, account: &Account) -> Result<usize, Failure> {
    let listed: Value = context
        .world
        .client_api
        .get("/v2/subscriptions")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    Ok(view::items(&listed)?
        .iter()
        .filter(|subscription| subscription["account"] == account.id)
        .count())
}

async fn connected_apps(context: &Context, account: &Account) -> Result<(), Failure> {
    let world = &context.world;
    let resource = world
        .resources
        .first()
        .ok_or_else(|| Failure::new("the gateway serves no resource"))?;
    let scope = if resource == "mail" {
        json!("inbox")
    } else {
        Value::Null
    };
    world
        .client_api
        .post(
            "/v2/subscriptions",
            &json!({
                "account": account.id,
                "resource": resource,
                "scope": scope,
                "url": world.client.redirect_uri,
            }),
        )
        .await?
        .expect(StatusCode::CREATED)?;
    set_password(context, &account.name, &[]).await?;
    account
        .api
        .get("/v2/account")
        .await?
        .expect(StatusCode::OK)?;
    equal(
        "the subscriptions after a new password",
        &subscriptions_of(context, account).await?,
        &1,
    )?;
    set_password(context, &account.name, &[("sign_out_apps", "true")]).await?;
    account
        .api
        .get("/v2/account")
        .await?
        .expect(StatusCode::UNAUTHORIZED)?;
    let refresh = account
        .token
        .refresh_token
        .as_deref()
        .ok_or_else(|| Failure::new("the sign-in gave no refresh token"))?;
    world
        .api
        .form(
            "/oauth/token",
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh),
                ("client_id", world.client.id.as_str()),
                ("client_secret", world.client.secret.as_str()),
            ],
        )
        .await?
        .expect(StatusCode::BAD_REQUEST)?;
    equal(
        "the subscriptions after the apps are signed out",
        &subscriptions_of(context, account).await?,
        &0,
    )
}

async fn apps(context: &Context) -> Result<(), Failure> {
    let world = &context.world;
    let name = format!("dov.{}", world.run);
    let account = setup::account(world, &name, "Dov Aster").await?;
    let checked = connected_apps(context, &account).await;
    let removed = setup::remove(world, &account).await;
    checked.and(removed)
}

async fn revocation(context: &Context, account: &Account) -> Result<(), Failure> {
    let world = &context.world;
    let refresh = account
        .token
        .refresh_token
        .as_deref()
        .ok_or_else(|| Failure::new("the sign-in gave no refresh token"))?;
    world
        .api
        .form(
            "/oauth/revoke",
            &[
                ("token", refresh),
                ("client_id", world.client.id.as_str()),
                ("client_secret", world.client.secret.as_str()),
            ],
        )
        .await?
        .expect(StatusCode::OK)?;
    account
        .api
        .get("/v2/account")
        .await?
        .expect(StatusCode::UNAUTHORIZED)
        .map(|_| ())
}

async fn credentials(context: &Context) -> Result<(), Failure> {
    let world = &context.world;
    let name = format!("cleo.{}", world.run);
    let account = setup::account(world, &name, "Cleo Marsh").await?;
    let checked = async {
        revocation(context, &account).await?;
        password(context, &name).await
    }
    .await;
    let removed = setup::remove(world, &account).await;
    checked.and(removed)
}

async fn tokens(context: &Context) -> Result<(), Failure> {
    let world = &context.world;
    let ana = &world.accounts[0];
    let refresh = ana
        .token
        .refresh_token
        .clone()
        .ok_or_else(|| Failure::new("the sign-in gave no refresh token"))?;
    let renewed = setup::token(
        &world.api,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
            ("client_id", world.client.id.as_str()),
            ("client_secret", world.client.secret.as_str()),
        ],
    )
    .await?;
    equal("the renewed scope", &renewed.scope, &ana.token.scope)?;
    world
        .api
        .with_token(&renewed.access_token)
        .get("/v2/account")
        .await?
        .expect(StatusCode::OK)?;
    ana.api.get("/v2/account").await?.expect(StatusCode::OK)?;
    world
        .client_api
        .get("/v2/account")
        .await?
        .expect(StatusCode::FORBIDDEN)?;
    world
        .admin
        .get("/v2/account")
        .await?
        .expect(StatusCode::FORBIDDEN)
        .map(|_| ())
}

async fn admin(context: &Context) -> Result<(), Failure> {
    let world = &context.world;
    let listed: Value = world
        .admin
        .get("/v2/admin/accounts")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    for account in &world.accounts {
        holds(
            &format!("the account list holds {}", account.name),
            view::find(&view::items(&listed)?, "name", &account.name).is_some(),
        )?;
    }
    let link: Value = world
        .admin
        .post(
            &format!("/v2/admin/accounts/{}/link", world.accounts[1].name),
            &json!({}),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the password link names the password page",
        view::string(&link, "/url")?.contains("/account/password?token=link_"),
    )?;
    let clients: Value = world
        .admin
        .get("/v2/admin/clients")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    let clients = view::items(&clients)?;
    let client = view::find(&clients, "id", &world.client.id)
        .ok_or_else(|| Failure::new("the client list lacks the e2e client"))?;
    let host = Url::parse(&world.client.redirect_uri)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned));
    equal(
        "the changed client",
        &json!([client["domain"], client["redirectUri"], client["push"]]),
        &json!([host, world.client.redirect_uri, true]),
    )
}

async fn administered(context: &Context, account: &Account) -> Result<(), Failure> {
    let world = &context.world;
    let path = format!("/v2/admin/accounts/{}", account.name);
    let renamed: Value = world
        .admin
        .patch(&path, &json!({ "displayName": "Eda Wren" }))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the display name the admin set",
        &renamed["displayName"],
        &json!("Eda Wren"),
    )?;
    world
        .admin
        .send(
            Method::PUT,
            &format!("{path}/avatar"),
            Body::Bytes(AVATAR.to_vec(), "image/webp".to_owned()),
            &[],
        )
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    equal(
        "the avatar the admin set",
        &own(account, "/image").await?,
        &format!("data:image/webp;base64,{}", STANDARD.encode(AVATAR)),
    )?;
    world
        .admin
        .delete(&format!("{path}/avatar"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    let usage: Value = world
        .admin
        .get(&format!("{path}/usage"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    for resource in ["mail", "drive"] {
        let expected = if world.serves(resource) {
            json!(0)
        } else {
            Value::Null
        };
        equal(
            &format!("the {resource} usage of a new account"),
            &usage[resource],
            &expected,
        )?;
    }
    world
        .admin
        .post(&format!("{path}/unlock"), &json!({}))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    world
        .admin
        .post(&format!("{path}/restore"), &json!({}))
        .await?
        .expect(StatusCode::CONFLICT)?;
    account
        .api
        .get("/v2/account")
        .await?
        .expect(StatusCode::OK)?;
    world
        .admin
        .post(&format!("{path}/sign-out"), &json!({}))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    account
        .api
        .get("/v2/account")
        .await?
        .expect(StatusCode::UNAUTHORIZED)?;
    world
        .admin
        .delete(&path)
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    let restored: Value = world
        .admin
        .post(&format!("{path}/restore"), &json!({}))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the restored account",
        &json!([restored["name"], restored["deleted"]]),
        &json!([account.name, false]),
    )?;
    let scope = world.resources.join(" ");
    setup::authorize(
        &world.api,
        &world.client,
        &account.name,
        setup::PASSWORD,
        &scope,
    )
    .await
    .map(|_| ())
}

const TOKEN_EXCHANGE: &str = "urn:ietf:params:oauth:grant-type:token-exchange";
const ACCESS_TOKEN: &str = "urn:ietf:params:oauth:token-type:access_token";

fn exchange<'a>(world: &'a World, token: &'a str) -> [(&'a str, &'a str); 5] {
    [
        ("grant_type", TOKEN_EXCHANGE),
        ("subject_token", token),
        ("subject_token_type", ACCESS_TOKEN),
        ("client_id", &world.client.id),
        ("client_secret", &world.client.secret),
    ]
}

async fn account_tokens_directly(world: &World, name: &str) -> Result<(), Failure> {
    let path = format!("/v2/admin/accounts/{name}/tokens");
    let created: Value = world
        .admin
        .post(&path, &json!({ "name": "Kiln Metis" }))
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let id = view::string(&created, "/id")?;
    let listed: Value = world
        .admin
        .get(&path)
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the token is listed",
        view::find(&view::items(&listed)?, "id", &id).is_some(),
    )?;
    world
        .admin
        .delete(&format!("{path}/{id}"))
        .await?
        .expect(StatusCode::NO_CONTENT)
        .map(|_| ())
}

async fn account_tokens(context: &Context) -> Result<(), Failure> {
    let world = &context.world;
    let cli = &world.cli;
    let name = format!("hal.{}", world.run);
    let created = cli.run(&["account", "create", &name]).await?;
    let made = cli
        .run(&["account", "token", "create", &name, "Studio Metis"])
        .await?;
    let presented = view::string(&made, "/token/token")?;
    let token = setup::token(&world.api, &exchange(world, &presented)).await?;
    equal(
        "the scope an account token gives",
        &token.scope,
        &world.resources.join(" "),
    )?;
    let api = world.api.with_token(&token.access_token);
    let account = Account {
        id: view::string(&created, "/account/id")?,
        email: format!("{name}@{}", world.domain),
        name,
        token,
        api,
    };
    equal(
        "the address the account token opens",
        &own(&account, "/email").await?,
        &account.email,
    )?;
    let listed = cli
        .run(&["account", "token", "list", &account.name])
        .await?;
    equal(
        "the tokens listed",
        &json!([listed["tokens"][0]["id"], listed["tokens"][0]["name"]]),
        &json!([made["token"]["id"], "Studio Metis"]),
    )?;
    let id = view::string(&made, "/token/id")?;
    cli.run(&["account", "token", "revoke", &account.name, &id])
        .await?;
    account
        .api
        .get("/v2/account")
        .await?
        .expect(StatusCode::UNAUTHORIZED)?;
    world
        .api
        .form("/oauth/token", &exchange(world, &presented))
        .await?
        .expect(StatusCode::BAD_REQUEST)?;
    account_tokens_directly(world, &account.name).await?;
    setup::remove(world, &account).await
}

async fn created_directly(context: &Context) -> Result<(), Failure> {
    let world = &context.world;
    let client = json!({ "name": format!("Kiln e2e {}", world.run) });
    let created: Value = world
        .admin
        .post("/v2/admin/clients", &client)
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let path = format!("/v2/admin/clients/{}", view::string(&created, "/clientId")?);
    let changed: Value = world
        .admin
        .patch(&path, &json!({ "domain": "kiln.test" }))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the client's new domain",
        &changed["domain"],
        &json!("kiln.test"),
    )?;
    world
        .admin
        .delete(&path)
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    let name = format!("fen.{}", world.run);
    let account: Value = world
        .admin
        .post("/v2/admin/accounts", &json!({ "name": name }))
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    equal(
        "the recovery codes of an account without a password",
        &account["recoveryCodes"],
        &Value::Null,
    )?;
    let path = format!("/v2/admin/accounts/{name}");
    world
        .admin
        .delete(&path)
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    world
        .admin
        .post(&format!("{path}/purge"), &json!({}))
        .await?
        .expect(StatusCode::NO_CONTENT)
        .map(|_| ())
}

async fn other_keys(context: &Context) -> Result<(), Failure> {
    let world = &context.world;
    let wrong = world.api.with_token("mgk_a-key-nobody-has");
    for (api, status) in [
        (&wrong, StatusCode::UNAUTHORIZED),
        (&world.accounts[0].api, StatusCode::FORBIDDEN),
        (&world.client_api, StatusCode::FORBIDDEN),
    ] {
        api.get("/v2/admin/accounts").await?.expect(status)?;
        api.post("/v2/admin/clients", &json!({ "name": "Kiln" }))
            .await?
            .expect(status)?;
    }
    let refused = world.cli.with([(cli::ADMIN_KEY, "mgk_a-key-nobody-has")]);
    equal(
        "the command's answer to a wrong key",
        &refused.refused(&["status"]).await?,
        &"wrong_admin_key".to_owned(),
    )
}

async fn picture(context: &Context, account: &Account) -> Result<(), Failure> {
    let cli = &context.world.cli;
    let name = account.name.as_str();
    let file = std::env::temp_dir().join(format!("{name}.png"));
    let failed = |error| Failure::new(format!("the picture cannot be written: {error}"));
    tokio::fs::write(&file, PICTURE).await.map_err(failed)?;
    let set = cli
        .run(&["account", "avatar", name, &file.to_string_lossy()])
        .await;
    tokio::fs::remove_file(&file).await.map_err(failed)?;
    set?;
    holds(
        "the picture is a WebP",
        own(account, "/image")
            .await?
            .starts_with("data:image/webp;base64,"),
    )?;
    cli.run(&["account", "avatar", name, "--remove"]).await?;
    holds(
        "the generated picture is back",
        !own(account, "/image").await?.starts_with("data:image/webp"),
    )
}

async fn commanded(context: &Context, account: &Account) -> Result<(), Failure> {
    let world = &context.world;
    let cli = &world.cli;
    let name = account.name.as_str();
    let status = cli.run(&["status"]).await?;
    equal(
        "the domain and resources the command shows",
        &json!([status["gateway"]["domain"], status["gateway"]["resources"]]),
        &json!([world.domain, world.resources]),
    )?;
    for (line, expected) in [
        (
            ["account", "rename", name, "Gil Sorrel"],
            json!("Gil Sorrel"),
        ),
        (["account", "rename", name, "--remove"], Value::Null),
    ] {
        equal(
            "the display name the command set",
            &cli.run(&line).await?["account"]["displayName"],
            &expected,
        )?;
    }
    picture(context, account).await?;
    let usage = cli.run(&["account", "usage", name]).await?;
    equal(
        "the mail usage the command shows",
        &usage["usage"]["mail"].is_null(),
        &!world.serves("mail"),
    )?;
    cli.run(&["account", "unlock", name]).await?;
    cli.run(&["account", "sign-out", name]).await?;
    account
        .api
        .get("/v2/account")
        .await?
        .expect(StatusCode::UNAUTHORIZED)?;
    equal(
        "the answer to restoring an account that is there",
        &cli.refused(&["account", "restore", name]).await?,
        &"conflict".to_owned(),
    )?;
    cli.run(&["account", "delete", name]).await?;
    equal(
        "the account the command restored",
        &cli.run(&["account", "restore", name]).await?["account"]["deleted"],
        &json!(false),
    )
}

async fn command(context: &Context) -> Result<(), Failure> {
    let world = &context.world;
    let name = format!("gil.{}", world.run);
    let account = setup::account(world, &name, "Gil Marsh").await?;
    let checked = commanded(context, &account).await;
    let removed = setup::remove(world, &account).await;
    checked.and(removed)
}

async fn administration(context: &Context) -> Result<(), Failure> {
    let world = &context.world;
    let status: Value = world
        .admin
        .get("/v2/admin/status")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the domain and resources in the status",
        &json!([status["domain"], status["resources"]]),
        &json!([world.domain, world.resources]),
    )?;
    let name = format!("eda.{}", world.run);
    let account = setup::account(world, &name, "Eda Finch").await?;
    let checked = administered(context, &account).await;
    let removed = setup::remove(world, &account).await;
    checked.and(removed)
}

pub async fn run(context: &Context, report: &mut Report) {
    report.record("accounts: the profile changes", profile(context).await);
    report.record(
        "accounts: tokens refresh and stay in their lane",
        tokens(context).await,
    );
    report.record(
        "accounts: the admin lists accounts and clients",
        admin(context).await,
    );
    report.record(
        "accounts: the admin renames, measures, signs out and restores an account",
        administration(context).await,
    );
    report.record(
        "accounts: an account token signs an app in without a browser until it is revoked",
        account_tokens(context).await,
    );
    report.record(
        "accounts: the admin routes create and remove a client and an account",
        created_directly(context).await,
    );
    report.record(
        "accounts: the admin routes refuse any other key",
        other_keys(context).await,
    );
    report.record(
        "accounts: the command line does what the admin routes do",
        command(context).await,
    );
    report.record(
        "accounts: the discovery documents name the gateway",
        discovery(context).await,
    );
    report.record(
        "accounts: a token is revoked and a new password ends every password link",
        credentials(context).await,
    );
    report.record(
        "accounts: a new password signs out connected apps only when asked",
        apps(context).await,
    );
}

async fn client_removed(context: &Context) -> Result<(), Failure> {
    let world = &context.world;
    world
        .cli
        .run(&["client", "delete", &world.client.id, "--yes"])
        .await?;
    let clients = world.cli.run(&["client", "list"]).await?;
    holds(
        "the deleted client is off the list",
        view::find(&view::list(&clients, "/clients")?, "id", &world.client.id).is_none(),
    )?;
    world
        .client_api
        .get("/v2/subscriptions")
        .await?
        .expect(StatusCode::UNAUTHORIZED)?;
    world
        .api
        .form(
            "/oauth/token",
            &[
                ("grant_type", "client_credentials"),
                ("client_id", world.client.id.as_str()),
                ("client_secret", world.client.secret.as_str()),
            ],
        )
        .await?
        .expect(StatusCode::UNAUTHORIZED)
        .map(|_| ())
}

pub async fn clean_up(context: &Context, report: &mut Report) {
    let world = &context.world;
    let mut result = Ok(());
    for account in &world.accounts {
        let step = setup::remove(world, account).await;
        if result.is_ok() {
            result = step;
        }
    }
    let deleted = client_removed(context).await;
    if result.is_ok() {
        result = deleted;
    }
    report.record(
        "clean-up: the run's accounts and client are removed",
        result,
    );
}

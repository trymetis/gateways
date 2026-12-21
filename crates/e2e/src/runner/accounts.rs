use reqwest::StatusCode;
use serde_json::{Value, json};

use super::check::{Failure, Report, equal, holds};
use super::context::Context;
use super::setup;
use super::view;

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
    ana.api
        .delete("/v2/account/avatar")
        .await?
        .expect(StatusCode::NO_CONTENT)
        .map(|_| ())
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
    holds(
        "the client list holds the e2e client",
        view::find(&view::items(&clients)?, "id", &world.client.id).is_some(),
    )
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
}

pub async fn clean_up(context: &Context, report: &mut Report) {
    let world = &context.world;
    let mut result = Ok(());
    for account in &world.accounts {
        let step = async {
            world
                .admin
                .delete(&format!("/v2/admin/accounts/{}", account.name))
                .await?
                .expect(StatusCode::NO_CONTENT)?;
            world
                .admin
                .post(
                    &format!("/v2/admin/accounts/{}/purge", account.name),
                    &json!({}),
                )
                .await?
                .expect(StatusCode::NO_CONTENT)
                .map(|_| ())
        }
        .await;
        if result.is_ok() {
            result = step;
        }
    }
    let deleted = world
        .admin
        .delete(&format!("/v2/admin/clients/{}", world.client.id))
        .await
        .and_then(|answer| answer.expect(StatusCode::NO_CONTENT).map(|_| ()));
    if result.is_ok() {
        result = deleted;
    }
    report.record(
        "clean-up: the run's accounts and client are removed",
        result,
    );
}

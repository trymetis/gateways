use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;
use serde_json::{Value, json};

use super::check::{Failure, equal, holds};
use super::http::Api;
use super::view;

const CONSENT_FIELD: &str = "name=\"consent\" value=\"";
pub const PASSWORD: &str = "tidepool-lantern-kiln-0417";

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreatedClient {
    client_id: String,
    client_secret: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Token {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub scope: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Capabilities {
    domain: String,
    resources: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Profile {
    id: String,
    email: String,
}

#[derive(Debug, Clone)]
pub struct OAuthClient {
    pub id: String,
    pub secret: String,
    pub redirect_uri: String,
}

#[derive(Debug, Clone)]
pub struct Account {
    pub name: String,
    pub id: String,
    pub email: String,
    pub token: Token,
    pub api: Api,
}

#[derive(Debug, Clone)]
pub struct World {
    pub api: Api,
    pub admin: Api,
    pub client: OAuthClient,
    pub client_api: Api,
    pub domain: String,
    pub resources: Vec<String>,
    pub accounts: Vec<Account>,
    pub run: String,
}

impl World {
    #[must_use]
    pub fn serves(&self, resource: &str) -> bool {
        self.resources.iter().any(|served| served == resource)
    }
}

pub async fn token(api: &Api, form: &[(&str, &str)]) -> Result<Token, Failure> {
    api.form("/oauth/token", form)
        .await?
        .expect(StatusCode::OK)?
        .json()
}

fn consent_value(page: &str) -> Option<String> {
    let start = page.find(CONSENT_FIELD)? + CONSENT_FIELD.len();
    let rest = page.get(start..)?;
    let end = rest.find('"')?;
    rest.get(..end).map(str::to_owned)
}

fn code_from(location: &str, state: &str) -> Result<String, Failure> {
    let url = Url::parse(location)
        .map_err(|_| Failure::new(format!("the redirect {location} is not a URL")))?;
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect();
    let find = |name: &str| {
        pairs
            .iter()
            .find(|(found, _)| found == name)
            .map(|(_, value)| value.clone())
    };
    equal(
        "the returned state",
        &find("state"),
        &Some(state.to_owned()),
    )?;
    find("code").ok_or_else(|| Failure::new(format!("the redirect {location} carries no code")))
}

pub async fn authorize(
    api: &Api,
    client: &OAuthClient,
    name: &str,
    password: &str,
    scope: &str,
) -> Result<Token, Failure> {
    let browser = Client::builder()
        .cookie_store(true)
        .redirect(Policy::none())
        .build()
        .map_err(|error| Failure::new(format!("a browser client cannot be built: {error}")))?;
    let state = uuid::Uuid::new_v4().simple().to_string();
    let params = [
        ("response_type", "code"),
        ("client_id", client.id.as_str()),
        ("redirect_uri", client.redirect_uri.as_str()),
        ("state", state.as_str()),
        ("scope", scope),
    ];
    let page = browser
        .get(api.url("/oauth/authorize"))
        .query(&params)
        .send()
        .await
        .map_err(|error| Failure::new(format!("the sign-in page could not be opened: {error}")))?;
    equal("the sign-in page status", &page.status(), &StatusCode::OK)?;
    let mut form: Vec<(&str, &str)> = params.to_vec();
    form.extend([
        ("action", "sign_in"),
        ("name", name),
        ("password", password),
    ]);
    let signed = browser
        .post(api.url("/oauth/authorize"))
        .form(&form)
        .send()
        .await
        .map_err(|error| Failure::new(format!("the sign-in could not be sent: {error}")))?;
    let location = if signed.status().is_redirection() {
        signed.headers().get("location").cloned()
    } else {
        let page = signed
            .text()
            .await
            .map_err(|error| Failure::new(format!("the consent page cannot be read: {error}")))?;
        let consent = consent_value(&page)
            .ok_or_else(|| Failure::new("the consent page holds no consent field"))?;
        let allowed = browser
            .post(api.url("/oauth/authorize"))
            .form(&[("action", "allow"), ("consent", consent.as_str())])
            .send()
            .await
            .map_err(|error| Failure::new(format!("the consent could not be sent: {error}")))?;
        holds("the consent redirects", allowed.status().is_redirection())?;
        allowed.headers().get("location").cloned()
    };
    let location = location
        .and_then(|value| value.to_str().ok().map(str::to_owned))
        .ok_or_else(|| Failure::new("the authorization redirect has no location"))?;
    let code = code_from(&location, &state)?;
    token(
        api,
        &[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", client.redirect_uri.as_str()),
            ("client_id", client.id.as_str()),
            ("client_secret", client.secret.as_str()),
        ],
    )
    .await
}

pub async fn account(world: &World, name: &str, display: &str) -> Result<Account, Failure> {
    world
        .admin
        .post(
            "/v2/admin/accounts",
            &json!({ "name": name, "displayName": display, "password": PASSWORD }),
        )
        .await?
        .expect(StatusCode::CREATED)?;
    let scope = world.resources.join(" ");
    let token = authorize(&world.api, &world.client, name, PASSWORD, &scope).await?;
    let api = world.api.with_token(&token.access_token);
    let profile: Profile = api
        .get("/v2/account")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the account's address",
        &profile.email,
        &format!("{name}@{}", world.domain),
    )?;
    Ok(Account {
        name: name.to_owned(),
        id: profile.id,
        email: profile.email,
        token,
        api,
    })
}

async fn listed(world: &World, name: &str) -> Result<Option<Value>, Failure> {
    let accounts: Value = world
        .admin
        .get("/v2/admin/accounts")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    Ok(view::find(&view::items(&accounts)?, "name", name).cloned())
}

pub async fn remove(world: &World, account: &Account) -> Result<(), Failure> {
    let name = &account.name;
    world
        .admin
        .delete(&format!("/v2/admin/accounts/{name}"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    equal(
        "the deleted account in the list",
        &listed(world, name)
            .await?
            .map(|found| found["deleted"].clone()),
        &Some(json!(true)),
    )?;
    account
        .api
        .get("/v2/account")
        .await?
        .expect(StatusCode::UNAUTHORIZED)?;
    world
        .admin
        .post(&format!("/v2/admin/accounts/{name}/purge"), &json!({}))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    equal(
        "the purged account in the list",
        &listed(world, name).await?,
        &None,
    )
}

pub async fn world(api: Api, admin_key: &str, receiver_host: &str) -> Result<World, Failure> {
    let health: Value = api
        .get("/v2/health")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal("the health answer", &health["ok"], &json!(true))?;
    let admin = api.with_token(admin_key);
    let run = uuid::Uuid::new_v4().simple().to_string();
    let run = run.get(..8).unwrap_or(&run).to_owned();
    let created: CreatedClient = admin
        .post(
            "/v2/admin/clients",
            &json!({ "name": format!("Metis e2e {run}") }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let redirect_uri = format!("https://{receiver_host}/oauth/callback");
    admin
        .patch(
            &format!("/v2/admin/clients/{}", created.client_id),
            &json!({ "domain": receiver_host, "redirectUri": redirect_uri, "push": true }),
        )
        .await?
        .expect(StatusCode::OK)?;
    let client = OAuthClient {
        id: created.client_id,
        secret: created.client_secret,
        redirect_uri,
    };
    let client_token = token(
        &api,
        &[
            ("grant_type", "client_credentials"),
            ("client_id", client.id.as_str()),
            ("client_secret", client.secret.as_str()),
        ],
    )
    .await?;
    let client_api = api.with_token(&client_token.access_token);
    let capabilities: Capabilities = client_api
        .get("/v2/capabilities")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    tracing::info!(
        domain = %capabilities.domain,
        resources = ?capabilities.resources,
        "the gateway's capabilities"
    );
    let mut world = World {
        api,
        admin,
        client,
        client_api,
        domain: capabilities.domain,
        resources: capabilities.resources,
        accounts: Vec::new(),
        run,
    };
    for (name, display) in [("ana", "Ana Rivas"), ("bo", "Bo Tanaka")] {
        let name = format!("{name}.{}", world.run);
        let account = account(&world, &name, display).await?;
        world.accounts.push(account);
    }
    Ok(world)
}

#[cfg(test)]
mod tests;

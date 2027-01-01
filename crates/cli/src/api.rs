use std::time::Duration;

use bytes::Bytes;
use metis_gateway_config::Secret;
use metis_gateway_contract::account::Avatar;
use metis_gateway_contract::web::GatewayUrl;
use reqwest::header::CONTENT_TYPE;
use reqwest::redirect::Policy;
use reqwest::{Client, Method, RequestBuilder, StatusCode, Url};
use semver::Version;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const CONNECT_WITHIN: Duration = Duration::from_secs(15);
const ANSWER_WITHIN: Duration = Duration::from_mins(5);
const HEALTH_PATH: &str = "/v2/health";
const START_ATTEMPTS: usize = 60;
const START_PAUSE: Duration = Duration::from_secs(3);
const ADMIN_PATH: [&str; 2] = ["v2", "admin"];

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("the gateway at {0} cannot be reached")]
    Unreachable(String, #[source] reqwest::Error),
    #[error("the gateway refused the admin key in METIS_GATEWAY_ADMIN_KEY")]
    WrongAdminKey,
    #[error("{message}")]
    Refused { status: StatusCode, message: String },
    #[error("the gateway at {0} did not start answering")]
    NotStarted(String),
    #[error("the address {0} did not answer as a gateway does")]
    Unrecognised(String),
}

impl ApiError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unreachable(..) => "unreachable",
            Self::NotStarted(_) => "not_started",
            Self::Unrecognised(_) => "not_a_gateway",
            Self::WrongAdminKey => "wrong_admin_key",
            Self::Refused { status, .. } => match *status {
                StatusCode::NOT_FOUND => "not_found",
                StatusCode::CONFLICT => "conflict",
                StatusCode::SERVICE_UNAVAILABLE => "unavailable",
                _ => "refused",
            },
        }
    }
}

#[derive(Debug, Deserialize)]
struct Refusal {
    error: String,
}

#[derive(Debug, Deserialize)]
struct List<T> {
    items: Vec<T>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientDetails {
    pub id: String,
    pub name: String,
    pub domain: Option<String>,
    pub redirect_uri: Option<String>,
    pub push: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientSecret {
    #[serde(rename(deserialize = "clientId"))]
    pub id: String,
    #[serde(rename(deserialize = "clientSecret"))]
    pub secret: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub name: String,
    pub display_name: Option<String>,
    pub deleted: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAccount {
    pub id: String,
    pub name: String,
    pub recovery_codes: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasswordLink {
    pub url: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAccountToken {
    pub id: String,
    pub name: String,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountToken {
    pub id: String,
    pub name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub mail: Option<u64>,
    pub drive: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    #[serde(rename(deserialize = "gateway"))]
    pub provider: String,
    pub domain: String,
    #[serde(skip_deserializing)]
    pub url: String,
    #[serde(rename(deserialize = "version"))]
    pub release: String,
    #[serde(rename = "newerRelease", skip_deserializing)]
    pub newer_release: Option<Version>,
    pub resources: Vec<String>,
}

pub async fn started(address: &str) -> Result<(), ApiError> {
    let unreachable = |error| ApiError::Unreachable(address.to_owned(), error);
    let client = Client::builder()
        .redirect(Policy::none())
        .timeout(CONNECT_WITHIN)
        .build()
        .map_err(unreachable)?;
    for _ in 0..START_ATTEMPTS {
        let answer = client.get(format!("{address}{HEALTH_PATH}")).send().await;
        if answer.is_ok_and(|answer| answer.status() == StatusCode::OK) {
            return Ok(());
        }
        tokio::time::sleep(START_PAUSE).await;
    }
    Err(ApiError::NotStarted(address.to_owned()))
}

#[derive(Debug)]
pub struct AdminApi {
    client: Client,
    url: Url,
    admin_key: Secret,
}

impl AdminApi {
    pub fn new(address: &GatewayUrl, admin_key: Secret) -> Result<Self, ApiError> {
        let client = Client::builder()
            .redirect(Policy::none())
            .connect_timeout(CONNECT_WITHIN)
            .timeout(ANSWER_WITHIN)
            .build()
            .map_err(|error| ApiError::Unreachable(address.to_string(), error))?;
        let url = Url::parse(address.as_str())
            .map_err(|_| ApiError::Unrecognised(address.to_string()))?;
        Ok(Self {
            client,
            url,
            admin_key,
        })
    }

    fn unrecognised(&self) -> ApiError {
        ApiError::Unrecognised(self.url.to_string())
    }

    fn request(&self, method: Method, path: &[&str]) -> Result<RequestBuilder, ApiError> {
        let mut url = self.url.clone();
        url.path_segments_mut()
            .map_err(|()| self.unrecognised())?
            .pop_if_empty()
            .extend(ADMIN_PATH.iter().chain(path));
        let request = self.client.request(method, url);
        Ok(request.bearer_auth(self.admin_key.expose()))
    }

    async fn send(&self, request: RequestBuilder) -> Result<(StatusCode, Bytes), ApiError> {
        let unreachable = |error: reqwest::Error| {
            ApiError::Unreachable(self.url.to_string(), error.without_url())
        };
        let response = request.send().await.map_err(unreachable)?;
        let status = response.status();
        let answer = response.bytes().await.map_err(unreachable)?;
        if status.is_success() {
            return Ok((status, answer));
        }
        let Ok(Refusal { error: message }) = serde_json::from_slice(&answer) else {
            return Err(self.unrecognised());
        };
        Err(match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => ApiError::WrongAdminKey,
            _ => ApiError::Refused { status, message },
        })
    }

    async fn read<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T, ApiError> {
        let (_, answer) = self.send(request).await?;
        serde_json::from_slice(&answer).map_err(|_| self.unrecognised())
    }

    async fn act(&self, request: RequestBuilder) -> Result<(), ApiError> {
        match self.send(request).await? {
            (StatusCode::NO_CONTENT, _) => Ok(()),
            _ => Err(self.unrecognised()),
        }
    }

    pub async fn status(&self) -> Result<Status, ApiError> {
        let status: Status = self.read(self.request(Method::GET, &["status"])?).await?;
        let url = self.url.as_str().trim_end_matches('/').to_owned();
        Ok(Status { url, ..status })
    }

    pub async fn create_client(&self, client: &Value) -> Result<ClientSecret, ApiError> {
        self.read(self.request(Method::POST, &["clients"])?.json(client))
            .await
    }

    pub async fn update_client(&self, id: &str, change: &Value) -> Result<ClientDetails, ApiError> {
        self.read(self.request(Method::PATCH, &["clients", id])?.json(change))
            .await
    }

    pub async fn clients(&self) -> Result<Vec<ClientDetails>, ApiError> {
        let list: List<ClientDetails> = self.read(self.request(Method::GET, &["clients"])?).await?;
        Ok(list.items)
    }

    pub async fn delete_client(&self, id: &str) -> Result<(), ApiError> {
        self.act(self.request(Method::DELETE, &["clients", id])?)
            .await
    }

    pub async fn create_account(&self, account: &Value) -> Result<NewAccount, ApiError> {
        self.read(self.request(Method::POST, &["accounts"])?.json(account))
            .await
    }

    pub async fn accounts(&self) -> Result<Vec<Account>, ApiError> {
        let list: List<Account> = self.read(self.request(Method::GET, &["accounts"])?).await?;
        Ok(list.items)
    }

    pub async fn update_account(&self, name: &str, change: &Value) -> Result<Account, ApiError> {
        self.read(
            self.request(Method::PATCH, &["accounts", name])?
                .json(change),
        )
        .await
    }

    pub async fn delete_account(&self, name: &str) -> Result<(), ApiError> {
        self.act(self.request(Method::DELETE, &["accounts", name])?)
            .await
    }

    pub async fn link(&self, name: &str) -> Result<PasswordLink, ApiError> {
        self.read(self.request(Method::POST, &["accounts", name, "link"])?)
            .await
    }

    pub async fn set_avatar(&self, name: &str, avatar: &Avatar) -> Result<(), ApiError> {
        self.act(
            self.request(Method::PUT, &["accounts", name, "avatar"])?
                .header(CONTENT_TYPE, "image/webp")
                .body(avatar.bytes().clone()),
        )
        .await
    }

    pub async fn remove_avatar(&self, name: &str) -> Result<(), ApiError> {
        self.act(self.request(Method::DELETE, &["accounts", name, "avatar"])?)
            .await
    }

    pub async fn create_account_token(
        &self,
        name: &str,
        token: &Value,
    ) -> Result<NewAccountToken, ApiError> {
        self.read(
            self.request(Method::POST, &["accounts", name, "tokens"])?
                .json(token),
        )
        .await
    }

    pub async fn account_tokens(&self, name: &str) -> Result<Vec<AccountToken>, ApiError> {
        let list: List<AccountToken> = self
            .read(self.request(Method::GET, &["accounts", name, "tokens"])?)
            .await?;
        Ok(list.items)
    }

    pub async fn revoke_account_token(&self, name: &str, id: &str) -> Result<(), ApiError> {
        self.act(self.request(Method::DELETE, &["accounts", name, "tokens", id])?)
            .await
    }

    pub async fn sign_out(&self, name: &str) -> Result<(), ApiError> {
        self.act(self.request(Method::POST, &["accounts", name, "sign-out"])?)
            .await
    }

    pub async fn unlock(&self, name: &str) -> Result<(), ApiError> {
        self.act(self.request(Method::POST, &["accounts", name, "unlock"])?)
            .await
    }

    pub async fn restore(&self, name: &str) -> Result<Account, ApiError> {
        self.read(self.request(Method::POST, &["accounts", name, "restore"])?)
            .await
    }

    pub async fn usage(&self, name: &str) -> Result<Usage, ApiError> {
        self.read(self.request(Method::GET, &["accounts", name, "usage"])?)
            .await
    }

    pub async fn purge(&self, name: &str) -> Result<(), ApiError> {
        self.act(self.request(Method::POST, &["accounts", name, "purge"])?)
            .await
    }
}

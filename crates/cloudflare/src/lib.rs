mod hasher;
mod platform;
mod send;
mod settings;

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::{Arc, OnceLock};

use axum::body::Body;
use bytes::Bytes;
use metis_gateway_api::{
    Gateway, Incoming, Settings, SettingsError, SigningKeys, TokenKey, Verdict, build_router,
    ingest,
};
use metis_gateway_blob::BlobStore;
use metis_gateway_blob_r2::{R2Blobs, R2Error, R2Signer};
use metis_gateway_config::SettingError;
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::oauth::TokenHash;
use metis_gateway_contract::platform::Platform;
use metis_gateway_db::{Component, MigrateError, Sql};
use metis_gateway_db_d1::D1;
use metis_gateway_stores::{
    DriveSettings, DriveStoreError, LocalAccounts, Policy, SharedSettings, SharedSettingsError,
    StoredCalendar, StoredChanges, StoredContacts, StoredDrive, StoredMail, StoredOAuth,
    StoredSubscriptions,
};
use tower_service::Service as _;
use worker::send::SendFuture;
use worker::{Context, Env, ForwardableEmailMessage, HttpRequest, event};

use crate::hasher::Pbkdf2Hasher;
use crate::platform::WorkerPlatform;
use crate::send::WorkerSender;
use crate::settings::{PartialSigner, R2Settings};

const DATABASE: &str = "DB";
const BLOBS: &str = "BLOBS";
const EMAIL: &str = "EMAIL";
const DMARC_FAILED: &str = "dmarc=fail";
const DEFAULT_MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const COMPONENTS: [Component; 8] = [
    Component::Accounts,
    Component::OAuth,
    Component::Subscriptions,
    Component::Changes,
    Component::Mail,
    Component::Drive,
    Component::Calendar,
    Component::Contacts,
];

static CONFIG: OnceLock<Config> = OnceLock::new();
static MIGRATED: OnceLock<()> = OnceLock::new();

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error(transparent)]
    Setting(#[from] SettingError),
    #[error(transparent)]
    Shared(#[from] SharedSettingsError),
    #[error(transparent)]
    Keys(#[from] SettingsError),
    #[error(transparent)]
    Signer(#[from] PartialSigner),
    #[error("the {0} binding is missing: {1}")]
    Binding(&'static str, String),
    #[error(transparent)]
    Blobs(#[from] R2Error),
    #[error(transparent)]
    Migrate(#[from] MigrateError),
    #[error(transparent)]
    Drive(#[from] DriveStoreError),
}

#[derive(Debug)]
struct Config {
    settings: Settings,
    policy: Policy,
    drive: DriveSettings,
    signer: Option<R2Signer>,
}

fn vars(env: &Env) -> HashMap<String, String> {
    SharedSettings::names()
        .into_iter()
        .chain(DriveSettings::names())
        .chain(R2Settings::names())
        .filter_map(|name| {
            env.var(name)
                .ok()
                .map(|value| (name.to_owned(), value.to_string()))
        })
        .collect()
}

fn read(env: &Env) -> Result<Config, StartError> {
    let vars = vars(env);
    let shared = SharedSettings::from_vars(&vars)?;
    let policy = shared.policy()?;
    Ok(Config {
        settings: Settings {
            domain: shared.domain,
            public_url: shared.url,
            admin_key: TokenHash::new(shared.admin_key_hash.0),
            token_key: TokenKey::new(shared.token_key.0),
            signing_keys: SigningKeys::new(shared.signing_keys.0)?,
            max_body_bytes: shared.max_body_bytes.unwrap_or(DEFAULT_MAX_BODY_BYTES),
        },
        policy,
        drive: DriveSettings::from_vars(&vars)?,
        signer: R2Settings::from_vars(&vars)?.signer()?,
    })
}

fn config(env: &Env) -> Result<&'static Config, StartError> {
    if let Some(config) = CONFIG.get() {
        return Ok(config);
    }
    let config = read(env)?;
    Ok(CONFIG.get_or_init(|| config))
}

fn binding(name: &'static str) -> impl FnOnce(worker::Error) -> StartError {
    move |error| StartError::Binding(name, error.to_string())
}

async fn assemble(env: &Env, context: Context) -> Result<Arc<Gateway>, StartError> {
    let config = config(env)?;
    let platform = Arc::new(WorkerPlatform::new(Arc::new(context)));
    let sql = Sql::new(Arc::new(D1::new(
        env.d1(DATABASE).map_err(binding(DATABASE))?,
    )));
    let blobs: Arc<dyn BlobStore> = Arc::new(R2Blobs::new(
        env.bucket(BLOBS).map_err(binding(BLOBS))?,
        config.signer.clone(),
    )?);
    let sender = WorkerSender::new(env.send_email(EMAIL).map_err(binding(EMAIL))?);
    if MIGRATED.get().is_none() {
        sql.migrate(&COMPONENTS, platform.now()).await?;
        let _ = MIGRATED.set(());
    }
    Ok(Arc::new(Gateway {
        settings: config.settings.clone(),
        platform: platform.clone(),
        accounts: Arc::new(LocalAccounts::new(
            sql.clone(),
            Arc::new(Pbkdf2Hasher),
            platform.clone(),
            config.policy,
        )),
        oauth: Arc::new(StoredOAuth::new(sql.clone())),
        subscriptions: Arc::new(StoredSubscriptions::new(sql.clone())),
        changes: Arc::new(StoredChanges::new(sql.clone())),
        mail: Some(Arc::new(StoredMail::new(
            sql.clone(),
            blobs.clone(),
            platform.clone(),
            Arc::new(sender),
        ))),
        drive: Some(Arc::new(StoredDrive::new(
            sql.clone(),
            blobs,
            platform.clone(),
            config.drive,
        )?)),
        calendar: Some(Arc::new(StoredCalendar::new(sql.clone(), platform.clone()))),
        contacts: Some(Arc::new(StoredContacts::new(sql, platform))),
    }))
}

fn failure(error: &impl std::fmt::Display) -> worker::Error {
    worker::Error::RustError(error.to_string())
}

#[event(fetch)]
async fn fetch(
    request: HttpRequest,
    env: Env,
    context: Context,
) -> worker::Result<axum::http::Response<Body>> {
    let gateway = assemble(&env, context)
        .await
        .map_err(|error| failure(&error))?;
    let Ok(response) = build_router(gateway).call(request).await;
    Ok(response)
}

fn receive(
    message: ForwardableEmailMessage,
    env: Env,
    context: Context,
) -> SendFuture<impl Future<Output = worker::Result<()>>> {
    SendFuture::new(async move {
        let gateway = assemble(&env, context)
            .await
            .map_err(|error| failure(&error))?;
        let spam = message
            .headers()
            .get("authentication-results")
            .ok()
            .flatten()
            .is_some_and(|results| results.to_ascii_lowercase().contains(DMARC_FAILED));
        let recipients = EmailAddress::from_str(&message.to()).into_iter().collect();
        let raw = message.raw_bytes().await?;
        ingest(
            &gateway,
            Incoming {
                raw: Bytes::from(raw),
                recipients,
                verdict: if spam { Verdict::Spam } else { Verdict::Clean },
            },
        )
        .await
        .map_err(|error| failure(&error))?;
        Ok(())
    })
}

#[event(email)]
async fn email(message: ForwardableEmailMessage, env: Env, context: Context) -> worker::Result<()> {
    receive(message, env, context).await
}
